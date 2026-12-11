//! SVN → Git 迁移的应用侧入口。
//!
//! 命令行：`--migrate-to-git <目标目录>` 在终端跑完整迁移、打印报告后退出，不拉起窗口。
//! 向导（二期）复用同一套 `svn_core::migrate` 请求构造：本文件只放步骤状态、校验与
//! 作者映射持久化这些不依赖窗口的逻辑，渲染在 `views/migrate.rs`。

use std::path::PathBuf;

use svn_core::migrate::{HistoryGranularity, MigrationLayout, MigrationRequest};

/// 命令行迁移参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cli {
    /// 迁移产物要写入的 git 目录。
    pub target: PathBuf,
    /// 来源工作副本或仓库 URL；缺省时用上次打开的工作副本。
    pub source: Option<String>,
    pub granularity: HistoryGranularity,
    /// trunk 映射到的 Git 分支名。
    pub main_branch: String,
    /// SVN 账号没有邮箱配置时补齐的域名。
    pub email_domain: String,
    /// 目标目录残留进度时是否续跑。
    pub resume: bool,
}

impl Cli {
    fn request(&self, source: String) -> MigrationRequest {
        let mut request = MigrationRequest::new(source, self.target.clone());
        request.granularity = self.granularity;
        request.resume = self.resume;
        request.authors = svn_core::migrate::report::AuthorMap::new(&self.email_domain);
        request.layout = MigrationLayout {
            main_branch: self.main_branch.clone(),
            ..MigrationLayout::default()
        };
        request
    }
}

/// 只在出现 `--migrate-to-git` 时生效；`None` 表示走图形界面。
pub fn parse_cli(args: &[String]) -> Option<Result<Cli, String>> {
    if !args.iter().any(|arg| arg == "--migrate-to-git") {
        return None;
    }
    let mut target: Option<PathBuf> = None;
    let mut source = None;
    let mut granularity = HistoryGranularity::Full;
    let mut main_branch = "main".to_string();
    let mut email_domain = "svn.local".to_string();
    let mut resume = false;
    let mut index = 0usize;
    while index < args.len() {
        let arg = args[index].as_str();
        index += 1;
        let Some(rest) = arg.strip_prefix("--") else {
            continue;
        };
        let (name, inline) = match rest.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (rest, None),
        };
        if name == "resume" {
            resume = true;
            continue;
        }
        if !matches!(
            name,
            "migrate-to-git" | "source" | "trunk-name" | "email-domain" | "history"
        ) {
            continue;
        }
        // `--flag=value` 与 `--flag value` 两种写法都接受。
        let value = match inline {
            Some(value) => value,
            None => match args.get(index) {
                Some(value) => {
                    let value = value.clone();
                    index += 1;
                    value
                }
                None => return Some(Err(format!("--{name} 缺少取值"))),
            },
        };
        match name {
            "migrate-to-git" => target = Some(PathBuf::from(value)),
            "source" => {
                if value.trim().is_empty() {
                    return Some(Err("--source 不能为空".to_string()));
                }
                source = Some(value);
            }
            "trunk-name" => {
                if value.trim().is_empty() || value.contains([' ', '/', '\\']) {
                    return Some(Err("--trunk-name 必须是不含空格与斜杠的分支名".to_string()));
                }
                main_branch = value;
            }
            "email-domain" => {
                if !value.contains('.') || value.contains([' ', '@']) {
                    return Some(Err("--email-domain 需要形如 example.com".to_string()));
                }
                email_domain = value;
            }
            _ => match parse_granularity(&value) {
                Ok(parsed) => granularity = parsed,
                Err(message) => return Some(Err(message)),
            },
        }
    }
    let Some(target) = target else {
        return Some(Err("--migrate-to-git 需要一个目标目录".to_string()));
    };
    Some(Ok(Cli {
        target,
        source,
        granularity,
        main_branch,
        email_domain,
        resume,
    }))
}

fn parse_granularity(value: &str) -> Result<HistoryGranularity, String> {
    match value.trim() {
        "full" => Ok(HistoryGranularity::Full),
        "snapshot" => Ok(HistoryGranularity::Snapshot),
        other => match other.strip_prefix("from:") {
            Some(raw) => raw
                .parse::<u64>()
                .map(HistoryGranularity::From)
                .map_err(|_| format!("--history=from:N 的 N 要是正整数，收到 {other}")),
            None => Err(format!(
                "--history 只接受 full / snapshot / from:N，收到 {other}"
            )),
        },
    }
}

/// 跑完整个迁移并把报告打到标准输出，返回进程退出码。
pub fn run(cli: Cli, fallback_source: Option<&str>) -> i32 {
    let source = cli
        .source
        .clone()
        .or_else(|| fallback_source.map(str::to_string));
    let Some(source) = source else {
        eprintln!("缺少迁移来源：用 --source=<工作副本或仓库 URL> 指定，或先配置一个工作副本。");
        return 2;
    };
    let request = cli.request(source.clone());
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("无法启动迁移运行时: {error}");
            return 1;
        }
    };
    let outcome = match runtime.block_on(async {
        let config = crate::config::Config::load();
        let _ = svn_core::svn::configure_svn_executable(Some(&config.svn_executable), None).await;
        svn_core::migrate::migrate(&request).await
    }) {
        Ok(outcome) => outcome,
        Err(error) => {
            eprintln!("迁移失败: {error}");
            eprintln!(
                "目标目录 {} 可能留下半成品，修正后用 --migrate-to-git {} --resume 续跑。",
                request.target_dir.display(),
                request.target_dir.display()
            );
            return 1;
        }
    };
    println!("来源: {source}");
    println!("目标: {}", request.target_dir.display());
    println!("{}", outcome.report.to_text());
    let progress = &outcome.progress;
    println!(
        "进度: {}/{} 修订（{}%），批次 {}，已写入末修订 r{}",
        progress.completed_revisions,
        progress.total_revisions,
        progress.percent(),
        progress.batches,
        progress.last_completed_revision
    );
    if outcome.aborted {
        eprintln!("迁移被取消，已完成的批次已落盘，可用 --resume 继续。");
        return 1;
    }
    0
}

// ── 二期：迁移向导 ──────────────────────────────────────────────────────
//
// 向导只有「步骤 + 输入」这一份状态，校验、映射、进度读取都做成自由函数，
// 这样断言不必拉起窗口（同 `parse_cli` 的做法）。

use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use gpui_kit::component::input::InputState;
use gpui_kit::{App, Entity};
use svn_core::migrate::progress::{progress_path_for, MigrationProgress, PROGRESS_FILE_NAME};
use svn_core::migrate::report::MigrationReport;

use crate::app::parse_positive_revision;
use crate::config::app_data_dir;

/// 步骤 1：来源、目标目录、历史粒度。
pub const STEP_SOURCE: usize = 1;
/// 步骤 2：作者映射。
pub const STEP_AUTHORS: usize = 2;
/// 步骤 3：布局映射。
pub const STEP_LAYOUT: usize = 3;
/// 步骤 4：预检与开始。
pub const STEP_REVIEW: usize = 4;
/// 步骤 5：运行中（读驱动层落盘的进度）。
pub const STEP_RUNNING: usize = 5;
/// 步骤 6：结果报告。
pub const STEP_RESULT: usize = 6;
/// 步骤总数，进度条与「下一步」边界都用它。
pub const STEP_TOTAL: usize = STEP_RESULT;

/// 「下一步」要去的步骤：预检是前进的终点，再往后由「开始迁移」接管。
pub fn next_step(current: usize) -> usize {
    (current + 1).min(STEP_REVIEW)
}

/// 历史粒度选择项。`From` 的具体修订号由输入框提供，因此与库层的
/// `HistoryGranularity`（自带数字）分开建模。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Granularity {
    Full,
    From,
    Snapshot,
}

/// 作者映射表的一行：SVN 账号只读展示，Git 身份可编辑。
#[derive(Clone)]
pub struct AuthorRow {
    pub svn: String,
    pub name: Entity<InputState>,
    pub email: Entity<InputState>,
}

/// 仓库探测结果，预检页直接展示，作者步骤也复用它。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Precheck {
    pub root_url: String,
    pub uuid: String,
    pub head_revision: u64,
    pub git_version: String,
    /// 探测时的缓存键（来源 + 粒度 + 起始修订），任一变化都要重新取日志。
    pub key: String,
}

/// 校验失败项。文案在视图层按当前语言拼装，这里只表达「哪一项不对」。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Issue {
    SourceEmpty,
    TargetEmpty,
    TargetOccupied,
    TargetIsFile,
    FromRevision,
    TrunkSegment,
    BranchesSegment,
    TagsSegment,
    MainBranch,
    EmailDomain,
    AuthorName(usize),
    AuthorEmail(usize),
}

/// 目标目录当下的状态，决定「能不能开跑」与「是否走 resume」。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetState {
    /// 干净：不存在，或空目录。
    Fresh,
    /// 只剩 `.git` 与进度文件，可续跑。
    Resumable,
    /// 有其他内容，驱动层会拒绝覆盖。
    Occupied,
    /// 是个文件而不是目录。
    File,
}

/// 一次校验需要的输入文本（已从输入框读出、未裁剪以外的加工）。
#[derive(Clone, Debug, Default)]
pub struct Draft {
    pub source: String,
    pub target: String,
    pub from_rev: String,
    pub domain: String,
    pub trunk: String,
    pub branches: String,
    pub tags: String,
    pub main_branch: String,
    /// (SVN 账号, Git name, email)；后两项可以留空。
    pub authors: Vec<(String, String, String)>,
}

/// Git 身份是 fast-import 的单行协议，尖括号与换行会直接破坏流，必须前置拦截。
pub fn valid_git_name(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && !value.chars().any(|c| matches!(c, '<' | '>' | '\n' | '\r'))
}

/// 邮箱要求 `本地@域名`，且不含空白、尖括号或第二个 `@`。
pub fn valid_git_email(value: &str) -> bool {
    let value = value.trim();
    let Some((local, domain)) = value.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.is_empty()
        && !domain.contains('@')
        && !value
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '<' | '>' | '\n' | '\r'))
}

/// 邮箱域要求形如 `example.com`（与 CLI 的 `--email-domain` 同规则）。
pub fn valid_email_domain(value: &str) -> bool {
    let value = value.trim();
    value.contains('.') && !value.contains([' ', '@']) && !value.contains(['<', '>', '\n', '\r'])
}

/// 布局路径段：去掉首尾斜杠后非空、不含空白。
pub fn valid_path_segment(value: &str) -> bool {
    let value = value.trim().trim_matches('/');
    !value.is_empty() && !value.chars().any(char::is_whitespace)
}

/// Git 分支名：不含空白与路径分隔符。
pub fn valid_branch_name(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && !value.contains([' ', '/', '\\', '@'])
}

/// 驱动层要求目标目录不存在或只残留上次中断的产物，这里给出同一判定。
pub fn inspect_target(path: &Path) -> TargetState {
    if !path.exists() {
        return TargetState::Fresh;
    }
    if !path.is_dir() {
        return TargetState::File;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        return TargetState::Occupied;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name != ".git" && name != PROGRESS_FILE_NAME {
            return TargetState::Occupied;
        }
    }
    if path.join(".git").exists() || path.join(PROGRESS_FILE_NAME).exists() {
        TargetState::Resumable
    } else {
        TargetState::Fresh
    }
}

/// 步骤 1 的校验：源、目标目录、起始修订。
pub fn check_scope(draft: &Draft, pick: Granularity) -> Option<Issue> {
    if draft.source.trim().is_empty() {
        return Some(Issue::SourceEmpty);
    }
    if draft.target.trim().is_empty() {
        return Some(Issue::TargetEmpty);
    }
    if pick == Granularity::From && parse_positive_revision(&draft.from_rev).is_none() {
        return Some(Issue::FromRevision);
    }
    match inspect_target(Path::new(draft.target.trim())) {
        TargetState::Occupied => Some(Issue::TargetOccupied),
        TargetState::File => Some(Issue::TargetIsFile),
        _ => None,
    }
}

/// 步骤 2 的校验：作者表的 Git 身份与默认邮箱域。
/// 一行两项都留空视为「不映射」，由驱动层按默认域补全，因此不报错。
pub fn check_authors(draft: &Draft) -> Option<Issue> {
    for (index, (_svn, name, email)) in draft.authors.iter().enumerate() {
        if name.trim().is_empty() && email.trim().is_empty() {
            continue;
        }
        if !name.trim().is_empty() && !valid_git_name(name) {
            return Some(Issue::AuthorName(index));
        }
        if !email.trim().is_empty() && !valid_git_email(email) {
            return Some(Issue::AuthorEmail(index));
        }
    }
    let needs_domain = draft
        .authors
        .iter()
        .any(|(_svn, _name, email)| email.trim().is_empty());
    if needs_domain && !valid_email_domain(&draft.domain) {
        return Some(Issue::EmailDomain);
    }
    None
}

/// 步骤 3 的校验：布局段名与主干分支名。
pub fn check_layout(draft: &Draft) -> Option<Issue> {
    layout_of(draft).err()
}

/// 校验通过则拼出库层布局对象。
pub fn layout_of(draft: &Draft) -> Result<MigrationLayout, Issue> {
    if !valid_path_segment(&draft.trunk) {
        return Err(Issue::TrunkSegment);
    }
    if !valid_path_segment(&draft.branches) {
        return Err(Issue::BranchesSegment);
    }
    if !valid_path_segment(&draft.tags) {
        return Err(Issue::TagsSegment);
    }
    if !valid_branch_name(&draft.main_branch) {
        return Err(Issue::MainBranch);
    }
    Ok(MigrationLayout {
        trunk: draft.trunk.trim().trim_matches('/').to_string(),
        branches: draft.branches.trim().trim_matches('/').to_string(),
        tags: draft.tags.trim().trim_matches('/').to_string(),
        main_branch: draft.main_branch.trim().to_string(),
    })
}

/// 日志条目里的作者按首次出现顺序去重；空账号丢掉，驱动层会补 `unknown`。
pub fn distinct_authors<'a, I: Iterator<Item = &'a str>>(authors: I) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for author in authors {
        let author = author.trim();
        if author.is_empty() {
            continue;
        }
        if seen.insert(author.to_string()) {
            out.push(author.to_string());
        }
    }
    out
}

/// 进度步读驱动层每批原子写入的进度文件，不需要额外的共享状态。
pub fn read_progress(target_dir: &Path) -> Option<MigrationProgress> {
    MigrationProgress::read(&progress_path_for(target_dir)).ok()
}

#[derive(serde::Serialize, serde::Deserialize)]
struct AuthorEntry {
    svn: String,
    name: String,
    email: String,
}

fn migrations_dir() -> std::path::PathBuf {
    app_data_dir().join("migrations")
}

/// 作者映射按仓库 UUID 隔离：同名账号在不同库里可能对应不同的人。
pub fn authors_path(uuid: &str) -> std::path::PathBuf {
    let safe: String = uuid
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    migrations_dir().join(format!("authors-{safe}.json"))
}

pub fn load_authors(uuid: &str) -> Vec<(String, String, String)> {
    std::fs::read_to_string(authors_path(uuid))
        .ok()
        .and_then(|text| serde_json::from_str::<Vec<AuthorEntry>>(&text).ok())
        .unwrap_or_default()
        .into_iter()
        .map(|entry| (entry.svn, entry.name, entry.email))
        .collect()
}

pub fn save_authors(uuid: &str, rows: &[(String, String, String)]) {
    let _ = std::fs::create_dir_all(migrations_dir());
    let entries: Vec<AuthorEntry> = rows
        .iter()
        .filter(|(_svn, name, email)| !(name.trim().is_empty() && email.trim().is_empty()))
        .map(|(svn, name, email)| AuthorEntry {
            svn: svn.clone(),
            name: name.clone(),
            email: email.clone(),
        })
        .collect();
    if let Ok(text) = serde_json::to_string_pretty(&entries) {
        let _ = std::fs::write(authors_path(uuid), text);
    }
}

/// 由向导输入构造库层请求。
pub fn build_request(
    draft: &Draft,
    pick: Granularity,
    resume: bool,
    cancel: Arc<AtomicBool>,
) -> Result<MigrationRequest, Issue> {
    if draft.source.trim().is_empty() {
        return Err(Issue::SourceEmpty);
    }
    let granularity = match pick {
        Granularity::Full => HistoryGranularity::Full,
        Granularity::Snapshot => HistoryGranularity::Snapshot,
        Granularity::From => {
            let revision = parse_positive_revision(&draft.from_rev).ok_or(Issue::FromRevision)?;
            HistoryGranularity::From(revision)
        }
    };
    let layout = layout_of(draft)?;
    let mut authors = svn_core::migrate::report::AuthorMap::new(&draft.domain);
    for (svn, name, email) in &draft.authors {
        if email.trim().is_empty() {
            continue;
        }
        let git_name = if name.trim().is_empty() {
            svn.as_str()
        } else {
            name.trim()
        };
        authors.insert(svn, git_name, email.trim());
    }
    let mut request = MigrationRequest::new(
        draft.source.trim().to_string(),
        PathBuf::from(draft.target.trim()),
    );
    request.granularity = granularity;
    request.layout = layout;
    request.authors = authors;
    request.resume = resume;
    request.cancel = cancel;
    Ok(request)
}

/// 迁移向导的状态机：步骤游标 + 各步输入 + 异步加载标记。
#[derive(Clone)]
pub struct Wizard {
    pub step: usize,
    pub source: Entity<InputState>,
    pub target: Entity<InputState>,
    pub from_rev: Entity<InputState>,
    pub domain: Entity<InputState>,
    pub trunk: Entity<InputState>,
    pub branches: Entity<InputState>,
    pub tags: Entity<InputState>,
    pub main_branch: Entity<InputState>,
    pub granularity: Granularity,
    pub authors: Vec<AuthorRow>,
    /// 已加载作者对应的仓库 UUID，用于持久化与「换源后重新加载」判断。
    pub authors_uuid: Option<String>,
    pub precheck: Option<Precheck>,
    /// 探测/取日志进行中（与全局 `busy` 分开，避免锁住其它入口）。
    pub loading: bool,
    pub error: Option<String>,
    pub report: Option<MigrationReport>,
    pub progress: Option<MigrationProgress>,
    pub aborted: bool,
}

impl Wizard {
    /// 读一遍输入框，得到纯文本快照，供校验与构造请求。
    pub fn draft(&self, cx: &App) -> Draft {
        let text = |input: &Entity<InputState>| input.read(cx).value().trim().to_string();
        Draft {
            source: text(&self.source),
            target: text(&self.target),
            from_rev: text(&self.from_rev),
            domain: text(&self.domain),
            trunk: text(&self.trunk),
            branches: text(&self.branches),
            tags: text(&self.tags),
            main_branch: text(&self.main_branch),
            authors: self
                .authors
                .iter()
                .map(|row| {
                    (
                        row.svn.clone(),
                        row.name.read(cx).value().trim().to_string(),
                        row.email.read(cx).value().trim().to_string(),
                    )
                })
                .collect(),
        }
    }

    /// 探测缓存是否仍对应当前输入（换源或改起始修订都要重新取日志）。
    pub fn precheck_matches(&self, key: &str) -> bool {
        self.precheck.as_ref().is_some_and(|info| info.key == key)
    }
}

/// 探测缓存的键：来源、粒度、起始修订任一变化都要重新取日志。
pub fn probe_key(source: &str, pick: Granularity, from_rev: &str) -> String {
    let tail = match pick {
        Granularity::From => from_rev.trim(),
        _ => "",
    };
    format!("{}\u{1}{:?}\u{1}{tail}", source.trim(), pick)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    #[test]
    fn next_step_stops_at_review() {
        assert_eq!(next_step(STEP_SOURCE), STEP_AUTHORS);
        assert_eq!(next_step(STEP_AUTHORS), STEP_LAYOUT);
        assert_eq!(next_step(STEP_LAYOUT), STEP_REVIEW);
        assert_eq!(next_step(STEP_REVIEW), STEP_REVIEW);
    }

    #[test]
    fn ignores_plain_launch_arguments() {
        assert!(parse_cli(&args("/some/wc")).is_none());
        assert!(parse_cli(&args("--version")).is_none());
    }

    #[test]
    fn parses_the_documented_flags() {
        let cli = parse_cli(&args(
            "--migrate-to-git /tmp/out.git --source file:///srv/repo --history=from:400 --trunk-name=master --email-domain=corp.example --resume",
        ))
        .unwrap()
        .unwrap();
        assert_eq!(cli.target, PathBuf::from("/tmp/out.git"));
        assert_eq!(cli.source.as_deref(), Some("file:///srv/repo"));
        assert_eq!(cli.granularity, HistoryGranularity::From(400));
        assert_eq!(cli.main_branch, "master");
        assert_eq!(cli.email_domain, "corp.example");
        assert!(cli.resume);
    }

    #[test]
    fn defaults_to_full_history_and_main() {
        let cli = parse_cli(&args("--migrate-to-git /tmp/out.git"))
            .unwrap()
            .unwrap();
        assert_eq!(cli.granularity, HistoryGranularity::Full);
        assert_eq!(cli.main_branch, "main");
        assert_eq!(cli.email_domain, "svn.local");
        assert!(!cli.resume);
        assert!(cli.source.is_none());
        let request = cli.request("wc".to_string());
        assert_eq!(request.layout.main_reference(), "refs/heads/main");
        assert_eq!(request.source, "wc");
    }

    #[test]
    fn rejects_invalid_values() {
        for text in [
            "--migrate-to-git",
            "--migrate-to-git /tmp/x --history=recent",
            "--migrate-to-git /tmp/x --history=from:",
            "--migrate-to-git /tmp/x --trunk-name=feature/x",
            "--migrate-to-git /tmp/x --email-domain=no-dot",
        ] {
            let error = parse_cli(&args(text)).unwrap().unwrap_err();
            assert!(!error.is_empty(), "{text} 应给出原因");
        }
    }

    #[test]
    fn granularity_forms_map_to_request() {
        for (text, expected) in [
            ("full", HistoryGranularity::Full),
            ("snapshot", HistoryGranularity::Snapshot),
            ("from:7", HistoryGranularity::From(7)),
        ] {
            let cli = parse_cli(&args(&format!("--migrate-to-git /tmp/x --history={text}")))
                .unwrap()
                .unwrap();
            assert_eq!(cli.granularity, expected, "{text}");
        }
    }
}

#[cfg(test)]
mod wizard_tests {
    use super::*;

    fn draft() -> Draft {
        Draft {
            source: "file:///srv/repo".to_string(),
            target: unique_dir("target").to_string_lossy().into_owned(),
            from_rev: String::new(),
            domain: "corp.example".to_string(),
            trunk: "trunk".to_string(),
            branches: "branches".to_string(),
            tags: "tags".to_string(),
            main_branch: "main".to_string(),
            authors: Vec::new(),
        }
    }

    fn unique_dir(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        std::env::temp_dir().join(format!(
            "gpuisvn-wizard-{tag}-{}-{nanos}",
            std::process::id()
        ))
    }

    #[test]
    fn scope_step_blocks_an_occupied_target() {
        let mut base = draft();
        assert_eq!(check_scope(&base, Granularity::Full), None);
        base.source = "  ".to_string();
        assert_eq!(
            check_scope(&base, Granularity::Full),
            Some(Issue::SourceEmpty)
        );
        base = draft();
        base.from_rev = "abc".to_string();
        assert_eq!(
            check_scope(&base, Granularity::From),
            Some(Issue::FromRevision)
        );

        let dir = unique_dir("occupied");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("keep.txt"), "x").unwrap();
        base.target = dir.to_string_lossy().into_owned();
        assert_eq!(
            check_scope(&base, Granularity::Full),
            Some(Issue::TargetOccupied)
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn leftovers_from_an_interrupted_run_stay_resumable() {
        let dir = unique_dir("resume");
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(progress_path_for(&dir), "{}").unwrap();
        assert_eq!(inspect_target(&dir), TargetState::Resumable);

        let file = unique_dir("afile");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(inspect_target(&file), TargetState::File);
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_file(&file).unwrap();
    }

    #[test]
    fn author_step_rejects_protocol_breaking_characters() {
        let mut base = draft();
        base.authors = vec![("dev".to_string(), "A <b>".to_string(), String::new())];
        assert_eq!(check_authors(&base), Some(Issue::AuthorName(0)));
        base.authors = vec![("dev".to_string(), "Dev".to_string(), "a@b@c".to_string())];
        assert_eq!(check_authors(&base), Some(Issue::AuthorEmail(0)));
        // 两项都留空 = 不映射，走默认域补全；此时默认域必须合法。
        base.authors = vec![("dev".to_string(), String::new(), String::new())];
        base.domain = "no-dot".to_string();
        assert_eq!(check_authors(&base), Some(Issue::EmailDomain));
        base.domain = "corp.example".to_string();
        assert_eq!(check_authors(&base), None);
    }

    #[test]
    fn layout_step_rejects_separators_and_blanks() {
        let mut base = draft();
        base.main_branch = "feature/x".to_string();
        assert_eq!(check_layout(&base), Some(Issue::MainBranch));
        base.main_branch = "master".to_string();
        base.trunk = "  ".to_string();
        assert_eq!(check_layout(&base), Some(Issue::TrunkSegment));
        let layout = layout_of(&base).unwrap_err();
        assert_eq!(layout, Issue::TrunkSegment);
    }

    #[test]
    fn request_carries_granularity_layout_and_author_map() {
        let mut base = draft();
        base.from_rev = "400".to_string();
        base.trunk = "/source/trunk/".to_string();
        base.authors = vec![(
            "dev".to_string(),
            "Dev One".to_string(),
            "d@e.com".to_string(),
        )];
        let request = build_request(
            &base,
            Granularity::From,
            true,
            Arc::new(AtomicBool::new(false)),
        )
        .unwrap();
        assert_eq!(request.granularity, HistoryGranularity::From(400));
        assert_eq!(request.layout.trunk, "source/trunk");
        assert_eq!(request.layout.main_reference(), "refs/heads/main");
        assert!(request.resume);
        assert_eq!(
            request.authors.resolve("dev").0,
            ("Dev One".into(), "d@e.com".into())
        );
        assert!(!request.authors.resolve("guest").1);
    }

    #[test]
    fn distinct_authors_keep_first_appearance() {
        let rows = ["alice", "bob", " alice ", "", "bob"];
        assert_eq!(
            distinct_authors(rows.iter().copied()),
            vec!["alice".to_string(), "bob".to_string()]
        );
    }

    #[test]
    fn progress_step_reads_the_drivers_file() {
        let dir = unique_dir("progress");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(read_progress(&dir).is_none());
        let mut progress = MigrationProgress::new(
            "file:///srv/repo",
            "uuid",
            &dir,
            HistoryGranularity::Full,
            &MigrationLayout::default(),
            40,
            "digest",
            "2026-12-11T00:00:00Z",
        );
        progress.total_revisions = 40;
        progress.record_batch(20, 20, 0);
        progress.write_atomic(&progress_path_for(&dir)).unwrap();
        let read = read_progress(&dir).unwrap();
        assert_eq!(read.last_completed_revision, 20);
        assert_eq!(read.percent(), 50);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn probe_key_follows_the_source_and_the_start_revision() {
        let full = probe_key("file:///a", Granularity::Full, "");
        assert_eq!(full, probe_key(" file:///a ", Granularity::Full, "9"));
        assert_ne!(full, probe_key("file:///b", Granularity::Full, ""));
        assert_ne!(full, probe_key("file:///a", Granularity::Snapshot, ""));
        assert_ne!(
            probe_key("file:///a", Granularity::From, "5"),
            probe_key("file:///a", Granularity::From, "6")
        );
    }
}
