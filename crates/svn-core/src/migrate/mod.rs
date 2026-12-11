//! SVN→Git 迁移：纯逻辑层 + 驱动编排。
//!
//! `planner`/`fastimport`/`progress`/`report` 只做「数据 → 计划 → 流文本 → 状态」的换算，
//! 不 spawn 进程，因此几万修订的映射规则可以用普通单测覆盖，不依赖本机是否装了 svn/git。
//! 本文件是对外的驱动入口 [`migrate`]：采集 SVN 内容、按批喂给 `git fast-import`、落进度文件。

pub mod fastimport;
pub mod planner;
pub mod progress;
pub mod report;
pub mod source;

use serde::{Deserialize, Serialize};

/// 历史粒度：向导第 1 步的三档选择。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoryGranularity {
    /// 从 r1 起完整历史。
    Full,
    /// 从指定修订起。首个 commit 是孤儿根，历史不完整（在计划与报告中明示）。
    From(u64),
    /// 只导出当前快照，产出一个 commit。
    Snapshot,
}

impl HistoryGranularity {
    /// planner 需要的起始修订下界；`None` 表示不裁剪。
    /// 快照模式不走逐修订计划，由驱动层单独处理。
    pub fn start_revision(&self) -> Option<u64> {
        match self {
            Self::Full => None,
            Self::From(rev) => Some(*rev),
            Self::Snapshot => None,
        }
    }

    pub fn is_snapshot(&self) -> bool {
        matches!(self, Self::Snapshot)
    }
}

/// 仓库标准布局到 Git ref 的映射规则，默认值与 `list_branch_layout` 一致。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationLayout {
    /// trunk 在仓库根下的路径段（不带首斜杠），例如 `trunk`。
    pub trunk: String,
    /// 分支容器路径段，例如 `branches`。
    pub branches: String,
    /// 标签容器路径段，例如 `tags`。
    pub tags: String,
    /// trunk 映射到的 Git 分支名。
    pub main_branch: String,
}

impl Default for MigrationLayout {
    fn default() -> Self {
        Self {
            trunk: "trunk".to_string(),
            branches: "branches".to_string(),
            tags: "tags".to_string(),
            main_branch: "main".to_string(),
        }
    }
}

impl MigrationLayout {
    /// trunk 对应的完整 ref。
    pub fn main_reference(&self) -> String {
        format!("refs/heads/{}", self.main_branch)
    }

    pub fn branch_reference(&self, name: &str) -> String {
        format!("refs/heads/{name}")
    }

    pub fn tag_reference(&self, name: &str) -> String {
        format!("refs/tags/{name}")
    }

    /// 去掉仓库根前缀与首斜杠，得到布局相对路径。
    fn normalize(&self, svn_path: &str) -> String {
        svn_path
            .trim()
            .trim_start_matches('/')
            .trim_end_matches('/')
            .to_string()
    }

    fn under<'p>(&self, normalized: &'p str, container: &str) -> Option<&'p str> {
        let container = container.trim_matches('/');
        if container.is_empty() {
            return None;
        }
        normalized
            .strip_prefix(container)?
            .strip_prefix('/')
            .filter(|rest| !rest.is_empty())
    }

    /// 按 ref 前缀回推仓库根路径。planner 的 `ref_roots` 缺项时（分支被压平改名以外的兜底场景）用这条。
    fn root_for_reference(&self, reference: &str) -> String {
        if reference == self.main_reference() {
            format!("/{}", self.trunk.trim_matches('/'))
        } else if let Some(name) = reference.strip_prefix("refs/heads/") {
            format!("/{}/{}", self.branches.trim_matches('/'), name)
        } else if let Some(name) = reference.strip_prefix("refs/tags/") {
            format!("/{}/{}", self.tags.trim_matches('/'), name)
        } else {
            "/".to_string()
        }
    }
}

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use fastimport::{
    svn_timestamp, CommitInput, FastImportStream, FileChange, GitIdentity, TagInput,
    MODE_EXECUTABLE, MODE_FILE, MODE_SYMLINK,
};
use planner::{plan_with_roots, RefOp, RevisionPlan};
use report::{AuthorMap, MigrationReport};
use source::{NodeProps, RepoSource};

use crate::git::{self, GitError};
use crate::svn::SvnError;
use crate::SvnLogEntry;

/// 单个文件在 Git 侧允许承载的上限，超过则跳过并计入报告。
const MAX_FILE_BYTES: u64 = 256 * 1024 * 1024;
/// 超过该值仍迁移，但在报告里留一条提醒。
const LARGE_FILE_BYTES: u64 = 64 * 1024 * 1024;
/// 一个 fast-import 进程承载的修订数上限。批次越大进程越少，但取消粒度与内存占用越粗。
const DEFAULT_BATCH_REVISIONS: u64 = 200;
/// 流内 `option max-mem`（实测 `--max-mem` 不是命令行选项）。
const FAST_IMPORT_MAX_MEM: &str = "256m";
/// 流内 `feature` 之前的活跃分支数设置。
const FAST_IMPORT_ACTIVE_BRANCHES: u32 = 64;
const FALLBACK_GIT_NAME: &str = "Migrated";
const FALLBACK_GIT_EMAIL: &str = "migrated@svn.local";
const SVN_REVISION_TRAILER: &str = "SVN-Revision:";

/// 一次迁移的请求参数。
#[derive(Debug, Clone)]
pub struct MigrationRequest {
    /// 工作副本路径或仓库 URL。
    pub source: String,
    /// 目标 git 目录。必须不存在，或只残留上次中断留下的 `.git` 与进度文件。
    pub target_dir: PathBuf,
    pub granularity: HistoryGranularity,
    pub layout: MigrationLayout,
    /// SVN 账号 → Git 身份的映射，未命中回落到默认域。
    pub authors: AuthorMap,
    /// 每个 fast-import 进程承载的修订数，0 按默认值处理。
    pub batch_revisions: u64,
    /// 目标目录已有进度时是否续跑；为假则直接报错，避免半途重写。
    pub resume: bool,
    /// 取消标志：只在批次边界生效，当前批整批作废。
    pub cancel: Arc<AtomicBool>,
}

impl MigrationRequest {
    pub fn new(source: impl Into<String>, target_dir: impl Into<PathBuf>) -> Self {
        Self {
            source: source.into(),
            target_dir: target_dir.into(),
            granularity: HistoryGranularity::Full,
            layout: MigrationLayout::default(),
            authors: AuthorMap::new("svn.local"),
            batch_revisions: DEFAULT_BATCH_REVISIONS,
            resume: false,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn batch_size(&self) -> usize {
        self.batch_revisions.max(1) as usize
    }
}

/// 迁移结果：报告 + 最终进度快照。
#[derive(Debug, Clone)]
pub struct MigrationOutcome {
    pub report: MigrationReport,
    pub progress: progress::MigrationProgress,
    pub aborted: bool,
}

/// 记录每个分支已写入的 SVN 修订序列（升序），用于把「父修订」定位到某个已有提交。
///
/// 定位结果分两种表达（均为 Apple Git 2.54 实测）：
/// - 已落盘的提交 → `<ref>~N`（fast-import 只接受 `~`，`^N` 形式的「第 N 个父」会被拒）。
/// - 同一个 fast-import 进程内刚写出的提交 → 只能引用 `mark :N`，
///   因为对象还没进对象库，`ref~N` 解析不到（实测报 `invalid ref name or SHA1 expression`）。
#[derive(Debug, Default, Clone)]
pub struct RefTips {
    lists: HashMap<String, Vec<u64>>,
}

impl RefTips {
    pub fn record(&mut self, reference: &str, revision: u64) {
        let list = self.lists.entry(reference.to_string()).or_default();
        if list.last() != Some(&revision) {
            list.push(revision);
        }
    }

    pub fn forget(&mut self, reference: &str) {
        self.lists.remove(reference);
    }

    pub fn set(&mut self, reference: String, revisions: Vec<u64>) {
        self.lists.insert(reference, revisions);
    }

    pub fn revisions(&self, reference: &str) -> Option<&[u64]> {
        self.lists.get(reference).map(Vec::as_slice)
    }

    pub fn contains(&self, reference: &str) -> bool {
        self.revisions(reference)
            .is_some_and(|list| !list.is_empty())
    }

    /// 该 ref 在 `revision`（含）之前是否已有提交。
    pub fn exists_at(&self, reference: &str, revision: u64) -> bool {
        self.revisions(reference)
            .is_some_and(|list| list.first().is_some_and(|first| *first <= revision))
    }

    /// 该 ref 上最后一个 ≤ `revision` 的提交，返回它在序列中的下标与修订号。
    /// 返回 `None` 表示没有可用祖先（根提交或该分支尚未迁移）。
    pub fn locate(&self, reference: &str, revision: u64) -> Option<(usize, u64)> {
        let list = self.revisions(reference)?;
        let index = match list.binary_search(&revision) {
            Ok(found) => found,
            Err(insert) => insert.checked_sub(1)?,
        };
        Some((index, list[index]))
    }

    /// 批次开始时的落盘快照：各 ref 此时已有多少个提交。
    /// 下标小于该数量的提交可以直接用 `<ref>~N` 引用，大于等于的还在流里，只能用 mark。
    pub fn disk_counts(&self) -> HashMap<String, usize> {
        self.lists
            .iter()
            .map(|(reference, list)| (reference.clone(), list.len()))
            .collect()
    }
}

/// 从提交信息里解析 `SVN-Revision:` 尾注，续跑时用它还原「ref → 已写修订序列」。
pub fn svn_revision_of(message: &str) -> Option<u64> {
    message.lines().rev().find_map(|line| {
        line.trim()
            .strip_prefix(SVN_REVISION_TRAILER)
            .and_then(|value| value.trim().parse::<u64>().ok())
    })
}

fn git_error(error: GitError) -> SvnError {
    SvnError::CommandFailed(error.to_string())
}

/// 执行迁移。等到完成或取消才返回，调用方负责放到后台任务里。
pub async fn migrate(request: &MigrationRequest) -> Result<MigrationOutcome, SvnError> {
    let source = source::probe(&request.source).await?;
    ensure_target_dir(&request.target_dir)?;
    if request.granularity.is_snapshot() {
        migrate_snapshot(request, &source).await
    } else {
        migrate_history(request, &source).await
    }
}

/// 目标目录必须不存在。已存在的目录只允许残留 `.git` 与进度文件（上次中断），
/// 其余内容可能是用户数据，直接拒绝而不是覆盖。
fn ensure_target_dir(target_dir: &Path) -> Result<(), SvnError> {
    if !target_dir.exists() {
        return Ok(());
    }
    let entries = std::fs::read_dir(target_dir).map_err(SvnError::from)?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name != ".git" && name != progress::PROGRESS_FILE_NAME {
            return Err(SvnError::InvalidArguments(format!(
                "目标目录非空: {}",
                target_dir.display()
            )));
        }
    }
    Ok(())
}

async fn migrate_history(
    request: &MigrationRequest,
    src: &RepoSource,
) -> Result<MigrationOutcome, SvnError> {
    let target = request.target_dir.as_path();
    let progress_path = progress::progress_path_for(target);
    let resuming = target.join(".git").exists();
    if resuming && !request.resume {
        return Err(SvnError::InvalidArguments(format!(
            "目标目录已有 git 仓库，需要 resume 才能继续: {}",
            target.display()
        )));
    }
    if !resuming {
        git::init_repository(target).await.map_err(git_error)?;
    }

    let mut report = MigrationReport::default();
    let mut authors = request.authors.clone();
    let mut progress = progress::MigrationProgress::new(
        &src.root_url,
        &src.repository_uuid,
        target,
        request.granularity,
        &request.layout,
        src.head_revision,
        &progress::author_map_digest(&authors.sorted_entries()),
        "",
    );
    let mut tips = RefTips::default();
    if resuming {
        let existing = progress::MigrationProgress::read(&progress_path)
            .map_err(SvnError::InvalidArguments)?;
        existing
            .resume_check(&progress)
            .map_err(|reason| SvnError::InvalidArguments(reason.as_str().to_string()))?;
        tips = rebuild_tips(target).await?;
        progress = existing;
        report.push_note(format!(
            "resume after r{}",
            progress.last_completed_revision
        ));
    }

    // 始终从 start 取全量日志：分支根识别与 ref 命名依赖完整前缀，
    // 只取「未迁移区间」会让同一分支第二次出现时换一个新 ref。
    let start = request.granularity.start_revision().unwrap_or(1).max(1);
    let entries = source::revisions(src, start, src.head_revision).await?;
    let planned = plan_with_roots(
        &entries,
        &request.layout,
        request.granularity.start_revision(),
    );
    progress.total_revisions = planned.revisions.len() as u64;
    report.first_revision = planned.revisions.first().map(|plan| plan.revision);
    report.last_revision = planned
        .revisions
        .last()
        .map(|plan| plan.revision)
        .unwrap_or(src.head_revision);

    let mut index = 0usize;
    while index < planned.revisions.len() {
        // 续跑时跳过已导入的修订（批次边界可能因 batch_revisions 变化而对不齐），
        // 否则同一修订会被二次写入，产生重复提交。
        while index < planned.revisions.len()
            && planned.revisions[index].revision <= progress.last_completed_revision
        {
            index += 1;
        }
        if index >= planned.revisions.len() {
            break;
        }
        if request.cancel.load(Ordering::Relaxed) {
            report.aborted = true;
            break;
        }
        let end = (index + request.batch_size()).min(planned.revisions.len());
        let last_revision = planned.revisions[end - 1].revision;
        let stats = run_batch(
            request,
            src,
            target,
            &planned.ref_roots,
            &planned.revisions[index..end],
            &mut tips,
            &mut report,
            &mut authors,
        )
        .await?;
        progress.record_batch(last_revision, stats.revisions, stats.skipped);
        progress.updated_at = stats.date;
        progress
            .write_atomic(&progress_path)
            .map_err(|error| SvnError::CommandFailed(error.to_string()))?;
        index = end;
    }

    report.unmapped_authors = unmapped_authors(&authors);
    finalize_head(target, &request.layout.main_reference(), &mut report).await;
    let aborted = report.aborted;
    Ok(MigrationOutcome {
        report,
        progress,
        aborted,
    })
}

struct BatchStats {
    /// 本批处理掉的修订数（含只打标签、没产生提交的修订），用于进度百分比。
    revisions: u64,
    skipped: u64,
    date: String,
}

/// 一批 = 一个 fast-import 进程：写完即关 stdin，退出码 0 表示本批 refs 已落盘，
/// 之后才写进度文件。中途失败或被取消则本批整批作废，可原样重跑而不产生重复提交。
#[allow(clippy::too_many_arguments)]
async fn run_batch(
    request: &MigrationRequest,
    src: &RepoSource,
    target: &Path,
    ref_roots: &HashMap<String, String>,
    plans: &[RevisionPlan],
    tips: &mut RefTips,
    report: &mut MigrationReport,
    authors: &mut AuthorMap,
) -> Result<BatchStats, SvnError> {
    let mut batcher = Batcher::new(request, src, ref_roots, tips, report, authors);
    for plan in plans {
        batcher.date = plan.date.clone();
        batcher.report.absorb_notes(plan.notes.clone());
        batcher.apply_revision(plan).await?;
    }
    let stats = BatchStats {
        revisions: plans.len() as u64,
        skipped: batcher.skipped,
        date: batcher.date.clone(),
    };
    if batcher.emitted == 0 {
        return Ok(stats);
    }

    let output = batcher.finish();
    let mut importer = git::FastImport::spawn(target).await.map_err(git_error)?;
    importer.write(&output.payload).await.map_err(git_error)?;
    importer.finish().await.map_err(git_error)?;

    // 引用删除要靠 git 补刀：实测 fast-import 的 `reset` 不会清掉已落盘的 ref。
    for reference in output.deletes {
        if output.touched.contains(&reference) {
            continue;
        }
        if let Err(error) = git::execute_git(&["update-ref", "-d", &reference], Some(target)).await
        {
            report.push_note(format!("cannot drop {reference}: {error}"));
        }
    }
    Ok(stats)
}

/// 一批攒出来的 fast-import 输入与收尾动作。
struct BatchOutput {
    payload: Vec<u8>,
    /// 计划删除的 ref：fast-import 的 `reset` 不会删已落盘引用，需要补 `update-ref -d`。
    deletes: Vec<String>,
    /// 本批写过提交的 ref：若同时出现在 deletes 里，说明删除后又被重建，保留新内容。
    touched: HashSet<String>,
}

/// 逐修订把计划换算成 fast-import 记录。同一修订内按 ref 合并成一个 commit，
/// 保证「一个 SVN 修订 = 每个受影响分支上的一个单亲提交」。
struct Batcher<'a> {
    layout: &'a MigrationLayout,
    granularity: HistoryGranularity,
    src: &'a RepoSource,
    ref_roots: &'a HashMap<String, String>,
    tips: &'a mut RefTips,
    report: &'a mut MigrationReport,
    authors: &'a mut AuthorMap,
    stream: FastImportStream,
    /// 批开始时已落盘的提交数，决定祖先能否用 `<ref>~N` 表达。
    disk_len: HashMap<String, usize>,
    /// 本流内 commit 的 mark：`(ref, 修订)` → 编号。
    marks: HashMap<(String, u64), u32>,
    /// 本流内写过提交的 ref，用于判断删除是否需要真的落盘。
    touched: HashSet<String>,
    /// 计划删除的 ref：fast-import 的 `reset` 不删已落盘引用，批次结束后补 `update-ref -d`。
    deletes: Vec<String>,
    skipped: u64,
    /// 已写入流的记录数（commit + tag + ref 删除），为 0 时不必启动 fast-import。
    emitted: usize,
    /// 本修订是否读到过 `svn:mergeinfo`，用于报告里的合并探测计数。
    mergeinfo_seen: bool,
    date: String,
}

impl<'a> Batcher<'a> {
    fn new(
        request: &'a MigrationRequest,
        src: &'a RepoSource,
        ref_roots: &'a HashMap<String, String>,
        tips: &'a mut RefTips,
        report: &'a mut MigrationReport,
        authors: &'a mut AuthorMap,
    ) -> Self {
        let mut stream = FastImportStream::new();
        stream.header(FAST_IMPORT_MAX_MEM, FAST_IMPORT_ACTIVE_BRANCHES);
        Self {
            layout: &request.layout,
            granularity: request.granularity,
            src,
            ref_roots,
            disk_len: tips.disk_counts(),
            marks: HashMap::new(),
            touched: HashSet::new(),
            deletes: Vec::new(),
            tips,
            report,
            authors,
            stream,
            skipped: 0,
            emitted: 0,
            mergeinfo_seen: false,
            date: String::new(),
        }
    }

    fn finish(mut self) -> BatchOutput {
        BatchOutput {
            payload: self.stream.finish(),
            deletes: self.deletes,
            touched: self.touched,
        }
    }

    async fn apply_revision(&mut self, plan: &RevisionPlan) -> Result<(), SvnError> {
        // 第一遍：按 ref 归组（保持计划顺序），识别本修订内新建的分支与被删的 ref。
        let mut groups: Vec<(String, Vec<&RefOp>)> = Vec::new();
        let mut cuts: HashMap<String, (Option<String>, Option<u64>)> = HashMap::new();
        let mut tags: Vec<&RefOp> = Vec::new();
        for op in &plan.ops {
            match op {
                RefOp::Tag { .. } => tags.push(op),
                RefOp::DeleteRef { reference } => {
                    self.stream.delete_reference(reference);
                    self.tips.forget(reference);
                    self.deletes.push(reference.clone());
                    self.report.deleted_refs += 1;
                    self.emitted += 1;
                }
                RefOp::Branch {
                    reference,
                    from_reference,
                    from_revision,
                } => {
                    cuts.insert(reference.clone(), (from_reference.clone(), *from_revision));
                    Self::push_op(&mut groups, reference.clone(), op);
                }
                RefOp::Modify { reference, .. } | RefOp::Delete { reference, .. } => {
                    Self::push_op(&mut groups, reference.clone(), op);
                }
            }
        }

        // 第二遍：每个 ref 一个 commit。标签留到最后，才能指向本修订刚写出的分支顶端。
        self.mergeinfo_seen = false;
        for (reference, group) in groups {
            let cut = cuts.get(&reference).cloned().unwrap_or((None, None));
            self.write_branch_commit(&reference, cut, &group, plan)
                .await?;
        }
        for op in tags {
            if let RefOp::Tag {
                reference,
                from_reference,
                from_revision,
            } = op
            {
                self.write_tag(reference, from_reference.as_deref(), *from_revision, plan);
            }
        }
        if self.mergeinfo_seen {
            self.report.detected_merges += 1;
        }
        Ok(())
    }

    fn push_op<'o>(groups: &mut Vec<(String, Vec<&'o RefOp>)>, reference: String, op: &'o RefOp) {
        match groups.iter_mut().find(|(name, _)| *name == reference) {
            Some(entry) => entry.1.push(op),
            None => groups.push((reference, vec![op])),
        }
    }

    /// 分支新建（或续跑/From(N) 导致的未知 ref）用整棵树作根提交，其余按增量提交。
    async fn write_branch_commit(
        &mut self,
        reference: &str,
        cut: (Option<String>, Option<u64>),
        group: &[&RefOp],
        plan: &RevisionPlan,
    ) -> Result<(), SvnError> {
        let is_new = cut.0.is_some() || !self.tips.contains(reference);
        let from = if cut.0.is_some() {
            self.cut_from(reference, cut.0.as_deref(), cut.1)
        } else {
            self.resolve_from(reference, plan.revision.saturating_sub(1), reference)
        };
        let changes = if is_new {
            if cut.0.is_some() && from.is_none() {
                return Ok(());
            }
            self.tree_changes(reference, plan.revision).await?
        } else {
            self.incremental_changes(reference, group, plan.revision)
                .await?
        };
        if changes.is_empty() {
            return Ok(());
        }
        if is_new && reference != self.layout.main_reference() {
            self.report.branches += 1;
        }
        if is_new && cut.0.is_none() && !self.is_natural_root(plan.revision) {
            self.report.push_note(format!(
                "branch {reference} root reconstructed at r{}",
                plan.revision
            ));
        }
        self.write_commit(reference, from, plan, changes);
        Ok(())
    }

    /// 全量迁移的首个修订上，trunk 的根提交本来就是仓库起点，不必记成「重建」。
    fn is_natural_root(&self, revision: u64) -> bool {
        self.granularity == HistoryGranularity::Full && self.report.first_revision == Some(revision)
    }

    /// 分支切出的 `from`：来源 ref 上 ≤ 切出修订的提交。定位不了就按孤儿分支记说明并计跳过。
    fn cut_from(
        &mut self,
        reference: &str,
        from_ref: Option<&str>,
        from_rev: Option<u64>,
    ) -> Option<String> {
        let (Some(from_ref), Some(from_rev)) = (from_ref, from_rev) else {
            self.report.push_note(format!(
                "branch {reference} has no resolvable copyfrom source"
            ));
            self.skipped += 1;
            return None;
        };
        if !self.tips.contains(from_ref) {
            self.report.push_note(format!(
                "branch {reference} orphaned: source {from_ref} not migrated"
            ));
            return None;
        }
        match self.resolve_from(from_ref, from_rev, reference) {
            Some(from) => Some(from),
            None => {
                self.report.push_note(format!(
                    "branch {reference} root detached: ancestor of {from_ref}@{from_rev} unreachable"
                ));
                None
            }
        }
    }

    /// 把「某 ref 上 ≤ revision 的最后一个提交」写成 fast-import 认得的 `from` 目标。
    /// 流内提交只能给 mark，落盘提交给 `<ref>` / `<ref>~N` / `<ref>^0`。
    fn resolve_from(&self, reference: &str, revision: u64, for_reference: &str) -> Option<String> {
        let (index, found) = self.tips.locate(reference, revision)?;
        if let Some(mark) = self.marks.get(&(reference.to_string(), found)) {
            return Some(format!(":{mark}"));
        }
        let on_disk = self.disk_len.get(reference).copied().unwrap_or(0);
        if index >= on_disk {
            return None;
        }
        Some(disk_expression(reference, index, on_disk, for_reference))
    }

    /// 某 ref 的根目录在指定修订下的整棵树（快照式根提交）。
    async fn tree_changes(
        &mut self,
        reference: &str,
        revision: u64,
    ) -> Result<Vec<FileChange>, SvnError> {
        let root = self.root_of(reference);
        let tree = match source::list_tree(self.src, revision).await {
            Ok(entries) => entries,
            Err(error) => {
                self.report
                    .push_note(format!("cannot list tree for {reference}: {error}"));
                self.skipped += 1;
                return Ok(Vec::new());
            }
        };
        // `source::list_tree` 返回带首斜杠的仓库路径，这里只按前缀筛出该 ref 的文件。
        let prefix = format!("/{}/", root.trim_matches('/'));
        let paths: Vec<String> = tree
            .into_iter()
            .filter(|(path, is_dir)| !*is_dir && path.starts_with(&prefix))
            .map(|(path, _)| path)
            .collect();
        self.fetch_paths(&root, &paths, revision).await
    }

    async fn incremental_changes(
        &mut self,
        reference: &str,
        group: &[&RefOp],
        revision: u64,
    ) -> Result<Vec<FileChange>, SvnError> {
        let root = self.root_of(reference);
        let mut changes = Vec::new();
        let mut files: Vec<String> = Vec::new();
        let mut dirs: Vec<String> = Vec::new();
        for op in group {
            match *op {
                RefOp::Modify {
                    path,
                    directory: true,
                    ..
                } => dirs.push(self.repo_path(&root, path)),
                RefOp::Modify {
                    path,
                    directory: false,
                    ..
                } => files.push(self.repo_path(&root, path)),
                RefOp::Delete { path, .. } => {
                    changes.push(FileChange::Delete { path: path.clone() })
                }
                _ => {}
            }
        }
        changes.extend(self.fetch_paths(&root, &files, revision).await?);
        for dir in dirs {
            if let Some(change) = self.gitignore_change(&root, &dir, revision).await? {
                changes.push(change);
            }
        }
        Ok(changes)
    }

    /// 批量取属性 + 逐文件取内容，产出 inline 修改。属性整批失败时 `props_at` 已退化为逐个取。
    async fn fetch_paths(
        &mut self,
        root: &str,
        paths: &[String],
        revision: u64,
    ) -> Result<Vec<FileChange>, SvnError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }
        let props = source::props_at(self.src, paths, revision).await?;
        let mut out = Vec::new();
        for path in paths {
            let node = props.get(path).cloned().unwrap_or_default();
            self.note_props(path, &node);
            if let Some(change) = self.file_change(root, path, &node, revision).await {
                out.push(change);
            }
        }
        Ok(out)
    }

    /// `svn:ignore` → Git 原生 `.gitignore`。没有该属性时不产生变更，避免空提交。
    async fn gitignore_change(
        &mut self,
        root: &str,
        repo_dir: &str,
        revision: u64,
    ) -> Result<Option<FileChange>, SvnError> {
        let paths = [repo_dir.to_string()];
        let props = source::props_at(self.src, &paths, revision).await?;
        let Some(node) = props.get(repo_dir).cloned() else {
            return Ok(None);
        };
        self.note_props(repo_dir, &node);
        self.mergeinfo_seen |= node.has_mergeinfo;
        if node.ignores.is_empty() {
            return Ok(None);
        }
        let dir = workspace_path(root, repo_dir);
        let path = if dir.is_empty() {
            ".gitignore".to_string()
        } else {
            format!("{dir}/.gitignore")
        };
        Ok(Some(FileChange::Modify {
            path,
            mode: MODE_FILE,
            content: node.ignores.join("\n").into_bytes(),
        }))
    }

    /// 单个 SVN 节点 → 一个文件变更；返回 `None` 表示已计入跳过。
    async fn file_change(
        &mut self,
        root: &str,
        repo_path: &str,
        node: &NodeProps,
        revision: u64,
    ) -> Option<FileChange> {
        let path = workspace_path(root, repo_path);
        self.mergeinfo_seen |= node.has_mergeinfo;
        if let Some(target) = &node.symlink_target {
            return Some(FileChange::Modify {
                path,
                mode: MODE_SYMLINK,
                content: target.clone().into_bytes(),
            });
        }
        let bytes = match source::file_bytes(self.src, repo_path, revision).await {
            Ok(bytes) => bytes,
            Err(error) => {
                self.report
                    .push_note(format!("cannot read {repo_path}@{revision}: {error}"));
                self.report.skipped_paths.push(repo_path.to_string());
                self.skipped += 1;
                return None;
            }
        };
        let size = bytes.len() as u64;
        if size > MAX_FILE_BYTES {
            self.report.push_note(format!(
                "file too large to import: {repo_path} ({size} bytes)"
            ));
            self.report.skipped_paths.push(repo_path.to_string());
            self.skipped += 1;
            return None;
        }
        if size > LARGE_FILE_BYTES {
            self.report
                .push_note(format!("large file imported: {repo_path} ({size} bytes)"));
        }
        Some(FileChange::Modify {
            path,
            mode: if node.executable {
                MODE_EXECUTABLE
            } else {
                MODE_FILE
            },
            content: bytes,
        })
    }

    fn note_props(&mut self, repo_path: &str, node: &NodeProps) {
        if node.has_externals
            && !self
                .report
                .externals
                .iter()
                .any(|seen| seen == repo_path || seen.starts_with(&format!("{repo_path}/")))
        {
            self.report.externals.push(repo_path.to_string());
        }
    }

    fn write_commit(
        &mut self,
        reference: &str,
        from: Option<String>,
        plan: &RevisionPlan,
        changes: Vec<FileChange>,
    ) {
        let identity = self.identity(&plan.author, &plan.date);
        let input = CommitInput {
            reference: reference.to_string(),
            from,
            committer: identity.clone(),
            author: identity,
            message: plan.message.clone(),
            revision: plan.revision,
            changes,
        };
        match self.stream.commit(&input) {
            Ok(mark) => {
                self.marks
                    .insert((reference.to_string(), plan.revision), mark);
                self.touched.insert(reference.to_string());
                self.tips.record(reference, plan.revision);
                self.report.commits += 1;
                self.emitted += 1;
            }
            Err(error) => {
                self.report.push_note(format!(
                    "commit r{} on {reference} rejected: {error}",
                    plan.revision
                ));
                self.skipped += 1;
            }
        }
    }

    fn write_tag(
        &mut self,
        reference: &str,
        from_reference: Option<&str>,
        from_revision: Option<u64>,
        plan: &RevisionPlan,
    ) {
        let (Some(from_ref), Some(from_rev)) = (from_reference, from_revision) else {
            self.report
                .push_note(format!("tag {reference} has no resolvable copyfrom source"));
            self.skipped += 1;
            return;
        };
        // 标签的切出修订可能等于本修订（复制与提交同批），所以取到 revision 为止。
        let Some(from) = self.resolve_from(from_ref, from_rev.max(plan.revision), reference) else {
            self.report.push_note(format!(
                "tag {reference} skipped: source {from_ref} not migrated"
            ));
            self.skipped += 1;
            return;
        };
        let identity = self.identity(&plan.author, &plan.date);
        let input = TagInput {
            reference: reference.to_string(),
            from,
            tagger: identity,
            message: plan.message.clone(),
            revision: plan.revision,
        };
        match self.stream.tag(&input) {
            Ok(_) => {
                self.report.tags += 1;
                self.emitted += 1;
            }
            Err(error) => {
                self.report
                    .push_note(format!("tag {reference} rejected: {error}"));
                self.skipped += 1;
            }
        }
    }

    fn identity(&mut self, svn_author: &str, date: &str) -> GitIdentity {
        let ((name, email), mapped) = self.authors.resolve(svn_author);
        if !mapped {
            let known: HashSet<&str> = self
                .report
                .unmapped_authors
                .iter()
                .map(String::as_str)
                .collect();
            if !known.contains(svn_author) {
                self.report.unmapped_authors.push(svn_author.to_string());
            }
        }
        let (seconds, offset) = svn_timestamp(date);
        GitIdentity::new(&name, &email, &format!("{seconds} {offset}")).unwrap_or_else(|_| {
            self.report.push_note(format!(
                "invalid git identity for {svn_author}, using fallback"
            ));
            GitIdentity {
                name: FALLBACK_GIT_NAME.to_string(),
                email: FALLBACK_GIT_EMAIL.to_string(),
                timestamp: format!("{seconds} {offset}"),
            }
        })
    }

    fn root_of(&self, reference: &str) -> String {
        self.ref_roots
            .get(reference)
            .cloned()
            .unwrap_or_else(|| self.layout.root_for_reference(reference))
    }

    /// ref 工作区相对路径 → 仓库根相对路径（带首斜杠）。
    fn repo_path(&self, root: &str, path: &str) -> String {
        let root = root.trim_matches('/');
        if path.is_empty() || path == "." {
            format!("/{root}")
        } else {
            format!("/{root}/{path}")
        }
    }
}

/// 已落盘提交的 `from` 写法。`index` 是提交在序列中的下标，`on_disk` 是批开始时的提交数，
/// `for_reference` 是即将写入这条提交的 ref。
///
/// 三种实测行为：跨 ref 用裸 ref 名即可；同一 ref 用裸名会报
/// `can't create a branch from itself`，必须写成 `<ref>^0`；更早的提交用 `<ref>~N`
/// （`^N` 形式的「第 N 个父」会被 fast-import 拒绝）。
fn disk_expression(reference: &str, index: usize, on_disk: usize, for_reference: &str) -> String {
    let back = on_disk - 1 - index;
    if back > 0 {
        return format!("{reference}~{back}");
    }
    if reference == for_reference {
        format!("{reference}^0")
    } else {
        reference.to_string()
    }
}

fn unmapped_authors(authors: &AuthorMap) -> Vec<String> {
    authors
        .sorted_entries()
        .into_iter()
        .filter(|(_, name, email)| name == FALLBACK_GIT_NAME && email == FALLBACK_GIT_EMAIL)
        .map(|(svn, _, _)| svn)
        .collect()
}

/// 续跑时从 git 侧重建「ref → 已写修订序列」；进度文件只用作批次边界与一致性校验。
async fn rebuild_tips(target: &Path) -> Result<RefTips, SvnError> {
    let mut tips = RefTips::default();
    let refs = match git::list_refs(target).await {
        Ok(list) => list,
        // 空仓库还没有 ref，`show-ref` 以退出码 1 结束，按「全新开始」处理。
        Err(_) => return Ok(tips),
    };
    for (reference, _) in refs {
        if !reference.starts_with("refs/heads/") {
            continue;
        }
        let messages = git::rev_messages(target, &reference)
            .await
            .map_err(git_error)?;
        let mut revisions: Vec<u64> = messages
            .iter()
            .filter_map(|message| svn_revision_of(message))
            .collect();
        revisions.sort_unstable();
        revisions.dedup();
        if !revisions.is_empty() {
            tips.set(reference, revisions);
        }
    }
    Ok(tips)
}

/// fast-import 只写 refs，不动 HEAD：`git init` 的默认分支仍是 `master`（无继承）。
/// 迁移完成后把 HEAD 指到主干，产出的仓库直接 `git log` / `git checkout` 就可用。
async fn finalize_head(target: &Path, main_reference: &str, report: &mut MigrationReport) {
    let exists = git::list_refs(target)
        .await
        .map(|refs| {
            refs.iter()
                .any(|(reference, _)| reference == main_reference)
        })
        .unwrap_or(false);
    if !exists {
        return;
    }
    match git::execute_git(&["symbolic-ref", "HEAD", main_reference], Some(target)).await {
        Ok(_) => report.push_note(format!("HEAD -> {main_reference}")),
        Err(error) => report.push_note(format!("cannot point HEAD at {main_reference}: {error}")),
    }
}

/// 快照模式：只取 HEAD 下 trunk 的整棵树，产出一个根提交。
async fn migrate_snapshot(
    request: &MigrationRequest,
    src: &RepoSource,
) -> Result<MigrationOutcome, SvnError> {
    let target = request.target_dir.as_path();
    if !target.join(".git").exists() {
        git::init_repository(target).await.map_err(git_error)?;
    }

    let mut report = MigrationReport::default();
    let authors = request.authors.clone();
    let trunk = format!("/{}", request.layout.trunk.trim_matches('/'));
    let tree = source::list_tree(src, src.head_revision).await?;
    let prefix = format!("{trunk}/");
    let paths: Vec<String> = tree
        .into_iter()
        .filter(|(path, is_dir)| !*is_dir && path.starts_with(&prefix))
        .map(|(path, _)| path)
        .collect();
    let props = source::props_at(src, &paths, src.head_revision).await?;

    let mut changes = Vec::new();
    let mut skipped = 0u64;
    for path in &paths {
        let node = props.get(path).cloned().unwrap_or_default();
        if node.has_externals {
            report.externals.push(path.clone());
        }
        let change = if let Some(link) = &node.symlink_target {
            FileChange::Modify {
                path: workspace_path(&trunk, path),
                mode: MODE_SYMLINK,
                content: link.clone().into_bytes(),
            }
        } else {
            match source::file_bytes(src, path, src.head_revision).await {
                Ok(bytes) if (bytes.len() as u64) <= MAX_FILE_BYTES => FileChange::Modify {
                    path: workspace_path(&trunk, path),
                    mode: if node.executable {
                        MODE_EXECUTABLE
                    } else {
                        MODE_FILE
                    },
                    content: bytes,
                },
                Ok(bytes) => {
                    report.skipped_paths.push(path.clone());
                    report.push_note(format!(
                        "file too large to import: {path} ({} bytes)",
                        bytes.len()
                    ));
                    skipped += 1;
                    continue;
                }
                Err(error) => {
                    report.skipped_paths.push(path.clone());
                    report.push_note(format!("cannot read {path}: {error}"));
                    skipped += 1;
                    continue;
                }
            }
        };
        changes.push(change);
    }
    if changes.is_empty() {
        return Err(SvnError::InvalidArguments(
            "snapshot contains no importable files".to_string(),
        ));
    }

    let plan = snapshot_plan(src).await?;
    let ((name, email), mapped) = authors.resolve(&plan.author);
    if !mapped {
        report.unmapped_authors.push(plan.author.clone());
    }
    let (seconds, offset) = svn_timestamp(&plan.date);
    let identity =
        GitIdentity::new(&name, &email, &format!("{seconds} {offset}")).unwrap_or_else(|_| {
            GitIdentity {
                name: FALLBACK_GIT_NAME.to_string(),
                email: FALLBACK_GIT_EMAIL.to_string(),
                timestamp: format!("{seconds} {offset}"),
            }
        });

    let mut stream = FastImportStream::new();
    stream.header(FAST_IMPORT_MAX_MEM, FAST_IMPORT_ACTIVE_BRANCHES);
    let input = CommitInput {
        reference: request.layout.main_reference(),
        from: None,
        committer: identity.clone(),
        author: identity,
        message: plan.message.clone(),
        revision: plan.revision,
        changes,
    };
    stream.commit(&input).map_err(SvnError::InvalidArguments)?;
    let payload = stream.finish();

    let mut importer = git::FastImport::spawn(target).await.map_err(git_error)?;
    importer.write(&payload).await.map_err(git_error)?;
    importer.finish().await.map_err(git_error)?;

    report.commits = 1;
    report.first_revision = Some(plan.revision);
    report.last_revision = plan.revision;
    finalize_head(target, &request.layout.main_reference(), &mut report).await;

    let mut progress = progress::MigrationProgress::new(
        &src.root_url,
        &src.repository_uuid,
        target,
        request.granularity,
        &request.layout,
        src.head_revision,
        &progress::author_map_digest(&authors.sorted_entries()),
        &plan.date,
    );
    progress.total_revisions = 1;
    progress.record_batch(plan.revision, 1, skipped);
    progress
        .write_atomic(&progress::progress_path_for(target))
        .map_err(|error| SvnError::CommandFailed(error.to_string()))?;

    Ok(MigrationOutcome {
        report,
        progress,
        aborted: false,
    })
}

/// 快照的提交元数据取 HEAD 那次提交；取不到就用占位信息。
async fn snapshot_plan(src: &RepoSource) -> Result<RevisionPlan, SvnError> {
    let entry: Option<SvnLogEntry> = source::revisions(src, src.head_revision, src.head_revision)
        .await?
        .into_iter()
        .next();
    Ok(entry
        .map(|log| RevisionPlan {
            revision: log.revision,
            author: log.author,
            date: log.date,
            message: log.message,
            ops: Vec::new(),
            notes: Vec::new(),
        })
        .unwrap_or_else(|| RevisionPlan {
            revision: src.head_revision,
            author: String::new(),
            date: String::new(),
            message: format!("Snapshot of SVN r{}", src.head_revision),
            ops: Vec::new(),
            notes: Vec::new(),
        }))
}

/// 仓库根相对路径 → ref 工作区相对路径。
fn workspace_path(ref_root: &str, repo_path: &str) -> String {
    let repo = repo_path.trim_start_matches('/');
    let root = ref_root.trim_matches('/');
    repo.strip_prefix(root)
        .and_then(|rest| rest.strip_prefix('/'))
        .unwrap_or(repo)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn tips_from(entries: &[(&str, &[u64])]) -> RefTips {
        let mut tips = RefTips::default();
        for (reference, revisions) in entries {
            for revision in *revisions {
                tips.record(reference, *revision);
            }
        }
        tips
    }

    #[test]
    fn locate_and_disk_expressions_walk_back_with_tildes() {
        let tips = tips_from(&[("refs/heads/main", &[1, 2, 5, 9])]);
        assert_eq!(tips.locate("refs/heads/main", 9), Some((3, 9)));
        assert_eq!(tips.locate("refs/heads/main", 8), Some((2, 5)));
        assert_eq!(tips.locate("refs/heads/main", 4), Some((1, 2)));
        // 窗口早于首提交时没有可用祖先。
        assert_eq!(tips.locate("refs/heads/main", 0), None);
        assert_eq!(tips.locate("refs/heads/other", 5), None);

        // 跨 ref 用裸名，同 ref 用 `^0`，更早的提交用 `~N`。
        assert_eq!(
            disk_expression("refs/heads/main", 3, 4, "refs/heads/feature"),
            "refs/heads/main"
        );
        assert_eq!(
            disk_expression("refs/heads/main", 3, 4, "refs/heads/main"),
            "refs/heads/main^0"
        );
        assert_eq!(
            disk_expression("refs/heads/main", 1, 4, "refs/heads/feature"),
            "refs/heads/main~2"
        );
        assert_eq!(tips.disk_counts()["refs/heads/main"], 4);
    }

    #[test]
    fn recording_is_sorted_and_deduped() {
        let mut tips = RefTips::default();
        tips.record("refs/heads/a", 4);
        tips.record("refs/heads/a", 4);
        tips.record("refs/heads/a", 7);
        assert_eq!(tips.revisions("refs/heads/a"), Some(&[4u64, 7][..]));
        assert!(tips.contains("refs/heads/a"));
        assert!(tips.exists_at("refs/heads/a", 4));
        assert!(!tips.exists_at("refs/heads/a", 3));
        tips.forget("refs/heads/a");
        assert!(!tips.contains("refs/heads/a"));
    }

    #[test]
    fn trailer_reader_prefers_the_last_matching_line() {
        assert_eq!(
            svn_revision_of("fix: stuff\n\nSVN-Revision: 42\n"),
            Some(42)
        );
        assert_eq!(
            svn_revision_of("body mentions SVN-Revision: 1\n\nSVN-Revision: 9"),
            Some(9)
        );
        assert_eq!(svn_revision_of("no trailer here"), None);
        assert_eq!(svn_revision_of("SVN-Revision: not-a-number"), None);
    }

    #[test]
    fn ref_roots_and_workspace_paths_round_trip() {
        let layout = MigrationLayout::default();
        assert_eq!(
            layout.root_for_reference(&layout.main_reference()),
            "/trunk"
        );
        assert_eq!(
            layout.root_for_reference("refs/heads/feature1"),
            "/branches/feature1"
        );
        assert_eq!(layout.root_for_reference("refs/tags/v1"), "/tags/v1");
        assert_eq!(layout.root_for_reference("refs/notes/x"), "/");
        assert_eq!(
            workspace_path("/trunk", "/trunk/src/a.c"),
            "src/a.c".to_string()
        );
        assert_eq!(
            workspace_path("/branches/f1", "/branches/f1/x.txt"),
            "x.txt".to_string()
        );
        // 前缀不匹配时保持原样，交给上层判断。
        assert_eq!(workspace_path("/trunk", "/other/y"), "other/y".to_string());
    }

    #[test]
    fn target_guard_only_accepts_interrupted_leftovers() {
        let dir = std::env::temp_dir().join(format!(
            "gpuisvn-target-guard-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        // 不存在：允许。
        assert!(ensure_target_dir(&dir).is_ok());
        std::fs::create_dir_all(dir.join(".git")).unwrap();
        std::fs::write(progress::progress_path_for(&dir), "{}").unwrap();
        // 只有 .git 与进度文件：允许续跑。
        assert!(ensure_target_dir(&dir).is_ok());
        std::fs::write(dir.join("notes.txt"), "keep me").unwrap();
        // 夹着用户数据：拒绝而不是覆盖。
        assert!(matches!(
            ensure_target_dir(&dir),
            Err(SvnError::InvalidArguments(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_size_guard_keeps_at_least_one_revision() {
        let request = MigrationRequest::new("file:///repo", "/tmp/out");
        assert_eq!(request.batch_size(), DEFAULT_BATCH_REVISIONS as usize);
        let request = MigrationRequest {
            batch_revisions: 0,
            ..request
        };
        assert_eq!(request.batch_size(), 1);
    }

    // ---- 真机集成：需要 svnadmin + svn + git，缺任一就跳过 ----

    struct Fixture {
        root: PathBuf,
        url: String,
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn svn_run(root: &Path, args: &[&str]) -> String {
        let output = Command::new("svn")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "svn {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn git_run(repo: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .args(args)
            .current_dir(repo)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    impl Fixture {
        /// 标准布局仓库：r1 建目录、r2 改文件+属性、r3 切分支、r4 分支提交、r5 打标签、r6 主干收尾。
        fn new(tag: &str) -> Option<Self> {
            for program in ["svnadmin", "svn", "git"] {
                if Command::new(program).arg("--version").output().is_err() {
                    eprintln!("Skipping real migration test: {program} not available");
                    return None;
                }
            }
            let root = std::env::temp_dir().join(format!(
                "gpuisvn-migrate-{tag}-{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&root).unwrap();
            let created = Command::new("svnadmin")
                .args(["create", "repo"])
                .current_dir(&root)
                .output()
                .unwrap();
            assert!(
                created.status.success(),
                "svnadmin: {}",
                String::from_utf8_lossy(&created.stderr)
            );
            let url = url::Url::from_directory_path(root.join("repo"))
                .unwrap()
                .to_string()
                .trim_end_matches('/')
                .to_string();

            let fixture = Self { root, url };
            let svn = |args: &[&str], cwd: &Path| {
                svn_run(cwd, args);
            };
            svn(&["checkout", &fixture.url, "wc"], &fixture.root);
            let wc = fixture.root.join("wc");
            std::fs::create_dir_all(wc.join("trunk/src")).unwrap();
            std::fs::create_dir_all(wc.join("branches")).unwrap();
            std::fs::create_dir_all(wc.join("tags")).unwrap();
            std::fs::write(wc.join("trunk/README.md"), "one\n").unwrap();
            std::fs::write(wc.join("trunk/src/lib.rs"), "base\n").unwrap();
            svn(&["add", "trunk", "branches", "tags"], &wc);
            svn(&["commit", "-m", "layout", "--username", "alice"], &wc);
            std::fs::write(wc.join("trunk/README.md"), "one\ntwo\n").unwrap();
            // Windows 的 svn 会在 CRT 层展开裸 `*`，值会变成路径列表；与 set_property 一样走 --file。
            let executable_value = fixture.root.join("svn-executable-value");
            std::fs::write(&executable_value, "*").unwrap();
            let executable_value = executable_value.to_string_lossy().into_owned();
            svn(
                &[
                    "propset",
                    "--file",
                    &executable_value,
                    "--",
                    "svn:executable",
                    "trunk/src/lib.rs",
                ],
                &wc,
            );
            svn(&["propset", "svn:ignore", "target", "trunk/src"], &wc);
            svn(&["commit", "-m", "tweak", "--username", "alice"], &wc);
            svn(
                &[
                    "copy",
                    &format!("{}/trunk", fixture.url),
                    &format!("{}/branches/feature", fixture.url),
                    "-m",
                    "branch: feature",
                    "--username",
                    "bob",
                ],
                &fixture.root,
            );
            svn(
                &[
                    "checkout",
                    &format!("{}/branches/feature", fixture.url),
                    "feat",
                ],
                &fixture.root,
            );
            std::fs::write(fixture.root.join("feat/src/lib.rs"), "base\nfeature\n").unwrap();
            svn(
                &["commit", "-m", "feature work", "--username", "bob"],
                &fixture.root.join("feat"),
            );
            svn(
                &[
                    "copy",
                    &format!("{}/trunk", fixture.url),
                    &format!("{}/tags/v1", fixture.url),
                    "-m",
                    "tag v1",
                    "--username",
                    "alice",
                ],
                &fixture.root,
            );
            std::fs::write(wc.join("trunk/README.md"), "one\ntwo\nthree\n").unwrap();
            svn(&["commit", "-m", "final trunk", "--username", "alice"], &wc);
            Some(fixture)
        }

        fn request(&self, target: &Path, granularity: HistoryGranularity) -> MigrationRequest {
            let mut request = MigrationRequest::new(self.url.clone(), target.to_path_buf());
            request.granularity = granularity;
            request
                .authors
                .insert("alice", "Alice", "alice@example.com");
            request.authors.insert("bob", "Bob", "bob@example.com");
            request
        }
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(future)
    }

    #[test]
    fn migrate_full_history_roundtrip() {
        let Some(fixture) = Fixture::new("full") else {
            return;
        };
        let target = fixture.root.join("git-full");
        let request = fixture.request(&target, HistoryGranularity::Full);
        let outcome = block_on(async { migrate(&request).await }).unwrap();

        // r1/r2/r6 落在主干，r3 建分支根，r4 分支增量，r5 只打标签。
        assert_eq!(outcome.report.commits, 5, "{:?}", outcome.report.warnings);
        assert_eq!(outcome.report.branches, 1);
        assert_eq!(outcome.report.tags, 1);
        assert_eq!(outcome.progress.percent(), 100);

        let refs = git_run(&target, &["show-ref", "--hash", "--", "refs/heads/main"]);
        assert!(!refs.is_empty());
        git_run(&target, &["rev-parse", "--verify", "refs/heads/feature"]);
        git_run(&target, &["rev-parse", "--verify", "refs/tags/v1"]);
        assert_eq!(
            git_run(&target, &["symbolic-ref", "HEAD"]),
            "refs/heads/main"
        );

        assert_eq!(
            git_run(&target, &["show", "refs/heads/main:README.md"]),
            "one\ntwo\nthree"
        );
        assert_eq!(
            git_run(&target, &["show", "refs/heads/main:src/.gitignore"]),
            "target"
        );
        assert!(
            git_run(&target, &["ls-tree", "refs/heads/main", "src/lib.rs"]).starts_with("100755")
        );
        assert_eq!(
            git_run(&target, &["show", "refs/heads/feature:src/lib.rs"]),
            "base\nfeature"
        );
        // 标签指向切出时的主干内容，而不是分支顶端。
        assert_eq!(
            git_run(&target, &["show", "refs/tags/v1:README.md"]),
            "one\ntwo"
        );
        assert_eq!(
            git_run(&target, &["log", "-1", "--format=%B", "refs/heads/main"]),
            "final trunk\n\nSVN-Revision: 6"
        );
        assert_eq!(
            git_run(&target, &["rev-list", "--count", "refs/heads/main"]),
            "3"
        );
        assert_eq!(
            git_run(
                &target,
                &["log", "-1", "--format=%an <%ae>", "refs/heads/feature"]
            ),
            "Bob <bob@example.com>"
        );
    }

    #[test]
    fn migrate_from_revision_start() {
        let Some(fixture) = Fixture::new("from") else {
            return;
        };
        let target = fixture.root.join("git-from");
        let request = fixture.request(&target, HistoryGranularity::From(4));
        let outcome = block_on(async { migrate(&request).await }).unwrap();

        // 窗口外的切出/标签定位不了：按孤儿根重建并记说明，内容仍取窗口内修订的正确快照。
        assert_eq!(outcome.report.commits, 2, "{:?}", outcome.report.warnings);
        assert_eq!(outcome.report.tags, 0);
        assert!(
            outcome
                .report
                .warnings
                .iter()
                .any(|note| note.contains("root reconstructed")),
            "{:?}",
            outcome.report.warnings
        );
        assert_eq!(
            git_run(&target, &["show", "refs/heads/main:README.md"]),
            "one\ntwo\nthree"
        );
        assert_eq!(
            git_run(&target, &["rev-list", "--count", "refs/heads/main"]),
            "1"
        );
        assert_eq!(
            git_run(&target, &["show", "refs/heads/feature:src/lib.rs"]),
            "base\nfeature"
        );
    }

    #[test]
    fn migrate_snapshot_only() {
        let Some(fixture) = Fixture::new("snapshot") else {
            return;
        };
        let target = fixture.root.join("git-snapshot");
        let request = fixture.request(&target, HistoryGranularity::Snapshot);
        let outcome = block_on(async { migrate(&request).await }).unwrap();

        assert_eq!(outcome.report.commits, 1);
        assert_eq!(outcome.progress.total_revisions, 1);
        assert_eq!(
            git_run(&target, &["rev-list", "--count", "refs/heads/main"]),
            "1"
        );
        assert_eq!(
            git_run(&target, &["show", "refs/heads/main:README.md"]),
            "one\ntwo\nthree"
        );
        assert_eq!(
            git_run(&target, &["ls-tree", "refs/heads/main", "src/lib.rs"])
                .split_whitespace()
                .next(),
            Some("100755")
        );
        // 快照模式只给主干，不带分支与标签。
        assert!(git_run(&target, &["show-ref"]).contains("refs/heads/main"));
        assert!(!git_run(&target, &["show-ref"]).contains("refs/heads/feature"));
    }

    #[test]
    fn migrate_resume_after_abort() {
        let Some(fixture) = Fixture::new("resume") else {
            return;
        };
        let target = fixture.root.join("git-resume");
        let request = fixture.request(&target, HistoryGranularity::Full);

        // 手工跑前两个修订并落进度，模拟「refs 已写、进度停在 r2」的中断态。
        let (src, planned) = block_on(async {
            let src = source::probe(&request.source).await.unwrap();
            let entries = source::revisions(&src, 1, src.head_revision).await.unwrap();
            let planned = plan_with_roots(&entries, &request.layout, None);
            (src, planned)
        });
        let head = src.head_revision;
        let mut authors = request.authors.clone();
        let mut tips = RefTips::default();
        let mut partial = MigrationReport::default();
        let stopped = planned.revisions[1].revision;
        block_on(async {
            git::init_repository(&target).await.unwrap();
            run_batch(
                &request,
                &src,
                &target,
                &planned.ref_roots,
                &planned.revisions[..2],
                &mut tips,
                &mut partial,
                &mut authors,
            )
            .await
            .unwrap();
        });
        assert_eq!(partial.commits, 2, "{:?}", partial.warnings);

        let mut done = progress::MigrationProgress::new(
            &src.root_url,
            &src.repository_uuid,
            &target,
            request.granularity,
            &request.layout,
            head,
            &progress::author_map_digest(&authors.sorted_entries()),
            "",
        );
        done.total_revisions = planned.revisions.len() as u64;
        done.record_batch(stopped, partial.commits, 0);
        done.write_atomic(&progress::progress_path_for(&target))
            .unwrap();
        assert_eq!(
            git_run(&target, &["rev-list", "--count", "refs/heads/main"]),
            "2"
        );

        // 不带 resume 时拒绝在已有仓库上重写。
        let refused = block_on(async { migrate(&request).await });
        assert!(matches!(refused, Err(SvnError::InvalidArguments(_))));

        let mut resumed = request.clone();
        resumed.resume = true;
        let outcome = block_on(async { migrate(&resumed).await }).unwrap();
        assert_eq!(outcome.progress.last_completed_revision, head);
        assert!(outcome
            .report
            .warnings
            .iter()
            .any(|note| note.starts_with("resume after r")));

        // 续跑与一次跑完等价：主干 3 个提交、分支 2 个、内容取窗口末态。
        assert_eq!(
            git_run(&target, &["rev-list", "--count", "refs/heads/main"]),
            "3"
        );
        assert_eq!(
            git_run(
                &target,
                &[
                    "rev-list",
                    "--count",
                    "refs/heads/feature",
                    "^refs/heads/main"
                ]
            ),
            "2"
        );
        assert_eq!(
            git_run(&target, &["show", "refs/heads/main:README.md"]),
            "one\ntwo\nthree"
        );
        assert_eq!(
            git_run(&target, &["log", "-1", "--format=%B", "refs/heads/main"]),
            "final trunk\n\nSVN-Revision: 6"
        );
        assert_eq!(
            git_run(&target, &["show", "refs/heads/feature:src/lib.rs"]),
            "base\nfeature"
        );
    }
}
