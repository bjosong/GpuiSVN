//! 分支/标签创建、切换与合并的 svn CLI 封装（对应 IDEA 的 Branches、Update
//! to Branch 与 Merge 对话框）。切换后的文件列表复用 update 的快照对比。

use serde::Serialize;
use std::collections::BTreeSet;

use super::executor::{execute_svn, execute_svn_long, SvnError};
use super::operations::normalize_svn_target;
use super::update_result::{notifications, snapshot, snapshot_changed, updated_files, UpdatedFile};

/// `svn copy URL@rev URL -m`：远端到远端拷贝，直接在仓库里创建分支或标签，
/// 不改动本地工作副本；是否切换由调用方另行执行 switch。
pub async fn create_branch(
    from_url: &str,
    to_url: &str,
    revision: Option<u64>,
    message: &str,
) -> Result<String, SvnError> {
    let from = from_url.trim();
    let to = to_url.trim();
    let message = message.trim();
    if from.is_empty() || to.is_empty() {
        return Err(SvnError::InvalidArguments(
            "源地址和目标地址均不能为空".to_string(),
        ));
    }
    if message.is_empty() {
        return Err(SvnError::InvalidArguments(
            "创建分支/标签需要提交说明".to_string(),
        ));
    }
    let source = match revision {
        Some(rev) if rev > 0 => format!("{from}@{rev}"),
        _ => normalize_svn_target(from),
    };
    let target = normalize_svn_target(to);
    if source == target {
        return Err(SvnError::InvalidArguments(
            "源地址和目标地址不能相同".to_string(),
        ));
    }
    // --parents：仓库里可能还没有 /branches 或 /tags 目录，与 IDEA 行为一致自动补建。
    let args: Vec<&str> = vec!["copy", "--parents", "-m", message, "--", &source, &target];
    execute_svn_long(&args, None).await
}

/// 标准布局（trunk、branches/*、tags/*）中的一个可选分支/标签。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchEntry {
    /// 展示名，例如 `trunk`、`branches/feature`。
    pub label: String,
    /// 完整 URL，可直接用于 switch/merge。
    pub url: String,
}

/// 枚举仓库标准布局，供 UI 点选分支而不必手填 URL；
/// trunk/branches/tags 缺失时忽略，三者都不存在则报错。
pub async fn list_branch_layout(repo_root: &str) -> Result<Vec<BranchEntry>, SvnError> {
    let root = repo_root.trim().trim_end_matches('/');
    if root.is_empty() || !root.contains("://") {
        return Err(SvnError::InvalidArguments(
            "需要仓库根 URL（含协议头）".to_string(),
        ));
    }
    let mut entries = Vec::new();
    if super::operations::remote_list(&format!("{root}/trunk"), None)
        .await
        .is_ok()
    {
        entries.push(BranchEntry {
            label: "trunk".to_string(),
            url: format!("{root}/trunk"),
        });
    }
    for group in ["branches", "tags"] {
        let Ok(list) = super::operations::remote_list(&format!("{root}/{group}"), None).await
        else {
            continue;
        };
        for item in list {
            if !item.directory {
                continue;
            }
            let name = item.name.trim_end_matches('/');
            if name.is_empty() {
                continue;
            }
            entries.push(BranchEntry {
                label: format!("{group}/{name}"),
                url: format!("{root}/{group}/{name}"),
            });
        }
    }
    if entries.is_empty() {
        return Err(SvnError::CommandFailed(
            "仓库中未找到 trunk/branches/tags 标准布局，请手动填写 URL".to_string(),
        ));
    }
    Ok(entries)
}

/// mergeinfo 的一个版本区间；`partial` 对应 SVN 标记的部分合并（`10-12*`）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RevisionRange {
    pub start: u64,
    pub end: u64,
    pub partial: bool,
}

impl RevisionRange {
    pub fn single(revision: u64) -> Self {
        Self {
            start: revision,
            end: revision,
            partial: false,
        }
    }

    pub fn revisions(&self) -> Vec<u64> {
        (self.start..=self.end).collect()
    }

    /// 供 `svn merge -r` 使用的参数字符串。
    pub fn as_merge_arg(&self) -> String {
        if self.start == self.end {
            self.start.to_string()
        } else {
            format!("{}:{}", self.start, self.end)
        }
    }
}

#[derive(Debug, Default, Serialize)]
pub struct MergeInfo {
    /// 源分支上尚未合并到目标的版本区间。
    pub eligible: Vec<RevisionRange>,
    /// 已合并（含部分合并）的版本区间。
    pub merged: Vec<RevisionRange>,
}

impl MergeInfo {
    pub fn eligible_revisions(&self) -> Vec<u64> {
        let mut set = BTreeSet::new();
        for range in &self.eligible {
            set.extend(range.revisions());
        }
        set.into_iter().collect()
    }
}

fn parse_rev_range(value: &str) -> Option<RevisionRange> {
    let (value, partial) = match value.strip_suffix('*') {
        Some(rest) => (rest, true),
        None => (value, false),
    };
    let (start, end) = match value.split_once('-') {
        Some((start, end)) => (start.parse::<u64>().ok()?, end.parse::<u64>().ok()?),
        None => {
            let single = value.parse::<u64>().ok()?;
            (single, single)
        }
    };
    if start == 0 || end < start {
        return None;
    }
    Some(RevisionRange {
        start,
        end,
        partial,
    })
}

/// 解析 `svn:mergeinfo` 属性值，取指定源的已合并区间。
/// 行格式：`/branches/f:3-4,7` 或带子路径 `/branches/f:/trunk/src:1-2*`。
pub(super) fn parse_mergeinfo_value(value: &str, source_path: &str) -> Vec<RevisionRange> {
    let mut ranges = Vec::new();
    for line in value.lines() {
        let line = line.trim();
        let Some((path_part, ranges_part)) = line.rsplit_once(':') else {
            continue;
        };
        // 带子路径的记录形如 `/branches/f:/trunk/src`，合并源取第一段。
        let source = path_part.split(':').next().unwrap_or("").trim();
        if source.is_empty() {
            continue;
        }
        let same_source = source == source_path
            || source_path
                .strip_prefix(source)
                .is_some_and(|rest| rest.starts_with('/'));
        if !same_source {
            continue;
        }
        for token in ranges_part.split(',') {
            let token = token.trim().trim_start_matches('r');
            if let Some(range) = parse_rev_range(token) {
                if !ranges.contains(&range) {
                    ranges.push(range);
                }
            }
        }
    }
    ranges.sort_by_key(|range| (range.start, range.end));
    ranges
}

/// 把离散修订号聚合成连续区间。
fn group_ranges(revisions: &[u64]) -> Vec<RevisionRange> {
    let mut ranges: Vec<RevisionRange> = Vec::new();
    for revision in revisions {
        match ranges.last_mut() {
            Some(last) if last.end + 1 == *revision => last.end = *revision,
            _ => ranges.push(RevisionRange::single(*revision)),
        }
    }
    ranges
}

/// 查询源到目标的合并跟踪信息。target 可为仓库 URL 或工作副本绝对路径。
/// merged 取目标 `svn:mergeinfo`（含继承）中该源的区间；eligible 用源的分支
/// 历史（`--stop-on-copy`）减去已合并修订推算，部分合并按已合并处理。
pub async fn merge_info(source: &str, target: &str) -> Result<MergeInfo, SvnError> {
    let source = source.trim();
    let target = target.trim();
    if source.is_empty() || target.is_empty() {
        return Err(SvnError::InvalidArguments(
            "合并源和目标地址均不能为空".to_string(),
        ));
    }
    let info = super::operations::connection_info(source).await?;
    let source_path = info
        .url
        .strip_prefix(info.repository_root.as_str())
        .unwrap_or(info.url.as_str())
        .to_string();
    let target_arg = normalize_svn_target(target);
    // 目标从未记录合并历史时 propget 会报 W200017，视为空。
    let merged = match execute_svn(&["propget", "svn:mergeinfo", "--", &target_arg], None).await {
        Ok(value) => parse_mergeinfo_value(&value, &source_path),
        Err(SvnError::CommandFailed(ref message)) if message.contains("W200017") => Vec::new(),
        Err(error) => return Err(error),
    };
    let source_arg = normalize_svn_target(source);
    let xml = execute_svn_long(
        &[
            "log",
            "--xml",
            "--stop-on-copy",
            "-r",
            "1:HEAD",
            "--",
            &source_arg,
        ],
        None,
    )
    .await?;
    let entries = super::parser::parse_log_xml(&xml)?;
    let merged_set: BTreeSet<u64> = merged.iter().flat_map(|range| range.revisions()).collect();
    // 首个条目是分支拉出（copy）修订，本身没有可合并内容。
    let eligible: Vec<u64> = entries
        .iter()
        .skip(1)
        .map(|entry| entry.revision)
        .filter(|revision| !merged_set.contains(revision))
        .collect();
    Ok(MergeInfo {
        eligible: group_ranges(&eligible),
        merged,
    })
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct MergedFile {
    pub path: String,
    /// 单字符动作：A/D/U/G/C/E，与 svn 合并输出一致。
    pub action: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MergeResult {
    pub output: String,
    pub dry_run: bool,
    pub changes: Vec<MergedFile>,
    pub has_conflicts: bool,
}

/// 从合并输出提取受影响文件；合并每行只有一列动作字符。
pub(super) fn merge_changes(output: &str) -> (Vec<MergedFile>, bool) {
    let mut changes = Vec::new();
    let mut has_conflicts = false;
    for (path, status) in notifications(output) {
        let letter = status
            .iter()
            .find(|byte| **byte != b' ')
            .copied()
            .unwrap_or(b' ');
        if letter == b'C' {
            has_conflicts = true;
        }
        changes.push(MergedFile {
            path,
            action: (letter as char).to_string(),
        });
    }
    (changes, has_conflicts)
}

/// 纯参数构造，供单测覆盖：`svn merge [-r a:b] [--dry-run] -- SOURCE TARGET`。
/// `range` 为 None 时不传 `-r`，即合并全部可合并版本（IDEA 的分支合并模式）。
pub(super) fn build_merge_args(
    source: &str,
    range: Option<(u64, u64)>,
    dry_run: bool,
    target: &str,
) -> Vec<String> {
    let mut args: Vec<String> = vec!["merge".to_string()];
    if let Some((start, end)) = range {
        args.push("-r".to_string());
        args.push(format!("{start}:{end}"));
    }
    if dry_run {
        args.push("--dry-run".to_string());
    }
    args.push("--".to_string());
    args.push(normalize_svn_target(source));
    args.push(normalize_svn_target(target));
    args
}

async fn run_merge(
    workspace: &str,
    source: &str,
    range: Option<(u64, u64)>,
    dry_run: bool,
    target: Option<&str>,
) -> Result<MergeResult, SvnError> {
    if source.trim().is_empty() {
        return Err(SvnError::InvalidArguments("合并源地址不能为空".to_string()));
    }
    if let Some((start, end)) = range {
        if start == 0 || end == 0 || start == end {
            return Err(SvnError::InvalidArguments(
                "合并版本区间不能为空区间，且修订号需大于 0".to_string(),
            ));
        }
    }
    let args = build_merge_args(source.trim(), range, dry_run, target.unwrap_or("."));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = execute_svn_long(&args, Some(workspace)).await?;
    let (changes, has_conflicts) = merge_changes(&output);
    Ok(MergeResult {
        output,
        dry_run,
        changes,
        has_conflicts,
    })
}

/// 合并预演（`--dry-run`），不落盘任何修改。
pub async fn merge_preview(
    workspace: &str,
    source: &str,
    range: Option<(u64, u64)>,
    target: Option<&str>,
) -> Result<MergeResult, SvnError> {
    run_merge(workspace, source, range, true, target).await
}

/// 真正执行合并，修改落在工作副本（未提交）。冲突以 `C` 标记返回。
pub async fn merge_apply(
    workspace: &str,
    source: &str,
    range: Option<(u64, u64)>,
    target: Option<&str>,
) -> Result<MergeResult, SvnError> {
    run_merge(workspace, source, range, false, target).await
}

#[derive(Debug, Serialize)]
pub struct SwitchResult {
    pub output: String,
    pub files: Vec<UpdatedFile>,
    pub has_conflicts: bool,
    pub warning: Option<String>,
}

/// `svn switch URL`，并像 update 一样用前后快照给出变更文件列表。
pub async fn switch_with_result(path: &str, url: &str) -> Result<SwitchResult, SvnError> {
    let url = url.trim();
    if url.is_empty() {
        return Err(SvnError::InvalidArguments(
            "切换目标地址不能为空".to_string(),
        ));
    }
    let before = snapshot(path).await?;
    let output = super::operations::switch_cmd(path, url).await?;
    // 切换已成功时，元数据读取失败降级为 warning 而不是报错。
    let (files, warning) = match snapshot_changed(path, &output).await {
        Ok(after) => (updated_files(&output, &before, &after), None),
        Err(error) => (Vec::new(), Some(error.to_string())),
    };
    let has_conflicts = files.iter().any(|file| file.action == "C");
    Ok(SwitchResult {
        output,
        files,
        has_conflicts,
        warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::svn::operations;

    #[test]
    fn mergeinfo_value_parses_plain_and_subtree_records() {
        // 子路径记录（`/branches/f:/trunk/src:9`）的区间也归属父源。
        let value =
            "/branches/f:3-4,7\n/branches/g:1-2\n/branches/f:/trunk/src:9\n/branches/fx:5\n";
        let expected = vec![
            RevisionRange {
                start: 3,
                end: 4,
                partial: false,
            },
            RevisionRange::single(7),
            RevisionRange::single(9),
        ];
        assert_eq!(parse_mergeinfo_value(value, "/branches/f"), expected);
        assert_eq!(parse_mergeinfo_value(value, "/branches/f/sub"), expected);
        assert!(parse_mergeinfo_value("", "/branches/f").is_empty());
        assert!(parse_mergeinfo_value("r1-2", "/branches/f").is_empty());
    }

    #[test]
    fn partial_merge_marker_and_r_prefix_are_accepted() {
        assert_eq!(
            parse_mergeinfo_value("/branches/f:r10-12*,14", "/branches/f"),
            vec![
                RevisionRange {
                    start: 10,
                    end: 12,
                    partial: true
                },
                RevisionRange::single(14),
            ]
        );
    }

    #[test]
    fn eligible_revisions_group_into_ranges() {
        assert_eq!(
            group_ranges(&[3, 4, 5, 7, 10, 12]),
            vec![
                RevisionRange {
                    start: 3,
                    end: 5,
                    partial: false
                },
                RevisionRange::single(7),
                RevisionRange::single(10),
                RevisionRange::single(12),
            ]
        );
        assert!(group_ranges(&[]).is_empty());
    }

    #[test]
    fn rev_range_parses_single_range_and_partial() {
        assert_eq!(parse_rev_range("6"), Some(RevisionRange::single(6)));
        assert_eq!(
            parse_rev_range("4-9"),
            Some(RevisionRange {
                start: 4,
                end: 9,
                partial: false
            })
        );
        assert_eq!(
            parse_rev_range("4-9*"),
            Some(RevisionRange {
                start: 4,
                end: 9,
                partial: true
            })
        );
        assert_eq!(parse_rev_range("0"), None);
        assert_eq!(parse_rev_range("9-4"), None);
        assert_eq!(parse_rev_range("abc"), None);
    }

    #[test]
    fn merge_output_extracts_actions_and_conflicts() {
        let output =
            "Updating '.':\nU    src/main.rs\nG    docs/a.md\nA    src/util.rs\nC    docs/b.md\n";
        let (changes, conflicts) = merge_changes(output);
        assert_eq!(
            changes,
            vec![
                MergedFile {
                    path: "docs/a.md".into(),
                    action: "G".into()
                },
                MergedFile {
                    path: "docs/b.md".into(),
                    action: "C".into()
                },
                MergedFile {
                    path: "src/main.rs".into(),
                    action: "U".into()
                },
                MergedFile {
                    path: "src/util.rs".into(),
                    action: "A".into()
                },
            ]
        );
        assert!(conflicts);
        assert!(
            merge_changes("Skipped missing target ...\nReintegrate not supported\n")
                .0
                .is_empty()
        );
    }

    #[test]
    fn merge_args_cover_range_dry_run_and_peg_escape() {
        let args = build_merge_args(
            "https://svn.example.com/repo/branches/f",
            Some((4, 9)),
            true,
            ".",
        );
        assert_eq!(
            args,
            vec![
                "merge",
                "-r",
                "4:9",
                "--dry-run",
                "--",
                "https://svn.example.com/repo/branches/f",
                "."
            ]
        );
        // 无区间 = 分支合并模式；带 peg 的 URL 不误转义。
        let args = build_merge_args("file:///repo/branches/f@7", None, false, "src");
        assert_eq!(
            args,
            vec!["merge", "--", "file:///repo/branches/f@7", "src"]
        );
        // 本地含 @ 的目标仍按既有规则追加 peg 转义。
        let args = build_merge_args("file:///repo/branches/f", Some((1, 2)), false, "a@b.txt");
        assert_eq!(
            args,
            vec![
                "merge",
                "-r",
                "1:2",
                "--",
                "file:///repo/branches/f",
                "a@b.txt@"
            ]
        );
    }

    #[test]
    fn merge_arg_shapes_are_valid() {
        assert_eq!(RevisionRange::single(7).as_merge_arg(), "7");
        assert_eq!(
            RevisionRange {
                start: 3,
                end: 5,
                partial: false
            }
            .as_merge_arg(),
            "3:5"
        );
        assert_eq!(RevisionRange::single(4).revisions(), vec![4]);
    }

    #[test]
    fn create_branch_validates_inputs() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            for (from, to, message) in [
                ("", "https://h/r/branches/b", "msg"),
                ("https://h/r/trunk", "", "msg"),
                ("https://h/r/trunk", "https://h/r/branches/b", "  "),
                ("https://h/r/trunk", "https://h/r/trunk", "msg"),
            ] {
                assert!(matches!(
                    create_branch(from, to, None, message).await,
                    Err(SvnError::InvalidArguments(_))
                ));
            }
        });
    }

    #[test]
    fn branch_layout_requires_a_repository_url() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            for root in ["", "  ", "/srv/repo", "svn.example.com/repo"] {
                assert!(matches!(
                    list_branch_layout(root).await,
                    Err(SvnError::InvalidArguments(_))
                ));
            }
        });
    }

    #[test]
    fn real_branch_merge_switch_flow() {
        use std::{fs, process::Command};
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-branch-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let run_capture = |args: &[&str], cwd: &std::path::Path| -> String {
            let output = Command::new("svn")
                .args(args)
                .current_dir(cwd)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "svn {args:?}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        let run = |args: &[&str], cwd: &std::path::Path| {
            run_capture(args, cwd);
        };
        run_capture(&["--version"], &root);
        let _ = Command::new("svnadmin")
            .args(["create", "repo"])
            .current_dir(&root)
            .output()
            .unwrap();
        let url = url::Url::from_directory_path(root.join("repo"))
            .unwrap()
            .to_string()
            .trim_end_matches('/')
            .to_string();
        let trunk_url = format!("{url}/trunk");
        let branch_url = format!("{url}/branches/feature");
        run(&["checkout", &url, "author"], &root);
        let author = root.join("author");
        fs::create_dir_all(author.join("trunk/src")).unwrap();
        fs::write(author.join("trunk/src/main.rs"), "base\n").unwrap();
        run(&["add", "trunk"], &author);
        run(&["commit", "-m", "layout"], &author);
        // 作者侧改用 trunk 独立检出，切换分支才有共同祖先。
        run(&["checkout", &trunk_url, "author2"], &root);
        let author = root.join("author2");
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // 建分支（远端 copy，固定在 trunk 当前版本）。
        runtime.block_on(async {
            let out = create_branch(&trunk_url, &branch_url, None, "branch: feature")
                .await
                .unwrap();
            assert!(out.contains("Committed revision"), "{out}");
        });
        // 标准布局枚举应能列出 trunk 与新建分支，供 UI 点选。
        runtime.block_on(async {
            let layout = list_branch_layout(&url).await.unwrap();
            assert!(
                layout
                    .iter()
                    .any(|e| e.label == "trunk" && e.url == trunk_url),
                "{layout:?}"
            );
            assert!(
                layout
                    .iter()
                    .any(|e| e.label == "branches/feature" && e.url == branch_url),
                "{layout:?}"
            );
        });
        // 作者在分支上提交两处改动。
        run(&["switch", &branch_url], &author);
        fs::write(author.join("src/main.rs"), "base\nfeature change\n").unwrap();
        run(&["commit", "-m", "feature 1"], &author);
        fs::write(author.join("src/util.rs"), "util\n").unwrap();
        run(&["add", "src/util.rs"], &author);
        run(&["commit", "-m", "feature 2"], &author);
        run(&["checkout", &trunk_url, "wc"], &root);
        let wc = root.join("wc");
        runtime.block_on(async {
            let workspace = wc.to_str().unwrap();
            // switch：切到分支再切回主干，变更列表来自快照对比。
            let switched = switch_with_result(workspace, &branch_url).await.unwrap();
            assert!(switched.warning.is_none(), "{:?}", switched.warning);
            assert!(
                switched.files.iter().any(|f| f.path.ends_with("main.rs")),
                "{:?}",
                switched.files
            );
            let back = switch_with_result(workspace, &trunk_url).await.unwrap();
            assert!(!back.files.is_empty(), "{:?}", back.files);

            let info = merge_info(&branch_url, workspace).await.unwrap();
            let eligible = info.eligible_revisions();
            assert!(eligible.len() >= 2, "{info:?}");

            // 全部分支版本合并模式（无 -r）：预演 + 应用。
            let preview = merge_preview(workspace, &branch_url, None, None)
                .await
                .unwrap();
            assert!(preview.dry_run);
            assert!(preview.changes.len() >= 2, "{}", preview.output);
            assert!(!preview.has_conflicts);
            assert!(operations::status(workspace).await.unwrap().is_empty());

            let applied = merge_apply(workspace, &branch_url, None, None)
                .await
                .unwrap();
            assert!(!applied.dry_run);
            assert!(!applied.has_conflicts);
            // 区间重复合并应报“已合并”之外的空 diff 或直接成功；这里只验证主干提交路径。
            operations::commit(workspace, "merge feature", None)
                .await
                .unwrap();
            let info = merge_info(&branch_url, workspace).await.unwrap();
            assert!(info.eligible.is_empty(), "{info:?}");
        });
        fs::remove_dir_all(root).unwrap();
    }
}
