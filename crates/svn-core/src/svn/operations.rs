use crate::{DiffResult, SvnAuthUser, SvnInfo, SvnLogEntry, SvnStatus};
use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use super::executor::{execute_svn, execute_svn_long, execute_svn_stream, StreamPolicy, SvnError};
use super::parser::{
    parse_blame_text, parse_info_xml, parse_list_xml, parse_log_xml, parse_status_xml,
};

fn append_targets(args: &mut Vec<String>, targets: &[String]) {
    if targets.is_empty() {
        return;
    }
    args.push("--".to_string());
    args.extend(targets.iter().map(|target| normalize_svn_target(target)));
}

pub(super) fn normalize_svn_target(file: &str) -> String {
    let file = normalize_svn_path(file);
    if file.contains("://") || !file.contains('@') || has_peg_revision(&file) {
        file
    } else {
        format!("{}@", file)
    }
}

/// SVN 将 `path@rev` 末尾的 `@rev` 当作 peg revision。只有末尾不是合法 peg
/// （典型的本地文件名 `a@b.txt`）时才需要追加 `@` 转义，否则会把 peg 当成
/// 路径的一部分，导致 `W160013 path not found`。
fn has_peg_revision(file: &str) -> bool {
    let Some((_, suffix)) = file.rsplit_once('@') else {
        return false;
    };
    if suffix.is_empty() {
        return false;
    }
    if suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return true;
    }
    let upper = suffix.to_ascii_uppercase();
    if matches!(
        upper.as_str(),
        "HEAD" | "BASE" | "WORKING" | "COMMITTED" | "PREV"
    ) {
        return true;
    }
    suffix.starts_with('{') && suffix.ends_with('}')
}

pub(super) fn normalize_svn_path(path: &str) -> String {
    // canonicalize() returns Windows verbatim paths, which SVN does not accept.
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!("//{}", unc.replace('\\', "/"))
    } else {
        path.strip_prefix(r"\\?\")
            .unwrap_or(path)
            .replace('\\', "/")
    }
}

pub(super) fn normalize_workspace_diff_file(
    workspace: &str,
    file: &str,
) -> Result<String, SvnError> {
    if file.contains("://") {
        return Ok(file.to_string());
    }

    let file_path = Path::new(file);
    if !file_path.is_absolute() {
        return Ok(normalize_svn_path(file));
    }

    let workspace_path = Path::new(workspace)
        .canonicalize()
        .map_err(|e| SvnError::CommandFailed(format!("无法访问工作副本目录：{}", e)))?;
    let canonical_file = file_path
        .canonicalize()
        .map_err(|e| SvnError::CommandFailed(format!("无法访问文件：{}", e)))?;

    if !canonical_file.starts_with(&workspace_path) {
        return Err(SvnError::InvalidArguments(
            "文件必须位于当前工作副本内".to_string(),
        ));
    }

    let relative = canonical_file
        .strip_prefix(&workspace_path)
        .map_err(|e| SvnError::CommandFailed(format!("无法解析工作副本相对路径：{}", e)))?;

    Ok(normalize_svn_path(&relative.to_string_lossy()))
}

fn build_diff_args(
    file: &str,
    old_rev: Option<u64>,
    new_rev: Option<u64>,
) -> Result<Vec<String>, SvnError> {
    let mut args = vec!["diff".to_string()];

    match (old_rev, new_rev) {
        (Some(old), Some(new)) => {
            args.push("-r".to_string());
            args.push(format!("{}:{}", old, new));
        }
        (Some(change), None) => {
            args.push("-c".to_string());
            args.push(change.to_string());
        }
        (None, Some(_)) => {
            return Err(SvnError::InvalidArguments(
                "新版本不能在没有旧版本的情况下单独指定".to_string(),
            ));
        }
        (None, None) => {}
    }

    if old_rev.is_none() && new_rev.is_none() {
        // Working-copy diff treats @ literally, unlike revision-based diff
        // and the other target-taking SVN commands.
        args.extend(["--".to_string(), file.to_string()]);
    } else {
        append_targets(&mut args, &[file.to_string()]);
    }
    Ok(args)
}

pub async fn checkout(url: &str, path: &str, revision: Option<u64>) -> Result<String, SvnError> {
    let mut args: Vec<String> = vec!["checkout".to_string(), url.to_string(), path.to_string()];

    if let Some(rev) = revision {
        args.insert(1, "-r".to_string());
        args.insert(2, rev.to_string());
    }

    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    execute_svn(&args_refs, None).await
}

pub async fn update(path: &str, revision: Option<u64>) -> Result<String, SvnError> {
    let mut args: Vec<String> = vec!["update".to_string()];

    if let Some(rev) = revision {
        args.push("-r".to_string());
        args.push(rev.to_string());
    }

    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    execute_svn(&args_refs, Some(path)).await
}

pub(super) fn resolve_workspace_file_path(
    workspace: &str,
    file: &str,
) -> Result<PathBuf, SvnError> {
    let workspace_path = Path::new(workspace)
        .canonicalize()
        .map_err(|e| SvnError::CommandFailed(format!("无法访问工作副本目录：{}", e)))?;
    let file_path = workspace_path.join(file);
    let canonical_file = file_path
        .canonicalize()
        .map_err(|e| SvnError::CommandFailed(format!("无法访问文件：{}", e)))?;

    if !canonical_file.starts_with(&workspace_path) {
        return Err(SvnError::InvalidArguments(
            "文件必须位于当前工作副本内".to_string(),
        ));
    }

    Ok(canonical_file)
}

pub async fn export(workspace: &str, file: &str, destination: &str) -> Result<String, SvnError> {
    let source = resolve_workspace_file_path(workspace, file)?;
    if source.components().any(|part| part.as_os_str() == ".svn") {
        return Err(SvnError::InvalidArguments(
            "不能导出 SVN 元数据".to_string(),
        ));
    }
    let requested = Path::new(destination);
    if !requested.is_absolute() || requested.file_name().is_none() {
        return Err(SvnError::InvalidArguments(
            "请选择新目录的完整路径".to_string(),
        ));
    }
    let parent = requested
        .parent()
        .unwrap()
        .canonicalize()
        .map_err(|e| SvnError::CommandFailed(format!("无法访问导出目录的上级目录：{}", e)))?;
    let destination = parent.join(requested.file_name().unwrap());
    if destination.symlink_metadata().is_ok() {
        return Err(SvnError::InvalidArguments(
            "导出目录已存在，请选择新的目录".to_string(),
        ));
    }
    if source.is_dir() && parent.starts_with(&source) {
        return Err(SvnError::InvalidArguments(
            "导出目录不能位于源目录内".to_string(),
        ));
    }
    let directory = source.is_dir();
    let target = if directory {
        destination.clone()
    } else {
        fs::create_dir(&destination)
            .map_err(|e| SvnError::CommandFailed(format!("无法创建导出目录：{}", e)))?;
        destination.join(
            source
                .file_name()
                .ok_or_else(|| SvnError::InvalidArguments("文件名无效".to_string()))?,
        )
    };
    let source_arg = normalize_svn_target(&source.to_string_lossy());
    let target_arg = normalize_svn_target(&target.to_string_lossy());
    // A local working-copy export retains local edits and never copies .svn metadata.
    // Do not use --force: an existing destination must never be overwritten.
    let result = execute_svn(&["export", "--", &source_arg, &target_arg], Some(workspace)).await;
    if result.is_err() && !directory {
        // Remove only an empty directory created by this call; preserve partial output.
        let _ = fs::remove_dir(&destination);
    }
    result
}

/// 修订变更导出的结果摘要。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RevisionExportSummary {
    /// 实际落盘的目标目录（已规范化）。
    pub destination: String,
    /// 导出的文件数量，含随新增目录一起带出的文件。
    pub files: usize,
    /// 本次修订改动但不属于当前工作副本、因而未导出的仓库路径。
    pub skipped: Vec<String>,
}

/// 仓库路径相对工作副本根的本地相对路径；根外路径返回 `None`。
fn path_under_prefix(prefix: &str, repo_path: &str) -> Option<String> {
    let path = repo_path.trim_start_matches('/').trim_end_matches('/');
    if path.is_empty() {
        return None;
    }
    if prefix.is_empty() {
        return Some(path.to_string());
    }
    if path == prefix {
        return Some(String::new());
    }
    let rest = path.strip_prefix(prefix)?.strip_prefix('/')?;
    (!rest.is_empty()).then(|| rest.to_string())
}

/// 把仓库内的 POSIX 相对路径拼到本地目标目录下。
fn join_under(target: &Path, relative: &str) -> PathBuf {
    let mut path = target.to_path_buf();
    for part in relative.split('/').filter(|value| !value.is_empty()) {
        path.push(part);
    }
    path
}

/// 统计导出目录里的文件数，用于告知用户实际拿到了多少内容。
fn count_exported_files(dir: &Path) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    entries.flatten().fold(0usize, |count, entry| {
        let path = entry.path();
        if path.is_dir() {
            count + count_exported_files(&path)
        } else {
            count + 1
        }
    })
}

/// 只导出某个修订涉及的变更：新增与替换取完整内容，属性变更保留目录骨架，
/// 跳过删除路径、未变更的后代、外部引用与 `.svn` 元数据，且不触碰工作副本。
pub async fn export_revision_changes(
    workspace: &str,
    revision: u64,
    destination: &str,
) -> Result<RevisionExportSummary, SvnError> {
    let workspace_root = Path::new(workspace)
        .canonicalize()
        .map_err(|e| SvnError::CommandFailed(format!("无法访问工作副本：{}", e)))?;
    let requested = Path::new(destination);
    if !requested.is_absolute() || requested.file_name().is_none() {
        return Err(SvnError::InvalidArguments(
            "请选择新目录的完整路径".to_string(),
        ));
    }
    let parent = requested
        .parent()
        .unwrap()
        .canonicalize()
        .map_err(|e| SvnError::CommandFailed(format!("无法访问导出目录的上级目录：{}", e)))?;
    let target = parent.join(requested.file_name().unwrap());
    if target.symlink_metadata().is_ok() {
        return Err(SvnError::InvalidArguments(
            "导出目录已存在，请选择新的目录".to_string(),
        ));
    }
    if target.starts_with(&workspace_root) {
        return Err(SvnError::InvalidArguments(
            "导出目录不能位于当前工作副本内".to_string(),
        ));
    }

    let info = info(workspace).await?;
    let root = info.repository_root.trim_end_matches('/');
    let base = info.url.trim_end_matches('/');
    let prefix = base
        .strip_prefix(root)
        .unwrap_or("")
        .trim_matches('/')
        .to_string();
    let entries = log(
        workspace,
        None,
        Some(revision),
        Some(revision),
        None,
        None,
        None,
        None,
    )
    .await?;
    let Some(entry) = entries.iter().find(|entry| entry.revision == revision) else {
        return Err(SvnError::CommandFailed(format!(
            "修订 r{revision} 不在当前工作副本的历史里"
        )));
    };

    fs::create_dir(&target)
        .map_err(|e| SvnError::CommandFailed(format!("无法创建导出目录：{}", e)))?;
    let outcome =
        export_changed_paths(&target, root, revision, &prefix, &entry.changed_paths).await;
    let (skipped, exported_dirs) = match outcome {
        Ok(value) => value,
        Err(error) => {
            // 半途失败不留残骸：本次新建的目录整体删除，工作副本不受影响。
            let _ = fs::remove_dir_all(&target);
            return Err(error);
        }
    };
    let files = count_exported_files(&target);
    let _ = exported_dirs;
    Ok(RevisionExportSummary {
        destination: target.to_string_lossy().to_string(),
        files,
        skipped,
    })
}

/// 逐条落盘修订变更，返回被跳过的仓库路径与已导出的目录数。
async fn export_changed_paths(
    target: &Path,
    root: &str,
    revision: u64,
    prefix: &str,
    changed: &[crate::SvnLogPath],
) -> Result<(Vec<String>, usize), SvnError> {
    let mut skipped = Vec::new();
    let mut exported_dirs: Vec<String> = Vec::new();
    let mut directories = 0usize;
    for path in changed {
        let Some(relative) = path_under_prefix(prefix, &path.path) else {
            skipped.push(path.path.clone());
            continue;
        };
        // 根自身的属性变更没有内容可写；删除的路径本来就不该出现。
        if relative.is_empty() || path.action == "D" {
            continue;
        }
        if exported_dirs
            .iter()
            .any(|done| relative.starts_with(&format!("{done}/")))
        {
            continue;
        }
        let url = format!("{}/{}", root, path.path.trim_start_matches('/'));
        let dest = join_under(target, &relative);
        if path.directory && path.action == "A" {
            // 新增目录连同整棵子树一次导出，后续子项由 exported_dirs 兜住。
            export_revision_url(&url, revision, &dest).await?;
            exported_dirs.push(relative);
            directories += 1;
        } else if path.directory {
            fs::create_dir_all(&dest).map_err(|e| {
                SvnError::CommandFailed(format!("无法创建目录 {}：{}", dest.display(), e))
            })?;
        } else {
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent).map_err(|e| {
                    SvnError::CommandFailed(format!("无法创建目录 {}：{}", parent.display(), e))
                })?;
            }
            export_revision_url(&url, revision, &dest).await?;
        }
    }
    Ok((skipped, directories))
}

/// 按 peg 修订导出单个文件或目录，绝不覆盖已有目标。
async fn export_revision_url(url: &str, revision: u64, dest: &Path) -> Result<(), SvnError> {
    let source = normalize_svn_target(&format!("{url}@{revision}"));
    let target = normalize_svn_target(&dest.to_string_lossy());
    // --ignore-externals 保证不把别处的外部引用也拉下来，.svn 由 export 天然排除。
    execute_svn_long(
        &["export", "--ignore-externals", "--", &source, &target],
        None,
    )
    .await
    .map(|_| ())
}

fn split_content_lines(content: &str) -> (Vec<String>, bool) {
    let normalized = content.replace("\r\n", "\n").replace('\r', "\n");
    let has_trailing_newline = normalized.ends_with('\n');
    let mut lines: Vec<String> = normalized.split('\n').map(str::to_string).collect();
    if has_trailing_newline {
        lines.pop();
    }
    (lines, has_trailing_newline)
}

fn build_unversioned_file_diff(file: &str, content: &str) -> String {
    let (lines, has_trailing_newline) = split_content_lines(content);

    let mut diff = String::new();
    diff.push_str(&format!("Index: {}\n", file));
    diff.push_str("===================================================================\n");
    diff.push_str(&format!("--- {}\t(nonexistent)\n", file));
    diff.push_str(&format!("+++ {}\t(working copy)\n", file));
    diff.push_str(&format!("@@ -0,0 +1,{} @@\n", lines.len()));
    for line in &lines {
        diff.push('+');
        diff.push_str(line);
        diff.push('\n');
    }
    if !has_trailing_newline && !lines.is_empty() {
        diff.push_str("\\ No newline at end of file\n");
    }
    diff
}

/// Renders a working-copy file that is gone from disk and unmodified in the
/// BASE revision as a full deletion diff.
fn build_deleted_file_diff(file: &str, content: &str, revision: u64) -> String {
    let (lines, has_trailing_newline) = split_content_lines(content);
    let old_label = if revision > 0 {
        format!("--- {}\t(revision {})", file, revision)
    } else {
        format!("--- {}\t(revision BASE)", file)
    };

    let mut diff = String::new();
    diff.push_str(&format!("Index: {}\n", file));
    diff.push_str("===================================================================\n");
    diff.push_str(&old_label);
    diff.push('\n');
    diff.push_str(&format!("+++ {}\t(nonexistent)\n", file));
    diff.push_str(&format!("@@ -1,{} +0,0 @@\n", lines.len()));
    for line in &lines {
        diff.push('-');
        diff.push_str(line);
        diff.push('\n');
    }
    if !has_trailing_newline && !lines.is_empty() {
        diff.push_str("\\ No newline at end of file\n");
    }
    diff
}

const DIRECTORY_SUMMARY_LIMIT: usize = 200;

fn collect_directory_entries(
    directory: &Path,
    prefix: &str,
    entries: &mut Vec<String>,
    limit: usize,
) {
    let Ok(read_dir) = fs::read_dir(directory) else {
        return;
    };
    let mut children: Vec<_> = read_dir.filter_map(Result::ok).collect();
    children.sort_by_key(|entry| entry.file_name());
    for child in children {
        if entries.len() >= limit {
            return;
        }
        let name = child.file_name().to_string_lossy().into_owned();
        if name == ".svn" {
            continue;
        }
        let display = format!("{}{}", prefix, name);
        if child.file_type().map(|kind| kind.is_dir()).unwrap_or(false) {
            entries.push(format!("{}/", display));
            collect_directory_entries(&child.path(), &format!("{}/", display), entries, limit);
        } else {
            entries.push(display);
        }
    }
}

/// Directories are not text files: SVN has no diff for an unversioned
/// directory, so show what it contains instead of failing to read it.
fn build_unversioned_directory_summary(file: &str, directory: &Path) -> String {
    let mut entries = Vec::new();
    collect_directory_entries(directory, "", &mut entries, DIRECTORY_SUMMARY_LIMIT);

    let mut summary = format!(
        "未纳管目录：{}\n目录不是文本文件，无法显示文本差异。\n",
        file
    );
    if entries.is_empty() {
        summary.push_str("\n（空目录）\n");
    } else {
        summary.push_str(&format!("\n目录内容（{} 项）：\n", entries.len()));
        for entry in &entries {
            summary.push_str("  ");
            summary.push_str(entry);
            summary.push('\n');
        }
        if entries.len() >= DIRECTORY_SUMMARY_LIMIT {
            summary.push_str("  …（仅显示前 200 项）\n");
        }
    }
    summary
}

async fn status_has_item(workspace: &str, file: &str, item: &str) -> Result<bool, SvnError> {
    let target = normalize_svn_target(file);
    let output = execute_svn(
        &[
            "status",
            "--xml",
            "--verbose",
            "--depth",
            "empty",
            "--",
            &target,
        ],
        Some(workspace),
    )
    .await?;
    let statuses = parse_status_xml(&output)?;
    Ok(statuses.iter().any(|status| status.status_code == item))
}

/// `svn diff` prints nothing for a node that disappeared from disk without
/// being scheduled for deletion (`!`). Rebuild the deletion from BASE content.
async fn missing_file_diff(workspace: &str, file: &str) -> Result<Option<String>, SvnError> {
    if file.contains("://") {
        return Ok(None);
    }
    // Unreadable local state is reported normally; only a vanished path needs
    // the status check, keeping unchanged files on the fast path.
    if fs::symlink_metadata(Path::new(workspace).join(file)).is_ok() {
        return Ok(None);
    }
    if !status_has_item(workspace, file, "missing").await? {
        return Ok(None);
    }

    let target = normalize_svn_target(file);
    let revision = execute_svn(
        &["info", "--show-item", "revision", "--", &target],
        Some(workspace),
    )
    .await
    .ok()
    .and_then(|output| output.trim().parse::<u64>().ok())
    .unwrap_or(0);
    let content = match execute_svn(&["cat", "-r", "BASE", "--", &target], Some(workspace)).await {
        Ok(content) => content,
        // BASE content can be unavailable (e.g. a replaced node); keep the
        // generic empty-diff message instead of surfacing a read failure.
        Err(_) => return Ok(None),
    };
    if content.contains('\0') {
        return Ok(None);
    }
    Ok(Some(build_deleted_file_diff(file, &content, revision)))
}

async fn is_unversioned_file(workspace: &str, file: &str) -> Result<bool, SvnError> {
    let normalized_file = normalize_svn_path(file);
    let mut candidate = Path::new(&normalized_file);
    loop {
        let target = normalize_svn_target(&candidate.to_string_lossy());
        let output = execute_svn(
            &[
                "status",
                "--xml",
                "--verbose",
                "--depth",
                "empty",
                "--",
                &target,
            ],
            Some(workspace),
        )
        .await?;
        let statuses = parse_status_xml(&output)?;
        if !statuses.is_empty() {
            return Ok(statuses
                .iter()
                .any(|status| status.status_code == "unversioned"));
        }
        // SVN reports no entry for a file below an unversioned directory.
        // Inspect ancestors without recursively scanning their contents.
        match candidate.parent() {
            Some(parent) if !parent.as_os_str().is_empty() && parent != candidate => {
                candidate = parent;
            }
            _ => return Ok(false),
        }
    }
}

pub async fn remote_info(path: &str) -> Result<SvnInfo, SvnError> {
    let args = vec!["info", "-r", "HEAD", "--xml"];
    let output = execute_svn(&args, Some(path)).await?;
    parse_info_xml(&output)
}

/// 仓库里的一个目录项：`svn list` 输出的名称、是否目录与所在修订。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteEntry {
    pub name: String,
    pub directory: bool,
    pub revision: u64,
}

/// 按 URL 列出仓库中某一层级的条目，供检出前的远端浏览使用。
pub async fn remote_list(url: &str, revision: Option<u64>) -> Result<Vec<RemoteEntry>, SvnError> {
    let rev = revision.map(|value| value.to_string());
    let mut args: Vec<&str> = vec!["list", "--xml"];
    if let Some(value) = rev.as_deref() {
        args.push("-r");
        args.push(value);
    }
    args.push("--");
    args.push(url);
    let output = execute_svn(&args, None).await?;
    Ok(parse_list_xml(&output)?
        .into_iter()
        .map(|(name, directory, revision)| RemoteEntry {
            name,
            directory,
            revision,
        })
        .collect())
}

pub async fn connection_info(target: &str) -> Result<SvnInfo, SvnError> {
    if target.contains("://") {
        let output = execute_svn(&["info", "-r", "HEAD", "--xml", "--", target], None).await?;
        parse_info_xml(&output)
    } else {
        remote_info(target).await
    }
}

pub async fn commit(
    path: &str,
    message: &str,
    files: Option<&[String]>,
) -> Result<String, SvnError> {
    let mut args: Vec<String> = vec!["commit".to_string(), "-m".to_string(), message.to_string()];

    if let Some(file_list) = files {
        if file_list.is_empty() {
            return Err(SvnError::InvalidArguments(
                "显式文件列表不能为空；省略文件列表可提交整个工作副本".to_string(),
            ));
        }
        // SVN directory deletion/replacement is atomic even with --depth empty.
        // Validate against fresh status so deselected descendants cannot slip in.
        let statuses = status(path).await?;
        let selected: HashSet<String> = file_list
            .iter()
            .map(|file| {
                normalize_svn_path(file)
                    .trim_start_matches("./")
                    .trim_end_matches('/')
                    .to_string()
            })
            .collect();
        for entry in &statuses {
            let target = normalize_svn_path(&entry.path);
            if !selected.contains(&target) {
                continue;
            }
            if entry.history && Path::new(path).join(&entry.path).is_dir() {
                let origin = super::working_copy::moved_from(path, &entry.path)
                    .await?
                    .ok_or_else(|| {
                        SvnError::InvalidArguments(format!(
                            "复制的目录 {} 包含隐式子项，暂不支持部分提交",
                            entry.path
                        ))
                    })?;
                if !selected.contains(&origin)
                    || !statuses.iter().any(|source| {
                        normalize_svn_path(&source.path) == origin
                            && source.status_code == "deleted"
                    })
                {
                    return Err(SvnError::InvalidArguments(format!(
                        "移动目录 {} 时必须同时选择源目录 {}",
                        entry.path, origin
                    )));
                }
                let prefix = format!("{target}/");
                if statuses.iter().any(|child| {
                    let child_path = normalize_svn_path(&child.path);
                    child_path.starts_with(&prefix)
                        && !matches!(child.status_code.as_str(), "unversioned" | "ignored")
                        && !selected.contains(&child_path)
                }) {
                    return Err(SvnError::InvalidArguments(format!(
                        "移动目录 {} 必须包含全部子项变更",
                        entry.path
                    )));
                }
            }
            if matches!(entry.status_code.as_str(), "deleted" | "replaced") {
                let prefix = format!("{}/", target);
                if statuses.iter().any(|child| {
                    let child_path = normalize_svn_path(&child.path);
                    child_path.starts_with(&prefix) && !selected.contains(&child_path)
                }) {
                    return Err(SvnError::InvalidArguments(format!(
                        "目录 {} 的删除或替换必须包含全部子项，请完整勾选该目录或取消该目录的选择",
                        entry.path
                    )));
                }
            }
        }
        args.extend(["--depth".to_string(), "empty".to_string()]);
        append_targets(&mut args, file_list);
    }

    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    execute_svn(&args_refs, Some(path)).await
}

fn populate_status_directories(workspace: &str, entries: &mut [SvnStatus]) {
    for entry in entries {
        // SVN status XML does not include node kinds, and unversioned folders
        // appear as single entries without their children.
        entry.directory = Path::new(workspace).join(&entry.path).is_dir();
    }
}

pub async fn status(path: &str) -> Result<Vec<SvnStatus>, SvnError> {
    let output = execute_svn(&["status", "--xml"], Some(path)).await?;
    let mut entries = parse_status_xml(&output)?;
    // Default status collapses deleted directories. Expand only affected
    // targets, avoiding a second verbose traversal of the whole workspace.
    let targets: Vec<_> = entries
        .iter()
        .filter(|entry| matches!(entry.status_code.as_str(), "deleted" | "replaced"))
        .map(|entry| normalize_svn_target(&entry.path))
        .collect();
    for group in targets.chunks(16) {
        let mut args: Vec<String> = ["status", "--xml", "--verbose", "--"]
            .iter()
            .map(|arg| arg.to_string())
            .collect();
        args.extend(group.iter().cloned());
        let refs: Vec<_> = args.iter().map(String::as_str).collect();
        let output = execute_svn(&refs, Some(path)).await?;
        entries.extend(parse_status_xml(&output)?);
    }
    let mut changed = std::collections::BTreeMap::new();
    for entry in entries {
        if !matches!(entry.status_code.as_str(), "normal" | "none")
            || matches!(entry.prop_status.as_str(), "modified" | "conflicted")
        {
            changed.insert(entry.path.clone(), entry);
        }
    }
    let mut entries: Vec<_> = changed.into_values().collect();
    populate_status_directories(path, &mut entries);
    Ok(entries)
}

/// Query only exact paths. The filesystem event queue chooses these
/// targets; a complete status scan remains the fallback for unknown scope.
pub(super) async fn status_for_paths(
    path: &str,
    paths: &[String],
) -> Result<Vec<SvnStatus>, SvnError> {
    let mut entries = Vec::new();
    // Batch the identified paths; oversized platform argv limits fall back
    // to a complete scan in the caller.
    for group in paths.chunks(64) {
        let mut args: Vec<String> = ["status", "--xml", "--depth", "empty", "--"]
            .iter()
            .map(|arg| arg.to_string())
            .collect();
        args.extend(group.iter().map(|target| normalize_svn_target(target)));
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let output = execute_svn(&refs, Some(path)).await?;
        entries.extend(parse_status_xml(&output)?);
    }
    populate_status_directories(path, &mut entries);
    Ok(entries
        .into_iter()
        .filter(|entry| {
            !matches!(entry.status_code.as_str(), "normal" | "none" | "ignored")
                || matches!(entry.prop_status.as_str(), "modified" | "conflicted")
        })
        .collect())
}

fn build_log_args(
    limit: Option<u32>,
    start_rev: Option<u64>,
    end_rev: Option<u64>,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Vec<String> {
    let mut args: Vec<String> = vec![
        "log".to_string(),
        "--xml".to_string(),
        "--verbose".to_string(),
    ];

    if let Some(lim) = limit {
        args.push("-l".to_string());
        args.push(lim.to_string());
    }

    // Scan newest first so filtered batches and their revision cursor agree.
    if date_from.is_some() || date_to.is_some() {
        let newest = if let Some(rev) = start_rev {
            rev.to_string()
        } else if let Some(to) = date_to {
            // The date picker supplies a day, while SVN date revisions use an
            // instant. Include commits throughout the selected end day.
            format!("{{{}T23:59:59.999999}}", to)
        } else {
            "HEAD".to_string()
        };
        let oldest = date_from
            .map(|from| format!("{{{}}}", from))
            .unwrap_or_else(|| "1".to_string());
        args.push("-r".to_string());
        args.push(format!("{}:{}", newest, oldest));
    } else if let Some(start) = start_rev {
        if let Some(end) = end_rev {
            args.push("-r".to_string());
            args.push(format!("{}:{}", start, end));
        } else {
            args.push("-r".to_string());
            args.push(format!("{}:HEAD", start));
        }
    } else {
        args.push("-r".to_string());
        args.push("HEAD:1".to_string());
    }

    args
}

async fn fetch_log_batch(
    path: &str,
    limit: Option<u32>,
    start_rev: Option<u64>,
    end_rev: Option<u64>,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Result<Vec<SvnLogEntry>, SvnError> {
    let args = build_log_args(limit, start_rev, end_rev, date_from, date_to);
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let output = execute_svn(&args_refs, Some(path)).await?;
    let entries = parse_log_xml(&output)?;
    Ok(entries
        .into_iter()
        .filter(|entry| log_entry_matches_dates(entry, date_from, date_to))
        .collect())
}

fn log_entry_matches_dates(
    entry: &SvnLogEntry,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> bool {
    if date_from.is_none() && date_to.is_none() {
        return true;
    }
    let Ok(timestamp) = DateTime::parse_from_rfc3339(&entry.date) else {
        return false;
    };
    let local_day = timestamp
        .with_timezone(&Local)
        .format("%Y-%m-%d")
        .to_string();
    date_from.is_none_or(|from| local_day.as_str() >= from)
        && date_to.is_none_or(|to| local_day.as_str() <= to)
}

fn log_entry_matches(entry: &SvnLogEntry, keyword: Option<&str>, author: Option<&str>) -> bool {
    if let Some(author_filter) = author.map(str::trim).filter(|value| !value.is_empty()) {
        if !entry.author.eq_ignore_ascii_case(author_filter) {
            return false;
        }
    }

    let Some(keyword) = keyword.map(str::trim).filter(|value| !value.is_empty()) else {
        return true;
    };
    let keyword = keyword.to_lowercase();

    entry.message.to_lowercase().contains(&keyword)
}

fn append_unique_log_matches(
    matches: &mut Vec<SvnLogEntry>,
    seen_revisions: &mut HashSet<u64>,
    batch: &[SvnLogEntry],
    keyword: Option<&str>,
    author: Option<&str>,
    limit: Option<u32>,
) -> bool {
    for entry in batch {
        if log_entry_matches(entry, keyword, author) && seen_revisions.insert(entry.revision) {
            matches.push(entry.clone());
            if limit.is_some_and(|limit| matches.len() >= limit as usize) {
                return true;
            }
        }
    }

    false
}

async fn filtered_log(
    path: &str,
    limit: Option<u32>,
    start_rev: Option<u64>,
    end_rev: Option<u64>,
    keyword: Option<&str>,
    author: Option<&str>,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Result<Vec<SvnLogEntry>, SvnError> {
    let scan_limit = limit.unwrap_or(200).saturating_mul(4).max(200);
    let mut cursor = start_rev;
    let mut matches = Vec::new();
    let mut seen_revisions = HashSet::new();

    loop {
        let batch =
            fetch_log_batch(path, Some(scan_limit), cursor, end_rev, date_from, date_to).await?;
        if batch.is_empty() {
            break;
        }

        if append_unique_log_matches(
            &mut matches,
            &mut seen_revisions,
            &batch,
            keyword,
            author,
            limit,
        ) {
            return Ok(matches);
        }

        let oldest_revision = batch.last().map(|entry| entry.revision).unwrap_or(1);
        if oldest_revision <= 1 || batch.len() < scan_limit as usize {
            break;
        }
        cursor = Some(oldest_revision - 1);
    }

    Ok(matches)
}

pub async fn file_log(
    workspace: &str,
    file: &str,
    limit: Option<u32>,
    start_rev: Option<u64>,
) -> Result<Vec<SvnLogEntry>, SvnError> {
    let mut args = build_log_args(limit, start_rev, Some(1), None, None);
    append_targets(&mut args, &[file.to_string()]);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = execute_svn(&refs, Some(workspace)).await?;
    parse_log_xml(&output)
}

pub async fn log(
    path: &str,
    limit: Option<u32>,
    start_rev: Option<u64>,
    end_rev: Option<u64>,
    keyword: Option<&str>,
    author: Option<&str>,
    date_from: Option<&str>,
    date_to: Option<&str>,
) -> Result<Vec<SvnLogEntry>, SvnError> {
    let has_keyword = keyword.is_some_and(|value| !value.trim().is_empty());
    let has_author = author.is_some_and(|value| !value.trim().is_empty());
    if has_keyword || has_author {
        return filtered_log(
            path,
            limit.map(|limit| limit.max(1)),
            start_rev,
            end_rev,
            keyword,
            author,
            date_from,
            date_to,
        )
        .await;
    }

    fetch_log_batch(path, limit, start_rev, end_rev, date_from, date_to).await
}

pub async fn current_user(path: &str) -> Result<Option<SvnAuthUser>, SvnError> {
    let info = info(path).await?;
    let output = execute_svn(&["auth"], Some(path)).await?;
    Ok(parse_auth_user(&output, &info.repository_root))
}

pub async fn info(path: &str) -> Result<SvnInfo, SvnError> {
    let args = vec!["info", "--xml"];
    let output = execute_svn(&args, Some(path)).await?;
    parse_info_xml(&output)
}

pub async fn local_revision(path: &str) -> Result<u64, SvnError> {
    let args = vec!["info", "--show-item", "revision"];
    let output = execute_svn(&args, Some(path)).await?;
    output
        .trim()
        .parse()
        .map_err(|_| SvnError::ParseError(format!("无法解析本地工作副本版本：{}", output.trim())))
}

fn parse_auth_user(output: &str, repository_root: &str) -> Option<SvnAuthUser> {
    let root_key = normalize_url_key(repository_root);
    let host_key = extract_url_host_key(repository_root);

    output
        .split("------------------------------------------------------------------------")
        .filter_map(|block| {
            let mut realm = "";
            let mut username = "";
            for line in block.lines() {
                if let Some(value) = line.strip_prefix("Authentication realm:") {
                    realm = value.trim();
                } else if let Some(value) = line.strip_prefix("Username:") {
                    username = value.trim();
                }
            }
            if username.is_empty() {
                return None;
            }

            let normalized_realm = normalize_url_key(realm);
            let matches_root = !root_key.is_empty() && normalized_realm.contains(&root_key);
            let matches_host = host_key
                .as_ref()
                .is_some_and(|host| normalized_realm.contains(host));
            if matches_root || matches_host {
                Some(SvnAuthUser {
                    username: username.to_string(),
                    realm: realm.to_string(),
                })
            } else {
                None
            }
        })
        .next()
}

fn normalize_url_key(value: &str) -> String {
    value
        .trim()
        .trim_matches('<')
        .trim_matches('>')
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

fn extract_url_host_key(value: &str) -> Option<String> {
    let normalized = normalize_url_key(value);
    let (_, rest) = normalized.split_once("://")?;
    let host = rest.split('/').next()?.trim();
    if host.is_empty() {
        None
    } else {
        Some(host.to_string())
    }
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct BlameLine {
    pub revision: u64,
    pub author: String,
    pub line: String,
}

pub async fn blame(workspace: &str, file: &str) -> Result<Vec<BlameLine>, SvnError> {
    let target = normalize_svn_target(file);
    let args = vec!["blame", "--", &target];
    let output = execute_svn(&args, Some(workspace)).await?;
    parse_blame_text(&output)
}

pub async fn diff(
    workspace: &str,
    file: &str,
    old_rev: Option<u64>,
    new_rev: Option<u64>,
) -> Result<DiffResult, SvnError> {
    diff_with_text_override(workspace, file, old_rev, new_rev, false).await
}

/// 读取指定修订的文件内容，供外部比对工具落盘使用。
/// `revision` 只接受 `BASE` 或纯数字修订号；数字修订用 peg 定位，兼容工作副本
/// 中已改名或删除的路径。
pub async fn cat(workspace: &str, file: &str, revision: &str) -> Result<String, SvnError> {
    let valid = revision == "BASE"
        || (!revision.is_empty() && revision.bytes().all(|byte| byte.is_ascii_digit()));
    if !valid {
        return Err(SvnError::InvalidArguments(
            "修订号必须是 BASE 或纯数字".to_string(),
        ));
    }
    let diff_file = normalize_workspace_diff_file(workspace, file)?;
    let mut args = vec!["cat".to_string(), "-r".to_string(), revision.to_string()];
    if revision == "BASE" {
        args.extend(["--".to_string(), normalize_svn_target(&diff_file)]);
    } else {
        append_targets(&mut args, &[format!("{diff_file}@{revision}")]);
    }
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    execute_svn(&args_refs, Some(workspace)).await
}

/// 去掉目标末尾的 peg 修订号：`cat`/`export` 会自己追加 `@修订号`，目标上再带 peg
/// 会被 SVN 解析成路径的一部分（`url@3@5` 里的节点名是 `url@3`）。
pub(super) fn strip_peg_revision(file: &str) -> &str {
    let Some((base, suffix)) = file.rsplit_once('@') else {
        return file;
    };
    if base.is_empty() || suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
        return file;
    }
    base
}

/// 读取指定修订下文件的原始字节，供图片预览使用。`cat` 会把输出按文本解码，
/// 二进制内容会损坏，因此这里用 `svn export` 落到临时文件再读回。
pub async fn cat_bytes(workspace: &str, file: &str, revision: &str) -> Result<Vec<u8>, SvnError> {
    let valid = revision == "BASE"
        || (!revision.is_empty() && revision.bytes().all(|byte| byte.is_ascii_digit()));
    if !valid {
        return Err(SvnError::InvalidArguments(
            "修订号必须是 BASE 或纯数字".to_string(),
        ));
    }
    let diff_file = normalize_workspace_diff_file(workspace, file)?;
    // 目标可能自带 peg（更新结果里的 URL），先剥掉再由本函数追加。
    let diff_file = strip_peg_revision(&diff_file).to_string();
    static SEQUENCE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let sequence = SEQUENCE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let directory = std::env::temp_dir().join(format!(
        "gpuisvn-cat-bytes-{}-{sequence}",
        std::process::id()
    ));
    fs::create_dir_all(&directory)
        .map_err(|e| SvnError::CommandFailed(format!("无法创建临时目录：{}", e)))?;
    let destination = directory.join("file");
    let mut args = vec![
        "export".to_string(),
        "-r".to_string(),
        revision.to_string(),
        "--force".to_string(),
    ];
    let target = if revision == "BASE" {
        diff_file
    } else {
        format!("{diff_file}@{revision}")
    };
    append_targets(
        &mut args,
        &[target, destination.to_string_lossy().to_string()],
    );
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let result = async {
        execute_svn(&args_refs, Some(workspace)).await?;
        fs::read(&destination)
            .map_err(|e| SvnError::CommandFailed(format!("无法读取导出结果：{}", e)))
    }
    .await;
    let _ = fs::remove_dir_all(&directory);
    result
}

pub(super) async fn diff_with_text_override(
    workspace: &str,
    file: &str,
    old_rev: Option<u64>,
    new_rev: Option<u64>,
    force_text: bool,
) -> Result<DiffResult, SvnError> {
    let diff_file = normalize_workspace_diff_file(workspace, file)?;
    let mut args = build_diff_args(&diff_file, old_rev, new_rev)?;
    if force_text {
        args.insert(1, "--force".to_string());
    }
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    // Most previews are tracked changes. Ask for their diff directly instead
    // of launching an extra status process for every selected file.
    let output = match execute_svn(&args_refs, Some(workspace)).await {
        Ok(output) => output,
        Err(error)
            if old_rev.is_none()
                && new_rev.is_none()
                && error.to_string().contains("E155010")
                && is_unversioned_file(workspace, &diff_file).await? =>
        {
            let file_path = resolve_workspace_file_path(workspace, &diff_file)?;
            if file_path.is_dir() {
                return Ok(DiffResult {
                    path: diff_file.clone(),
                    diff: build_unversioned_directory_summary(&diff_file, &file_path),
                    old_revision: 0,
                    new_revision: 0,
                });
            }
            let content = fs::read(&file_path)
                .map_err(|e| SvnError::CommandFailed(format!("无法读取未版本文件：{}", e)))?;
            let content = crate::text_encoding::decode_output(&content);
            return Ok(DiffResult {
                path: diff_file.clone(),
                diff: build_unversioned_file_diff(&diff_file, content.as_ref()),
                old_revision: 0,
                new_revision: 0,
            });
        }
        Err(error) => return Err(error),
    };

    // `svn diff` emits nothing when a node was removed from disk without
    // `svn delete`; render its BASE content as a deletion so the panel is not
    // silent.
    if output.trim().is_empty() && old_rev.is_none() && new_rev.is_none() {
        if let Some(diff) = missing_file_diff(workspace, &diff_file).await? {
            return Ok(DiffResult {
                path: diff_file,
                diff,
                old_revision: 0,
                new_revision: 0,
            });
        }
    }

    let (result_old_rev, result_new_rev) = match (old_rev, new_rev) {
        (Some(old), Some(new)) => (old, new),
        (Some(change), None) => (change.saturating_sub(1), change),
        _ => (0, 0),
    };

    Ok(DiffResult {
        path: diff_file,
        diff: output,
        old_revision: result_old_rev,
        new_revision: result_new_rev,
    })
}

/// `svn diff` replaces the content with this message when the node carries a
/// binary `svn:mime-type`.
pub(super) const BINARY_TYPE_MARKER: &str = "Cannot display: file marked as a binary type.";

/// Working-copy and revision files above this size are not forced through
/// `svn diff --force`, because the command materialises the whole file. The
/// limit is deliberately generous: a large file often has a small diff, and the
/// virtual list can render the result.
const FORCED_TEXT_LIMIT: u64 = 32 * 1024 * 1024;

/// Hard budget for the streamed display diff. Beyond this the stream stops and
/// the pane shows a placeholder instead of a document that no one can scroll.
const MAX_DIFF_CHARS: usize = 128 * 1024 * 1024;

/// Synthetic diffs (an unversioned file rendered as additions) are built in
/// memory, so they keep the smaller forced-diff budget.
const MAX_FORCED_DIFF_CHARS: usize = 32 * 1024 * 1024;

/// Placeholder shown instead of a diff that blew the [`MAX_DIFF_CHARS`] budget.
const DIFF_TOO_LARGE_MESSAGE: &str = "差异内容超过 128 MB，已停止加载。";

/// Placeholder shown when `svn diff` needs longer than the stream deadline.
const DIFF_TIMEOUT_MESSAGE: &str = "差异计算超过 60 秒，已停止加载。";

/// Early-stop rules shared by both `svn diff` runs of the display path.
fn display_policy() -> StreamPolicy {
    StreamPolicy {
        max_chars: MAX_DIFF_CHARS,
        stop_marker: Some(BINARY_TYPE_MARKER),
        reject_unprintable: true,
    }
}

/// A display diff together with its line index, so the pane never rescans the
/// text on the UI thread.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiffDisplay {
    pub path: String,
    pub diff: String,
    /// Byte offset of every line start; always matches `diff`.
    pub line_offsets: Vec<u32>,
    pub old_revision: u64,
    pub new_revision: u64,
    /// The stream was cut short (size budget, deadline, or binary content), so
    /// `diff` holds a placeholder instead of a real diff.
    pub truncated: bool,
}

/// One streamed `svn diff` result before the fallbacks are applied.
struct DiffCapture {
    path: String,
    text: String,
    line_offsets: Vec<u32>,
    marker_found: bool,
    unprintable: bool,
    truncated: bool,
    /// Overrides [`DIFF_TOO_LARGE_MESSAGE`] when the stream was cut short for
    /// another reason, such as the deadline.
    placeholder: Option<&'static str>,
    old_revision: u64,
    new_revision: u64,
}

impl DiffCapture {
    fn from_text(path: String, text: String, old_revision: u64, new_revision: u64) -> Self {
        let line_offsets = crate::diff_document::line_offsets(&text);
        Self {
            path,
            text,
            line_offsets,
            marker_found: false,
            unprintable: false,
            truncated: false,
            placeholder: None,
            old_revision,
            new_revision,
        }
    }

    /// 未产生可用内容时的占位结果。
    fn placeholder(
        path: String,
        message: &'static str,
        old_revision: u64,
        new_revision: u64,
    ) -> Self {
        Self {
            path,
            text: String::new(),
            line_offsets: Vec::new(),
            marker_found: false,
            unprintable: false,
            truncated: true,
            placeholder: Some(message),
            old_revision,
            new_revision,
        }
    }

    fn into_display(self) -> DiffDisplay {
        if self.truncated {
            return DiffDisplay {
                path: self.path,
                diff: self
                    .placeholder
                    .unwrap_or(DIFF_TOO_LARGE_MESSAGE)
                    .to_string(),
                line_offsets: vec![0],
                old_revision: self.old_revision,
                new_revision: self.new_revision,
                truncated: true,
            };
        }
        DiffDisplay {
            path: self.path,
            diff: self.text,
            line_offsets: self.line_offsets,
            old_revision: self.old_revision,
            new_revision: self.new_revision,
            truncated: false,
        }
    }
}

/// Streams one `svn diff` invocation and applies the unversioned / missing-file
/// fallbacks that the buffered path has.
async fn diff_capture(
    workspace: &str,
    file: &str,
    old_rev: Option<u64>,
    new_rev: Option<u64>,
    force_text: bool,
) -> Result<DiffCapture, SvnError> {
    let diff_file = normalize_workspace_diff_file(workspace, file)?;
    let mut args = build_diff_args(&diff_file, old_rev, new_rev)?;
    if force_text {
        args.insert(1, "--force".to_string());
    }
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    let capture = match execute_svn_stream(&args_refs, Some(workspace), display_policy()).await {
        Ok(capture) => capture,
        // 超时不是错误：面板应该解释为什么没有内容，而不是弹一个失败提示。
        Err(SvnError::Timeout) => {
            let (old, new) = revision_pair(old_rev, new_rev);
            return Ok(DiffCapture::placeholder(
                diff_file,
                DIFF_TIMEOUT_MESSAGE,
                old,
                new,
            ));
        }
        Err(error)
            if old_rev.is_none()
                && new_rev.is_none()
                && error.to_string().contains("E155010")
                && is_unversioned_file(workspace, &diff_file).await? =>
        {
            let file_path = resolve_workspace_file_path(workspace, &diff_file)?;
            if file_path.is_dir() {
                let summary = build_unversioned_directory_summary(&diff_file, &file_path);
                return Ok(DiffCapture::from_text(diff_file, summary, 0, 0));
            }
            let content = fs::read(&file_path)
                .map_err(|e| SvnError::CommandFailed(format!("无法读取未版本文件：{}", e)))?;
            if content.len() > MAX_FORCED_DIFF_CHARS {
                return Ok(DiffCapture::placeholder(
                    diff_file,
                    DIFF_TOO_LARGE_MESSAGE,
                    0,
                    0,
                ));
            }
            let content = crate::text_encoding::decode_output(&content);
            let text = build_unversioned_file_diff(&diff_file, content.as_ref());
            return Ok(DiffCapture::from_text(diff_file, text, 0, 0));
        }
        Err(error) => return Err(error),
    };

    if capture.truncated {
        let (old, new) = revision_pair(old_rev, new_rev);
        return Ok(DiffCapture::placeholder(
            diff_file,
            DIFF_TOO_LARGE_MESSAGE,
            old,
            new,
        ));
    }

    // `svn diff` emits nothing when a node was removed from disk without
    // `svn delete`; render its BASE content as a deletion so the panel is not
    // silent.
    if capture.text.trim().is_empty() && old_rev.is_none() && new_rev.is_none() {
        if let Some(diff) = missing_file_diff(workspace, &diff_file).await? {
            return Ok(DiffCapture::from_text(diff_file, diff, 0, 0));
        }
    }

    let (result_old_rev, result_new_rev) = revision_pair(old_rev, new_rev);

    Ok(DiffCapture {
        path: diff_file,
        text: capture.text,
        line_offsets: capture.line_offsets,
        marker_found: capture.marker_found,
        unprintable: capture.unprintable,
        truncated: false,
        placeholder: None,
        old_revision: result_old_rev,
        new_revision: result_new_rev,
    })
}

/// Revision pair implied by an optional `-r` selection, matching the buffered
/// path so both frontends label the same diff identically.
fn revision_pair(old_rev: Option<u64>, new_rev: Option<u64>) -> (u64, u64) {
    match (old_rev, new_rev) {
        (Some(old), Some(new)) => (old, new),
        (Some(change), None) => (change.saturating_sub(1), change),
        _ => (0, 0),
    }
}

/// Diff for a read-only pane. Subversion marks most non-ASCII files (UTF-8 or
/// GBK) as `application/octet-stream` during `svn add`, so a binary-marked diff
/// is retried with `--force` when the content is actually text.
///
/// The output is decoded incrementally and carries its line index; anything past
/// [`MAX_DIFF_CHARS`] is dropped mid-stream with an explanatory placeholder, so a
/// huge diff can neither exhaust memory nor stall the pane.
pub async fn diff_for_display(
    workspace: &str,
    file: &str,
    old_rev: Option<u64>,
    new_rev: Option<u64>,
) -> Result<DiffDisplay, SvnError> {
    let plain = diff_capture(workspace, file, old_rev, new_rev, false).await?;
    if !plain.marker_found {
        return Ok(plain.into_display());
    }
    if !forced_text_allowed(workspace, &plain.path, old_rev, new_rev).await {
        return Ok(plain.into_display());
    }
    match diff_capture(workspace, file, old_rev, new_rev, true).await {
        // 逐行解码已经挡掉了不可打印内容，这里只需确认没命中二进制标记与预算。
        Ok(forced) if !forced.marker_found && !forced.truncated && !forced.unprintable => {
            Ok(forced.into_display())
        }
        // A genuine binary file keeps the original placeholder.
        _ => Ok(plain.into_display()),
    }
}

/// Confirms that the node SVN marked binary is small and text-like enough to
/// render. Working-copy diffs inspect the local file; revision diffs ask SVN
/// for the stored size first so a huge archive is never forced into memory.
async fn forced_text_allowed(
    workspace: &str,
    file: &str,
    old_rev: Option<u64>,
    new_rev: Option<u64>,
) -> bool {
    if old_rev.is_none() && new_rev.is_none() {
        let Ok(path) = resolve_workspace_file_path(workspace, file) else {
            return false;
        };
        let Ok(metadata) = fs::metadata(&path) else {
            return false;
        };
        if !metadata.is_file() || metadata.len() > FORCED_TEXT_LIMIT {
            return false;
        }
        return read_text_sample(&path)
            .map(|sample| crate::text_encoding::is_text_sample(&sample))
            .unwrap_or(false);
    }
    // Check the newer revision first so additions work, then the older one for
    // deletions; a reply without a size (a directory) stays binary.
    let revisions = match (old_rev, new_rev) {
        (Some(old), Some(new)) => vec![new, old],
        (Some(change), None) => vec![change, change.saturating_sub(1)],
        _ => return false,
    };
    let target = normalize_svn_target(file);
    for revision in revisions {
        let revision = revision.to_string();
        let Ok(list) = execute_svn(
            &["list", "--xml", "-r", &revision, "--", &target],
            Some(workspace),
        )
        .await
        else {
            continue;
        };
        if let Some(size) = parse_list_size(&list) {
            return size <= FORCED_TEXT_LIMIT;
        }
    }
    false
}

fn read_text_sample(path: &Path) -> std::io::Result<Vec<u8>> {
    use std::io::Read as _;
    let mut sample = vec![0u8; 8192];
    let mut input = fs::File::open(path)?;
    let mut length = 0usize;
    while length < sample.len() {
        let read = input.read(&mut sample[length..])?;
        if read == 0 {
            break;
        }
        length += read;
    }
    sample.truncate(length);
    Ok(sample)
}

fn parse_list_size(xml: &str) -> Option<u64> {
    let start = xml.find("<size>")? + "<size>".len();
    let end = xml[start..].find("</size>")? + start;
    xml[start..end].trim().parse().ok()
}

fn patch_output_has_conflicts(output: &str) -> bool {
    output.lines().any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with("C ")
            || trimmed.contains(".svnpatch.rej")
            || trimmed.to_ascii_lowercase().contains("rejected hunk")
    })
}

pub async fn apply_patch(workspace: &str, patch: &str, reverse: bool) -> Result<String, SvnError> {
    if patch.trim().is_empty() {
        return Err(SvnError::InvalidArguments("补丁内容不能为空".to_string()));
    }

    let workspace_path = Path::new(workspace)
        .canonicalize()
        .map_err(|e| SvnError::CommandFailed(format!("无法访问工作副本目录：{}", e)))?;
    if !workspace_path.is_dir() {
        return Err(SvnError::InvalidArguments(
            "工作副本路径必须是目录".to_string(),
        ));
    }

    let patch_path = std::env::temp_dir().join(format!(
        "gpuisvn-stash-{}-{}.patch",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default()
    ));
    fs::write(&patch_path, patch)
        .map_err(|e| SvnError::CommandFailed(format!("无法创建临时补丁文件：{}", e)))?;

    let mut args = vec!["patch".to_string()];
    if reverse {
        args.push("--reverse-diff".to_string());
    }
    args.push(patch_path.to_string_lossy().into_owned());
    let workspace_cwd = workspace_path.to_string_lossy().into_owned();

    let mut dry_run_args = args.clone();
    dry_run_args.insert(1, "--dry-run".to_string());
    let dry_run_refs: Vec<&str> = dry_run_args.iter().map(|arg| arg.as_str()).collect();
    let dry_run = execute_svn(&dry_run_refs, Some(&workspace_cwd)).await;
    if let Ok(output) = &dry_run {
        if patch_output_has_conflicts(output) {
            let _ = fs::remove_file(&patch_path);
            return Err(SvnError::CommandFailed(
                "补丁与当前工作副本冲突，未应用任何更改".to_string(),
            ));
        }
    }
    if let Err(error) = dry_run {
        let _ = fs::remove_file(&patch_path);
        return Err(error);
    }

    let args_refs: Vec<&str> = args.iter().map(|arg| arg.as_str()).collect();
    let result = execute_svn(&args_refs, Some(&workspace_cwd))
        .await
        .and_then(|output| {
            if patch_output_has_conflicts(&output) {
                Err(SvnError::CommandFailed(
                    "补丁应用时发生冲突，贮藏记录已保留".to_string(),
                ))
            } else {
                Ok(output)
            }
        });
    let _ = fs::remove_file(&patch_path);
    result
}

pub async fn add(path: &str, files: &[String]) -> Result<String, SvnError> {
    let mut args: Vec<String> = vec!["add".to_string()];
    append_targets(&mut args, files);
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    execute_svn(&args_refs, Some(path)).await
}

pub async fn delete(path: &str, files: &[String]) -> Result<String, SvnError> {
    let mut args: Vec<String> = vec!["delete".to_string()];
    append_targets(&mut args, files);
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    execute_svn(&args_refs, Some(path)).await
}

pub async fn revert(path: &str, files: &[String]) -> Result<String, SvnError> {
    if files.is_empty() {
        return Err(SvnError::InvalidArguments(
            "Select at least one item to revert".into(),
        ));
    }
    let targets = files
        .iter()
        .map(|file| super::working_copy::local_target(path, file))
        .collect::<Result<Vec<_>, _>>()?;
    let mut args: Vec<String> = vec![
        "revert".into(),
        "--depth".into(),
        "infinity".into(),
        "--".into(),
    ];
    args.extend(targets);
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    execute_svn(&args_refs, Some(path)).await
}

pub async fn resolve(path: &str, files: &[String], strategy: &str) -> Result<String, SvnError> {
    if files.is_empty() || !matches!(strategy, "working" | "mine-full" | "theirs-full") {
        return Err(SvnError::InvalidArguments(
            "Select conflicts and a supported resolution strategy".into(),
        ));
    }
    let mut targets = Vec::new();
    for file in files {
        let target = super::working_copy::local_target(path, file)?;
        let xml = execute_svn(
            &["status", "--xml", "--depth", "empty", "--", &target],
            Some(path),
        )
        .await?;
        if !parse_status_xml(&xml)?
            .iter()
            .any(|entry| entry.status_code == "conflicted" || entry.prop_status == "conflicted")
        {
            return Err(SvnError::InvalidArguments(
                "The selected item no longer has a conflict".into(),
            ));
        }
        targets.push(target);
    }
    let mut args: Vec<String> = vec![
        "resolve".to_string(),
        "--accept".to_string(),
        strategy.to_string(),
    ];
    args.extend(["--depth".into(), "empty".into(), "--".into()]);
    args.extend(targets);
    let args_refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
    execute_svn(&args_refs, Some(path)).await
}

pub async fn cleanup(path: &str) -> Result<String, SvnError> {
    let args = vec!["cleanup"];
    execute_svn(&args, Some(path)).await
}

pub async fn switch_cmd(path: &str, url: &str) -> Result<String, SvnError> {
    let args = vec!["switch", url];
    execute_svn(&args, Some(path)).await
}

#[cfg(test)]
mod tests {
    use super::{
        append_targets, append_unique_log_matches, build_deleted_file_diff, build_diff_args,
        build_log_args, build_unversioned_file_diff, commit, join_under, log_entry_matches,
        log_entry_matches_dates, normalize_svn_path, normalize_svn_target,
        patch_output_has_conflicts, path_under_prefix, BINARY_TYPE_MARKER,
    };
    use crate::svn::executor::SvnError;
    use crate::{SvnLogEntry, SvnLogPath};
    use std::collections::HashSet;
    use std::path::Path;

    #[test]
    fn peg_revisions_are_not_escaped_as_literal_at_signs() {
        assert_eq!(normalize_svn_target("/trunk/a.txt@123"), "/trunk/a.txt@123");
        assert_eq!(
            normalize_svn_target("^/trunk/a.txt@HEAD"),
            "^/trunk/a.txt@HEAD"
        );
        assert_eq!(
            normalize_svn_target("/trunk/a.txt@{2024-01-01}"),
            "/trunk/a.txt@{2024-01-01}"
        );
        assert_eq!(
            normalize_svn_target("notes/meeting@team.txt"),
            "notes/meeting@team.txt@"
        );
        assert_eq!(normalize_svn_target("notes/meeting@"), "notes/meeting@@");
        assert_eq!(
            normalize_svn_target("https://host/repo/a@123"),
            "https://host/repo/a@123"
        );
    }

    #[test]
    fn target_arguments_are_separated_from_options() {
        let mut args = vec!["add".to_string()];
        append_targets(
            &mut args,
            &["-leading-dash.txt".to_string(), "src/main.rs".to_string()],
        );
        assert_eq!(args, ["add", "--", "-leading-dash.txt", "src/main.rs"]);
    }

    #[test]
    fn export_local_files_and_directories_without_metadata_or_overwrites() {
        use std::process::Command;
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-export-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let repo = root.join("repo");
        let wc = root.join("wc");
        assert!(Command::new("svnadmin")
            .arg("create")
            .arg(&repo)
            .status()
            .unwrap()
            .success());
        let url = format!(
            "file:///{}",
            repo.to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        assert!(Command::new("svn")
            .args(["checkout", &url, wc.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success());
        std::fs::create_dir(wc.join("folder")).unwrap();
        std::fs::write(wc.join("folder/a@b.txt"), "before").unwrap();
        for args in [vec!["add", "folder"], vec!["commit", "-m", "initial"]] {
            assert!(Command::new("svn")
                .args(args)
                .current_dir(&wc)
                .output()
                .unwrap()
                .status
                .success());
        }
        std::fs::write(wc.join("folder/a@b.txt"), "local changes").unwrap();
        std::fs::write(wc.join("folder/loose.txt"), "unversioned").unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let run = |file: &str, destination: &std::path::Path| {
            runtime.block_on(super::export(
                wc.to_str().unwrap(),
                file,
                destination.to_str().unwrap(),
            ))
        };
        let exported = root.join("directory@export");
        run("folder", &exported).unwrap();
        assert_eq!(
            std::fs::read_to_string(exported.join("a@b.txt")).unwrap(),
            "local changes"
        );
        assert!(!exported.join(".svn").exists());
        assert!(!exported.join("loose.txt").exists());
        run("folder/a@b.txt", &root.join("single-file")).unwrap();
        assert_eq!(
            std::fs::read_to_string(root.join("single-file/a@b.txt")).unwrap(),
            "local changes"
        );
        run(".", &root.join("whole-workspace")).unwrap();
        assert!(!root.join("whole-workspace/.svn").exists());
        assert!(run("folder", &exported).is_err());
        assert!(run("folder", &wc.join("folder/nested-export")).is_err());
        assert!(run("../repo", &root.join("outside")).is_err());
        assert!(run(".svn", &root.join("metadata")).is_err());
        let before = Command::new("svn")
            .args(["status"])
            .current_dir(&wc)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&before.stdout).contains("a@b.txt"));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// 修订变更导出只拿到该修订碰过的路径，且不动工作副本。
    #[test]
    fn export_revision_changes_only_the_touched_paths() {
        use std::process::Command;
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-revexport-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let repo = root.join("repo");
        let wc = root.join("wc");
        assert!(Command::new("svnadmin")
            .arg("create")
            .arg(&repo)
            .output()
            .unwrap()
            .status
            .success());
        let url = format!(
            "file:///{}",
            repo.to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        let svn = |args: &[&str]| {
            let output = Command::new("svn")
                .args(args)
                .current_dir(&wc)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "svn {args:?} failed: {}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).to_string()
        };
        assert!(Command::new("svn")
            .args(["checkout", &url, wc.to_str().unwrap()])
            .output()
            .unwrap()
            .status
            .success());

        std::fs::write(wc.join("old.txt"), "old").unwrap();
        std::fs::create_dir(wc.join("keep")).unwrap();
        std::fs::write(wc.join("keep/untouched.txt"), "stay").unwrap();
        svn(&["add", "old.txt", "keep"]);
        svn(&["commit", "-m", "seed"]);

        std::fs::create_dir(wc.join("trunk")).unwrap();
        std::fs::write(wc.join("trunk/new.txt"), "trunk").unwrap();
        std::fs::create_dir(wc.join("feature")).unwrap();
        svn(&["add", "trunk", "feature"]);
        svn(&["delete", "old.txt"]);
        svn(&["propset", "notes:reviewed", "yes", "keep"]);
        svn(&["commit", "-m", "target"]);
        // 部分 svn 版本提交后不会立刻刷新工作副本基线，先 update 再取修订号。
        svn(&["update"]);
        let revision: u64 = svn(&["info", "--show-item", "revision"])
            .trim()
            .parse()
            .unwrap();

        // 后续修订新增的文件不该出现在 r<revision> 的导出里。
        std::fs::write(wc.join("trunk/extra.txt"), "later").unwrap();
        svn(&["add", "trunk/extra.txt"]);
        svn(&["commit", "-m", "later"]);

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let destination = root.join("rev-export");
        let summary = runtime
            .block_on(super::export_revision_changes(
                wc.to_str().unwrap(),
                revision,
                destination.to_str().unwrap(),
            ))
            .unwrap();
        assert_eq!(summary.files, 1);
        assert!(summary.skipped.is_empty());
        assert_eq!(
            std::fs::read_to_string(destination.join("trunk/new.txt")).unwrap(),
            "trunk"
        );
        // 属性变更只留目录骨架，未改动的子项与后续修订的文件都不导出。
        assert!(destination.join("keep").is_dir());
        assert!(!destination.join("keep/untouched.txt").exists());
        assert!(!destination.join("trunk/extra.txt").exists());
        // 新增的空目录留壳，删除的路径不留内容。
        assert!(destination.join("feature").is_dir());
        assert!(!destination.join("old.txt").exists());
        assert!(!destination.join(".svn").exists());
        // 工作副本保持干净，导出不落盘到这里。
        assert!(svn(&["status"]).trim().is_empty());
        // 目标已存在或落在工作副本内都必须拒绝。
        assert!(runtime
            .block_on(super::export_revision_changes(
                wc.to_str().unwrap(),
                revision,
                destination.to_str().unwrap(),
            ))
            .is_err());
        assert!(runtime
            .block_on(super::export_revision_changes(
                wc.to_str().unwrap(),
                revision,
                wc.join("inside").to_str().unwrap(),
            ))
            .is_err());
        assert!(!wc.join("inside").exists());
        std::fs::remove_dir_all(root).unwrap();
    }

    /// 远端浏览按 URL 列出条目，目录与文件区分清楚。
    #[test]
    fn remote_list_reads_urls_without_a_working_copy() {
        use std::process::Command;
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-list-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&root).unwrap();
        let repo = root.join("repo");
        assert!(Command::new("svnadmin")
            .arg("create")
            .arg(&repo)
            .output()
            .unwrap()
            .status
            .success());
        let url = format!(
            "file:///{}",
            repo.to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        let seed = root.join("seed");
        std::fs::create_dir_all(seed.join("trunk/app")).unwrap();
        std::fs::write(seed.join("trunk/app/main.java"), "class A {}\n").unwrap();
        std::fs::write(seed.join("README.txt"), "readme\n").unwrap();
        assert!(Command::new("svn")
            .args(["import", seed.to_str().unwrap(), &url, "-m", "seed"])
            .output()
            .unwrap()
            .status
            .success());

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let names = |target: &str| {
            runtime
                .block_on(super::remote_list(target, None))
                .unwrap()
                .into_iter()
                .map(|entry| format!("{}{}", entry.name, if entry.directory { "/" } else { "" }))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&url), ["README.txt", "trunk/"]);
        assert_eq!(names(&format!("{url}/trunk")), ["app/"]);
        assert_eq!(names(&format!("{url}/trunk/app")), ["main.java"]);
        // 修订号跟随被列出的层级，供浏览界面展示。
        assert!(runtime
            .block_on(super::remote_list(&url, Some(1)))
            .unwrap()
            .iter()
            .all(|entry| entry.revision == 1));
        assert!(runtime
            .block_on(super::remote_list(&format!("{url}/missing"), None))
            .is_err());
        // 远端浏览先用 URL 解析仓库根：URL 必须作为参数传入，不能被当成工作目录，
        // 否则子进程启动失败会被报成「SVN 未安装」。
        let root_info = runtime.block_on(super::connection_info(&url)).unwrap();
        assert_eq!(root_info.repository_root.trim_end_matches('/'), url);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn revision_paths_outside_the_working_copy_are_reported() {
        assert_eq!(
            path_under_prefix("trunk/app", "/trunk/app/src/A.java").as_deref(),
            Some("src/A.java")
        );
        assert_eq!(path_under_prefix("trunk/app", "/trunk/other/B.java"), None);
        assert_eq!(
            path_under_prefix("trunk/app", "/trunk/application/C.java"),
            None
        );
        assert_eq!(
            path_under_prefix("trunk/app", "/trunk/app").as_deref(),
            Some("")
        );
        assert_eq!(
            path_under_prefix("", "/x/y.txt").as_deref(),
            Some("x/y.txt")
        );
        assert_eq!(
            join_under(Path::new("/tmp/out"), "src/main.java"),
            Path::new("/tmp/out").join("src").join("main.java")
        );
        assert_eq!(
            join_under(Path::new("/tmp/out"), "/src//main.java"),
            Path::new("/tmp/out").join("src").join("main.java")
        );
    }

    #[test]
    fn empty_targets_do_not_add_separator() {
        let mut args = vec!["commit".to_string()];
        append_targets(&mut args, &[]);
        assert_eq!(args, ["commit"]);
    }

    #[test]
    fn patch_conflicts_are_detected_before_pop_removes_the_entry() {
        assert!(patch_output_has_conflicts(
            "C         src/main.rs\n>         rejected hunk @@ -1 +1 @@"
        ));
        assert!(patch_output_has_conflicts("path/to/file.svnpatch.rej"));
        assert!(patch_output_has_conflicts("> rejected hunk @@ -2 +2 @@"));
        assert!(!patch_output_has_conflicts(
            "U         src/main.rs\n> applied hunk with offset 2"
        ));
    }

    #[test]
    fn commit_rejects_an_explicit_empty_file_list() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("failed to build tokio runtime");
        let result = runtime.block_on(commit(".", "message", Some(&[])));
        assert!(matches!(result, Err(SvnError::InvalidArguments(_))));
    }

    // Uses an isolated local repository; never touches a user's working copy.
    #[test]
    fn selected_commit_preserves_unselected_children_and_other_directories() {
        use std::process::Command;
        if Command::new("svnadmin").arg("--version").output().is_err() {
            eprintln!("Skipping local repository test: svnadmin is unavailable");
            return;
        }
        let directory = std::env::temp_dir().join(format!(
            "gpuisvn-commit-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let repository = directory.join("repository");
        let wc = directory.join("wc");
        let created = Command::new("svnadmin")
            .arg("create")
            .arg(&repository)
            .output()
            .unwrap();
        assert!(created.status.success());
        let url = format!(
            "file:///{}",
            repository
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        let run = |args: &[&str]| {
            let output = Command::new("svn")
                .args(args)
                .current_dir(if wc.exists() { &wc } else { &directory })
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).into_owned()
        };
        run(&["checkout", &url, wc.to_str().unwrap()]);
        std::fs::create_dir_all(wc.join("A")).unwrap();
        std::fs::create_dir_all(wc.join("B")).unwrap();
        for name in ["A/selected.txt", "A/keep.txt", "B/keep.txt"] {
            std::fs::write(wc.join(name), "before").unwrap();
        }
        run(&["add", "A", "B"]);
        run(&["commit", "-m", "initial"]);
        for name in ["A/selected.txt", "A/keep.txt", "B/keep.txt"] {
            std::fs::write(wc.join(name), "after").unwrap();
        }
        run(&["propset", "test:property", "changed", "A"]);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime
            .block_on(commit(
                wc.to_str().unwrap(),
                "directory properties only",
                Some(&["A".into()]),
            ))
            .unwrap();
        assert_eq!(
            run(&["propget", "-r", "HEAD", "test:property", "A"]).trim(),
            "changed"
        );
        assert_eq!(run(&["cat", "-r", "HEAD", "A/selected.txt"]), "before");
        assert!(run(&["status"]).contains("selected.txt"));
        run(&["update", "--depth", "empty", "."]);
        run(&["propset", "test:root", "root value", "."]);
        runtime
            .block_on(commit(
                wc.to_str().unwrap(),
                "root properties only",
                Some(&[".".into()]),
            ))
            .unwrap();
        assert_eq!(
            run(&["propget", "-r", "HEAD", "test:root", "."]).trim(),
            "root value"
        );
        assert_eq!(run(&["cat", "-r", "HEAD", "A/selected.txt"]), "before");
        runtime
            .block_on(commit(
                wc.to_str().unwrap(),
                "selected",
                Some(&["A".into(), "A/selected.txt".into()]),
            ))
            .unwrap();
        let remaining = run(&["status"]);
        assert!(remaining.contains("A/keep.txt") || remaining.contains("A\\keep.txt"));
        assert!(remaining.contains("B/keep.txt") || remaining.contains("B\\keep.txt"));
        assert!(!remaining.contains("selected.txt"));
        assert_eq!(run(&["cat", "-r", "HEAD", "A/keep.txt"]), "before");
        assert_eq!(run(&["cat", "-r", "HEAD", "A/selected.txt"]), "after");
        std::fs::create_dir(wc.join("A/new")).unwrap();
        std::fs::write(wc.join("A/new/chosen.txt"), "chosen").unwrap();
        std::fs::write(wc.join("A/new/excluded.txt"), "excluded").unwrap();
        run(&["add", "A/new"]);
        runtime
            .block_on(commit(
                wc.to_str().unwrap(),
                "new directory",
                Some(&["A/new".into(), "A/new/chosen.txt".into()]),
            ))
            .unwrap();
        assert!(run(&["status"]).contains("excluded.txt"));
        assert!(!run(&["list", "-r", "HEAD", "A/new"]).contains("excluded.txt"));
        std::fs::create_dir(wc.join("A/only-folder")).unwrap();
        std::fs::write(wc.join("A/only-folder/keep.txt"), "keep local").unwrap();
        run(&["add", "A/only-folder"]);
        runtime
            .block_on(commit(
                wc.to_str().unwrap(),
                "new directory only",
                Some(&["A/only-folder".into()]),
            ))
            .unwrap();
        assert!(run(&["list", "-r", "HEAD", "A/only-folder"]).is_empty());
        assert!(run(&["status", "A/only-folder"]).contains("keep.txt"));
        run(&["update"]);
        run(&["delete", "--force", "A"]);
        let partial_delete = runtime.block_on(commit(
            wc.to_str().unwrap(),
            "partial deletion",
            Some(&["A".into(), "A/selected.txt".into()]),
        ));
        assert!(matches!(partial_delete, Err(SvnError::InvalidArguments(_))));
        assert!(run(&["list", "-r", "HEAD", &url]).contains("A/"));
        let deletions = runtime
            .block_on(super::status(wc.to_str().unwrap()))
            .unwrap()
            .into_iter()
            .filter(|entry| {
                entry.path == "A" || entry.path.starts_with("A/") || entry.path.starts_with("A\\")
            })
            .map(|entry| entry.path)
            .collect::<Vec<_>>();
        runtime
            .block_on(commit(
                wc.to_str().unwrap(),
                "complete deletion",
                Some(&deletions),
            ))
            .unwrap();
        assert!(!run(&["list", "-r", "HEAD", &url]).contains("A/"));
        run(&["copy", "B", "C"]);
        let copied_directory = runtime.block_on(commit(
            wc.to_str().unwrap(),
            "copied directory",
            Some(&["C".into()]),
        ));
        assert!(matches!(
            copied_directory,
            Err(SvnError::InvalidArguments(_))
        ));
        assert!(!run(&["list", "-r", "HEAD", &url]).contains("C/"));
        // Exercise raw UI paths through every operation, including a literal
        // trailing @ and a similarly named file that must remain untouched.
        std::fs::write(wc.join("trailing"), "keep\n").unwrap();
        for name in ["report@2026.txt", "trailing@"] {
            std::fs::write(wc.join(name), "original\n").unwrap();
            runtime
                .block_on(super::add(wc.to_str().unwrap(), &[name.into()]))
                .unwrap();
            runtime
                .block_on(commit(
                    wc.to_str().unwrap(),
                    "at filename",
                    Some(&[name.into()]),
                ))
                .unwrap();
            let lines = runtime
                .block_on(super::blame(wc.to_str().unwrap(), name))
                .unwrap();
            assert_eq!(lines.len(), 1);
            let revision = run(&[
                "info",
                "--show-item",
                "last-changed-revision",
                "--",
                &format!("{name}@"),
            ])
            .trim()
            .parse()
            .unwrap();
            let history = runtime
                .block_on(super::file_log(wc.to_str().unwrap(), name, Some(21), None))
                .unwrap();
            assert_eq!(history.len(), 1, "file history must exclude other files");
            assert_eq!(history[0].revision, revision);
            assert_eq!(history[0].message, "at filename");
            let cursor_history = runtime
                .block_on(super::file_log(
                    wc.to_str().unwrap(),
                    name,
                    Some(21),
                    Some(revision),
                ))
                .unwrap();
            assert_eq!(cursor_history.len(), 1);
            assert_eq!(cursor_history[0].revision, revision);
            let historical_diff = runtime
                .block_on(super::diff(
                    wc.to_str().unwrap(),
                    name,
                    Some(revision),
                    None,
                ))
                .unwrap();
            assert!(historical_diff.diff.contains("+original"));
            std::fs::write(wc.join(name), "modified\n").unwrap();
            let diff = runtime
                .block_on(super::diff(wc.to_str().unwrap(), name, None, None))
                .unwrap();
            assert!(diff.diff.contains("+modified"));
            runtime
                .block_on(super::revert(wc.to_str().unwrap(), &[name.into()]))
                .unwrap();
            assert_eq!(
                std::fs::read_to_string(wc.join(name)).unwrap(),
                "original\n"
            );
            runtime
                .block_on(super::delete(wc.to_str().unwrap(), &[name.into()]))
                .unwrap();
            runtime
                .block_on(commit(
                    wc.to_str().unwrap(),
                    "delete at filename",
                    Some(&[name.into()]),
                ))
                .unwrap();
        }
        assert_eq!(
            std::fs::read_to_string(wc.join("trailing")).unwrap(),
            "keep\n"
        );
        std::fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn diff_builds_working_copy_arguments() {
        assert_eq!(
            build_diff_args("src/main.rs", None, None).unwrap(),
            ["diff", "--", "src/main.rs"]
        );
    }

    #[test]
    fn diff_builds_revision_range_arguments() {
        assert_eq!(
            build_diff_args("src/main.rs", Some(10), Some(12)).unwrap(),
            ["diff", "-r", "10:12", "--", "src/main.rs"]
        );
    }

    #[test]
    fn diff_builds_change_arguments() {
        assert_eq!(
            build_diff_args("https://example.test/repo/file@12", Some(12), None).unwrap(),
            [
                "diff",
                "-c",
                "12",
                "--",
                "https://example.test/repo/file@12"
            ]
        );
    }

    #[test]
    fn diff_rejects_new_revision_without_old_revision() {
        assert!(matches!(
            build_diff_args("src/main.rs", None, Some(12)),
            Err(SvnError::InvalidArguments(_))
        ));
    }

    #[test]
    fn diff_escapes_peg_revision_marker_in_local_path() {
        assert_eq!(
            build_diff_args("src/name@domain.txt", None, None).unwrap(),
            ["diff", "--", "src/name@domain.txt"]
        );
        assert_eq!(
            build_diff_args("src/name@domain.txt@", Some(1), None).unwrap(),
            ["diff", "-c", "1", "--", "src/name@domain.txt@@"]
        );
        assert_eq!(
            normalize_svn_target("src/name@domain.txt"),
            "src/name@domain.txt@"
        );
        assert_eq!(
            normalize_svn_target("src/name@domain.txt@"),
            "src/name@domain.txt@@"
        );
    }

    #[test]
    fn diff_keeps_url_peg_revision() {
        assert_eq!(
            normalize_svn_target("https://example.test/repo/file@12"),
            "https://example.test/repo/file@12"
        );
    }

    #[test]
    fn normalizes_svn_paths_to_forward_slashes() {
        assert_eq!(normalize_svn_path("src\\main.rs"), "src/main.rs");
    }

    #[test]
    fn canonical_windows_paths_use_svn_syntax_and_keep_literal_at_signs() {
        assert_eq!(
            normalize_svn_target(r"\\?\C:\work\file@测试.txt"),
            "C:/work/file@测试.txt@"
        );
        assert_eq!(
            normalize_svn_target(r"\\?\UNC\server\share\folder"),
            "//server/share/folder"
        );
        assert_eq!(
            normalize_svn_path(r"\\?\C:\work\file@测试.txt"),
            "C:/work/file@测试.txt"
        );
    }

    #[test]
    fn keeps_relative_diff_target_normalized() {
        assert_eq!(
            super::normalize_workspace_diff_file(".", "src\\main.rs").unwrap(),
            "src/main.rs"
        );
    }

    #[test]
    fn unversioned_file_diff_is_rendered_as_added_file() {
        let diff = build_unversioned_file_diff("src/new.txt", "hello\nworld\n");

        assert!(diff.contains("Index: src/new.txt\n"));
        assert!(diff.contains("--- src/new.txt\t(nonexistent)\n"));
        assert!(diff.contains("+++ src/new.txt\t(working copy)\n"));
        assert!(diff.contains("@@ -0,0 +1,2 @@\n"));
        assert!(diff.contains("+hello\n+world\n"));
    }

    #[test]
    fn deleted_file_diff_is_rendered_as_removal() {
        let diff = build_deleted_file_diff("src/gone.txt", "hello\nworld\n", 7);

        assert!(diff.contains("Index: src/gone.txt\n"));
        assert!(diff.contains("--- src/gone.txt\t(revision 7)\n"));
        assert!(diff.contains("+++ src/gone.txt\t(nonexistent)\n"));
        assert!(diff.contains("@@ -1,2 +0,0 @@\n"));
        assert!(diff.contains("-hello\n-world\n"));

        let without_newline = build_deleted_file_diff("gone.txt", "only", 0);
        assert!(without_newline.contains("--- gone.txt\t(revision BASE)\n"));
        assert!(without_newline.contains("-only\n\\ No newline at end of file\n"));
    }

    #[test]
    fn display_diff_forces_text_for_binary_marked_utf8_and_gbk_files() {
        use std::process::Command;
        for executable in ["svn", "svnadmin"] {
            if Command::new(executable).arg("--version").output().is_err() {
                eprintln!("Skipping forced-text diff test: {executable} is unavailable");
                return;
            }
        }
        let directory = std::env::temp_dir().join(format!(
            "gpuisvn-forced-text-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let repository = directory.join("repository");
        let wc = directory.join("wc");
        let output = Command::new("svnadmin")
            .arg("create")
            .arg(&repository)
            .output()
            .unwrap();
        assert!(output.status.success());
        let url = format!(
            "file:///{}",
            repository
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        let run = |args: &[&str]| {
            let output = Command::new("svn")
                .args(args)
                .current_dir(&wc)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        let checkout = Command::new("svn")
            .args(["checkout", &url, wc.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(checkout.status.success());
        // `svn add` tags non-ASCII text files as application/octet-stream, so
        // both files below need the forced-text retry to show their diff.
        std::fs::write(wc.join("中文.txt"), "初稿\n").unwrap();
        std::fs::write(
            wc.join("gbk.txt"),
            [0xD6, 0xD0, 0xCE, 0xC4, 0xC4, 0xDA, 0xC8, 0xDD, b'\n'],
        )
        .unwrap();
        std::fs::write(wc.join("blob.bin"), b"\x00\x01\x02base").unwrap();
        // A GBK file larger than the old 4 MiB gate: the file is big but the
        // diff is small, so it must still be shown.
        let gbk_line = [0xD6, 0xD0, 0xCE, 0xC4, 0xC4, 0xDA, 0xC8, 0xDD, b'\n'];
        let mut large_gbk = Vec::with_capacity(4 * 1024 * 1024 + gbk_line.len());
        while large_gbk.len() <= 4 * 1024 * 1024 {
            large_gbk.extend_from_slice(&gbk_line);
        }
        std::fs::write(wc.join("big-gbk.txt"), &large_gbk).unwrap();
        run(&["add", "中文.txt", "gbk.txt", "blob.bin", "big-gbk.txt"]);
        run(&["commit", "-m", "fixture"]);
        std::fs::write(wc.join("中文.txt"), "定稿\n").unwrap();
        std::fs::write(
            wc.join("gbk.txt"),
            [0xD0, 0xC2, 0xD4, 0xF6, 0xD6, 0xD0, 0xCE, 0xC4, b'\n'],
        )
        .unwrap();
        std::fs::write(wc.join("blob.bin"), b"\x00\x01\x02changed").unwrap();
        let mut changed_gbk = Vec::with_capacity(large_gbk.len());
        changed_gbk.extend_from_slice(&[0xD0, 0xC2, 0xD4, 0xF6, 0xD6, 0xD0, 0xCE, 0xC4, b'\n']);
        changed_gbk.extend_from_slice(&large_gbk[gbk_line.len()..]);
        std::fs::write(wc.join("big-gbk.txt"), &changed_gbk).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let workspace = wc.to_str().unwrap();
            for (file, expected) in [("中文.txt", "+定稿"), ("gbk.txt", "+新增中文")] {
                let plain = super::diff(workspace, file, None, None).await.unwrap();
                assert!(
                    plain.diff.contains(BINARY_TYPE_MARKER),
                    "{file}: {}",
                    plain.diff
                );
                let shown = super::diff_for_display(workspace, file, None, None)
                    .await
                    .unwrap();
                assert!(shown.diff.contains(expected), "{file}: {}", shown.diff);
                assert!(!shown.diff.contains(BINARY_TYPE_MARKER), "{file}");
            }
            // A real binary keeps the placeholder instead of rendering bytes.
            let blob = super::diff_for_display(workspace, "blob.bin", None, None)
                .await
                .unwrap();
            assert!(blob.diff.contains(BINARY_TYPE_MARKER), "{}", blob.diff);

            // 4+ MiB GBK file with a one-line change: no longer blocked by the
            // file-size gate, and the forced output is small enough to render.
            let large_plain = super::diff(workspace, "big-gbk.txt", None, None)
                .await
                .unwrap();
            assert!(large_plain.diff.contains(BINARY_TYPE_MARKER));
            let large_shown = super::diff_for_display(workspace, "big-gbk.txt", None, None)
                .await
                .unwrap();
            assert!(
                large_shown.diff.contains("+新增中文"),
                "{}",
                large_shown.diff
            );
            assert!(!large_shown.diff.contains(BINARY_TYPE_MARKER));

            // Revision diffs take the same path: stored size first, then the
            // decoded forced output decides whether it really is text.
            run(&["commit", "-m", "update"]);
            let historical = super::diff_for_display(workspace, "^/gbk.txt", Some(2), None)
                .await
                .unwrap();
            assert!(historical.diff.contains("+新增中文"), "{}", historical.diff);
            let historical_blob = super::diff_for_display(workspace, "^/blob.bin", Some(2), None)
                .await
                .unwrap();
            assert!(
                historical_blob.diff.contains(BINARY_TYPE_MARKER),
                "{}",
                historical_blob.diff
            );
        });
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn cat_reads_base_and_numbered_revisions() {
        use std::process::Command;
        for executable in ["svn", "svnadmin"] {
            if Command::new(executable).arg("--version").output().is_err() {
                eprintln!("Skipping cat test: {executable} is unavailable");
                return;
            }
        }
        let directory = std::env::temp_dir().join(format!(
            "gpuisvn-cat-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let repository = directory.join("repository");
        let wc = directory.join("wc");
        let output = Command::new("svnadmin")
            .arg("create")
            .arg(&repository)
            .output()
            .unwrap();
        assert!(output.status.success());
        let url = format!(
            "file:///{}",
            repository
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        let checkout = Command::new("svn")
            .args(["checkout", &url, wc.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(checkout.status.success());
        std::fs::write(wc.join("a.txt"), "rev1\n").unwrap();
        let run = |args: &[&str]| {
            let output = Command::new("svn")
                .args(args)
                .current_dir(&wc)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run(&["add", "a.txt"]);
        run(&["commit", "-m", "r1"]);
        std::fs::write(wc.join("a.txt"), "modified\n").unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let workspace = wc.to_str().unwrap();
            assert_eq!(
                super::cat(workspace, "a.txt", "BASE").await.unwrap(),
                "rev1\n"
            );
            assert_eq!(super::cat(workspace, "a.txt", "1").await.unwrap(), "rev1\n");
            assert_eq!(
                super::cat(workspace, "^/a.txt", "1").await.unwrap(),
                "rev1\n"
            );
            // 修订号必须校验，不能把任意字符串透传给 svn。
            assert!(super::cat(workspace, "a.txt", "BASE; rm -rf /")
                .await
                .is_err());
        });
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn working_diff_reads_unversioned_files_inside_unversioned_directories() {
        use std::process::Command;
        let directory = std::env::temp_dir().join(format!(
            "gpuisvn-unversioned-diff-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        let repository = directory.join("repository");
        let wc = directory.join("wc");
        let output = Command::new("svnadmin")
            .arg("create")
            .arg(&repository)
            .output()
            .expect("svnadmin is required for this integration test");
        assert!(output.status.success());
        let url = format!(
            "file:///{}",
            repository
                .to_string_lossy()
                .replace('\\', "/")
                .trim_start_matches('/')
        );
        let run = |args: &[&str]| {
            let output = Command::new("svn").args(args).output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        };
        run(&["checkout", &url, wc.to_str().unwrap()]);
        let tracked = wc.join("tracked.txt");
        std::fs::write(&tracked, "base\n").unwrap();
        run(&["add", tracked.to_str().unwrap()]);
        run(&["commit", wc.to_str().unwrap(), "-m", "initial"]);
        let at_file = wc.join("at@file.txt");
        std::fs::write(&at_file, "at base\n").unwrap();
        run(&["add", &format!("{}@", at_file.to_str().unwrap())]);
        run(&["commit", wc.to_str().unwrap(), "-m", "at"]);
        std::fs::create_dir_all(wc.join("new@dir/nested")).unwrap();
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let workspace = wc.to_str().unwrap();
            for file in ["new.txt", "new@dir/nested/新文件.txt"] {
                std::fs::write(wc.join(file), "hello\n完整内容\n").unwrap();
                let result = super::diff(workspace, file, None, None).await.unwrap();
                assert!(
                    result.diff.contains("+hello\n+完整内容\n"),
                    "{}",
                    result.diff
                );
                assert!(result.diff.contains("@@ -0,0 +1,2 @@"));
                let preview = crate::svn::file_preview(workspace, file, None, None)
                    .await
                    .unwrap();
                assert_eq!(preview.preview_kind, "text");
                assert_eq!(preview.result.diff, result.diff);
            }
            assert!(super::diff(workspace, "tracked.txt", None, None)
                .await
                .unwrap()
                .diff
                .is_empty());
            let directory_diff = super::diff(workspace, "new@dir", None, None).await.unwrap();
            assert!(
                directory_diff.diff.contains("未纳管目录：new@dir"),
                "{}",
                directory_diff.diff
            );
            assert!(
                directory_diff.diff.contains("  nested/\n"),
                "{}",
                directory_diff.diff
            );
            assert!(
                directory_diff.diff.contains("  nested/新文件.txt\n"),
                "{}",
                directory_diff.diff
            );
            std::fs::write(&tracked, "changed\n").unwrap();
            let changed = super::diff(workspace, "tracked.txt", None, None)
                .await
                .unwrap();
            assert!(changed.diff.contains("-base\n+changed\n"));
            let historical = super::diff(workspace, "tracked.txt", Some(1), Some(1))
                .await
                .unwrap();
            assert!(historical.diff.is_empty());
            // A vanished path is missing (`!`), not deleted (`D`): `svn diff`
            // is empty, so the diff must come from BASE content.
            std::fs::remove_file(&tracked).unwrap();
            let missing = super::diff(workspace, "tracked.txt", None, None)
                .await
                .unwrap();
            assert!(
                missing.diff.contains("--- tracked.txt\t(revision 1)\n"),
                "{}",
                missing.diff
            );
            assert!(missing.diff.contains("+++ tracked.txt\t(nonexistent)\n"));
            assert!(missing.diff.contains("-base\n"), "{}", missing.diff);
            let preview = crate::svn::file_preview(workspace, "tracked.txt", None, None)
                .await
                .unwrap();
            assert_eq!(preview.preview_kind, "text");
            assert_eq!(preview.result.diff, missing.diff);
            // Literal `@` must survive peg-revision escaping on every command.
            std::fs::remove_file(wc.join("at@file.txt")).unwrap();
            let at_diff = super::diff(workspace, "at@file.txt", None, None)
                .await
                .unwrap();
            assert!(
                at_diff.diff.contains("Index: at@file.txt\n"),
                "{}",
                at_diff.diff
            );
            assert!(at_diff.diff.contains("-at base\n"), "{}", at_diff.diff);
        });
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn log_keyword_does_not_match_changed_path_or_action_label() {
        let entry = SvnLogEntry {
            revision: 8,
            author: "mark_chen".to_string(),
            date: "2026-06-26T00:00:00Z".to_string(),
            message: "seed".to_string(),
            changed_paths: vec![SvnLogPath {
                path: "/trunk/add-file.txt".to_string(),
                action: "A".to_string(),
                directory: false,
                copy_from_path: None,
                copy_from_rev: None,
            }],
        };

        assert!(!log_entry_matches(&entry, Some("add"), None));
        assert!(!log_entry_matches(&entry, Some("新增"), None));
        assert!(!log_entry_matches(&entry, Some("mark"), None));
    }

    #[test]
    fn log_date_range_scans_newest_first_and_includes_end_day() {
        let args = build_log_args(None, None, None, Some("2026-06-01"), Some("2026-06-26"));
        assert_eq!(args[4], "{2026-06-26T23:59:59.999999}:{2026-06-01}");
        let next = build_log_args(
            Some(50),
            Some(99),
            None,
            Some("2026-06-01"),
            Some("2026-06-26"),
        );
        assert_eq!(next[6], "99:{2026-06-01}");
        let end_only = build_log_args(None, None, None, None, Some("2026-06-26"));
        assert_eq!(end_only[4], "{2026-06-26T23:59:59.999999}:1");
    }

    #[test]
    fn log_date_filter_excludes_revision_before_start_day() {
        let entry = SvnLogEntry {
            revision: 8,
            author: "author".to_string(),
            date: "2026-06-25T12:00:00Z".to_string(),
            message: "earlier".to_string(),
            changed_paths: Vec::new(),
        };
        assert!(!log_entry_matches_dates(&entry, Some("2026-06-26"), None));
        assert!(log_entry_matches_dates(&entry, None, Some("2026-06-26")));
    }

    #[test]
    fn log_keyword_matches_commit_message() {
        let entry = SvnLogEntry {
            revision: 4,
            author: "mark_chen".to_string(),
            date: "2026-04-12T00:00:00Z".to_string(),
            message: "conf: add api key".to_string(),
            changed_paths: Vec::new(),
        };

        assert!(log_entry_matches(&entry, Some("add"), None));
    }

    #[test]
    fn log_author_filter_matches_exact_author_case_insensitively() {
        let entry = SvnLogEntry {
            revision: 8,
            author: "mark_chen".to_string(),
            date: "2026-06-26T00:00:00Z".to_string(),
            message: "seed".to_string(),
            changed_paths: Vec::new(),
        };

        assert!(log_entry_matches(&entry, None, Some("MARK_CHEN")));
        assert!(!log_entry_matches(&entry, None, Some("other")));
    }

    #[test]
    fn filtered_log_discards_duplicate_revisions() {
        let entry = SvnLogEntry {
            revision: 8,
            author: "mark_chen".to_string(),
            date: "2026-06-26T00:00:00Z".to_string(),
            message: "seed".to_string(),
            changed_paths: Vec::new(),
        };
        let batch = vec![entry.clone(), entry];
        let mut matches = Vec::new();
        let mut seen_revisions = HashSet::new();

        let reached_limit = append_unique_log_matches(
            &mut matches,
            &mut seen_revisions,
            &batch,
            None,
            Some("mark_chen"),
            None,
        );

        assert!(!reached_limit);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].revision, 8);
    }
}
