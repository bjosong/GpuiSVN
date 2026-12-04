//! Filesystem operations on unversioned working-copy nodes.
//!
//! These helpers back the "stash unversioned files" flow and unversioned
//! deletion. They live in the core crate so every shell shares the same
//! workspace-boundary and symlink guarantees.

use base64::{engine::general_purpose::STANDARD as BASE64_STANDARD, Engine as _};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

use crate::resolve_workspace_child;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StashUnversionedEntry {
    pub path: String,
    pub kind: String,
    pub content_base64: Option<String>,
}

// Entries are persisted by the frontend. Keep enough headroom for base64
// expansion, existing patches, and storage-engine bookkeeping.
pub const MAX_UNVERSIONED_STASH_BYTES: u64 = 2 * 1024 * 1024;

/// Captures the given unversioned paths (files, directories and empty
/// directories) as base64 entries. The whole capture is capped at
/// [`MAX_UNVERSIONED_STASH_BYTES`].
pub async fn read_unversioned_files(
    workspace_path: &str,
    files: &[String],
) -> Result<Vec<StashUnversionedEntry>, String> {
    let workspace =
        fs::canonicalize(workspace_path).map_err(|e| format!("invalid workspace path: {e}"))?;
    let statuses = super::status(workspace_path)
        .await
        .map_err(|e| e.to_string())?;
    let unversioned: std::collections::HashSet<String> = statuses
        .into_iter()
        .filter(|status| status.status_code == "unversioned")
        .map(|status| status.path.replace('\\', "/"))
        .collect();
    let mut entries = Vec::new();
    let mut total_bytes = 0;
    for file in files {
        let normalized = file.replace('\\', "/");
        if !unversioned.contains(&normalized) {
            return Err(format!("path is not unversioned: {file}"));
        }
        let target = resolve_workspace_child(&workspace, file)?;
        if fs::symlink_metadata(&target)
            .map_err(|e| e.to_string())?
            .file_type()
            .is_symlink()
        {
            return Err(format!("symbolic links are not supported: {file}"));
        }
        let canonical = fs::canonicalize(&target).map_err(|e| e.to_string())?;
        if !canonical.starts_with(&workspace) {
            return Err(format!("refusing to read outside workspace: {file}"));
        }
        collect_unversioned_entry(&workspace, &canonical, &mut entries, &mut total_bytes)?;
    }
    Ok(entries)
}

/// Restores captured entries. Existing paths are never overwritten; `dry_run`
/// performs the full validation without touching the filesystem.
pub fn restore_unversioned_files(
    workspace_path: &str,
    files: &[StashUnversionedEntry],
    dry_run: bool,
) -> Result<(), String> {
    let workspace =
        fs::canonicalize(workspace_path).map_err(|e| format!("invalid workspace path: {e}"))?;
    if files.is_empty() {
        return Ok(());
    }

    let mut resolved = Vec::with_capacity(files.len());
    for entry in files {
        if entry.kind != "file" && entry.kind != "directory" {
            return Err(format!("invalid stored entry kind: {}", entry.kind));
        }
        if entry.kind == "file" && entry.content_base64.is_none() {
            return Err(format!("stored file has no content: {}", entry.path));
        }
        let target = resolve_workspace_child(&workspace, &entry.path)?;
        validate_restore_target(&workspace, &target)?;
        if target.exists() {
            return Err(format!(
                "cannot restore because the path already exists: {}",
                entry.path
            ));
        }
        resolved.push((entry, target));
    }
    if dry_run {
        return Ok(());
    }

    resolved.sort_by_key(|(_, target)| target.components().count());
    for (entry, target) in resolved {
        if entry.kind == "directory" {
            fs::create_dir_all(&target)
                .map_err(|e| format!("failed to restore directory '{}': {e}", entry.path))?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            }
            let encoded = entry.content_base64.as_deref().unwrap_or_default();
            let content = BASE64_STANDARD
                .decode(encoded)
                .map_err(|e| format!("invalid stored content for '{}': {e}", entry.path))?;
            fs::write(&target, content)
                .map_err(|e| format!("failed to restore file '{}': {e}", entry.path))?;
        }
    }
    Ok(())
}

/// Deletes the selected unversioned paths and returns them in input order.
///
/// The parent directory is validated without following the selected link, so
/// dangling links and links pointing outside the working copy can be removed
/// while nothing outside the workspace is ever touched.
pub fn delete_unversioned_files(
    workspace_path: &str,
    files: &[String],
) -> Result<Vec<String>, String> {
    let workspace =
        fs::canonicalize(workspace_path).map_err(|e| format!("invalid workspace path: {e}"))?;
    let mut removed = Vec::new();

    for file in files {
        let target = resolve_workspace_child(&workspace, file)?;
        let parent = fs::canonicalize(target.parent().ok_or("invalid delete path")?)
            .map_err(|e| format!("failed to resolve parent for '{file}': {e}"))?;
        if !parent.starts_with(&workspace) || target == workspace {
            return Err(format!("refusing to delete outside workspace: {file}"));
        }
        let metadata = fs::symlink_metadata(&target)
            .map_err(|e| format!("failed to inspect file '{file}': {e}"))?;
        if metadata.file_type().is_symlink() {
            // Windows directory links must be removed with remove_dir.
            #[cfg(windows)]
            let result = {
                use std::os::windows::fs::FileTypeExt;
                if metadata.file_type().is_symlink_dir() {
                    fs::remove_dir(&target)
                } else {
                    fs::remove_file(&target)
                }
            };
            #[cfg(not(windows))]
            let result = fs::remove_file(&target);
            result.map_err(|e| format!("failed to delete link '{file}': {e}"))?;
            removed.push(file.clone());
            continue;
        }

        let canonical_target = fs::canonicalize(&target)
            .map_err(|e| format!("failed to resolve file path '{file}': {e}"))?;
        if !canonical_target.starts_with(&workspace) {
            return Err(format!("refusing to delete outside workspace: {file}"));
        }

        if canonical_target.is_dir() {
            fs::remove_dir_all(&canonical_target)
                .map_err(|e| format!("failed to delete directory '{file}': {e}"))?;
        } else {
            fs::remove_file(&canonical_target)
                .map_err(|e| format!("failed to delete file '{file}': {e}"))?;
        }
        removed.push(file.clone());
    }

    Ok(removed)
}

fn collect_unversioned_entry(
    workspace: &Path,
    target: &Path,
    entries: &mut Vec<StashUnversionedEntry>,
    total_bytes: &mut u64,
) -> Result<(), String> {
    let metadata = fs::symlink_metadata(target).map_err(|e| e.to_string())?;
    if metadata.file_type().is_symlink() {
        return Err(format!(
            "symbolic links are not supported: {}",
            target.display()
        ));
    }
    let relative = target.strip_prefix(workspace).map_err(|e| e.to_string())?;
    let path = relative.to_string_lossy().replace('\\', "/");
    if metadata.is_dir() {
        entries.push(StashUnversionedEntry {
            path,
            kind: "directory".to_string(),
            content_base64: None,
        });
        let mut children = fs::read_dir(target)
            .map_err(|e| e.to_string())?
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| e.to_string())?;
        children.sort_by_key(|entry| entry.file_name());
        for child in children {
            collect_unversioned_entry(workspace, &child.path(), entries, total_bytes)?;
        }
    } else {
        *total_bytes = total_bytes.saturating_add(metadata.len());
        if *total_bytes > MAX_UNVERSIONED_STASH_BYTES {
            return Err("unversioned files exceed the 2 MB stash limit".to_string());
        }
        let content = fs::read(target).map_err(|e| e.to_string())?;
        entries.push(StashUnversionedEntry {
            path,
            kind: "file".to_string(),
            content_base64: Some(BASE64_STANDARD.encode(content)),
        });
    }
    Ok(())
}

fn validate_restore_target(workspace: &Path, target: &Path) -> Result<(), String> {
    let mut existing_parent = target
        .parent()
        .ok_or_else(|| "invalid restore path".to_string())?;
    while !existing_parent.exists() {
        existing_parent = existing_parent
            .parent()
            .ok_or_else(|| "invalid restore path".to_string())?;
    }
    let canonical_parent = fs::canonicalize(existing_parent).map_err(|e| e.to_string())?;
    if !canonical_parent.starts_with(workspace) {
        return Err(format!(
            "refusing to restore outside workspace: {}",
            target.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod unversioned_stash_tests {
    use super::{collect_unversioned_entry, restore_unversioned_files};
    use std::fs;

    #[test]
    fn captures_and_restores_binary_files_and_empty_directories() {
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-unversioned-stash-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let source = root.join("new-dir");
        fs::create_dir_all(source.join("empty")).unwrap();
        fs::write(source.join("binary.dat"), [0, 1, 127, 255]).unwrap();

        let workspace = fs::canonicalize(&root).unwrap();
        let canonical_source = fs::canonicalize(&source).unwrap();
        let mut entries = Vec::new();
        let mut total_bytes = 0;
        collect_unversioned_entry(
            &workspace,
            &canonical_source,
            &mut entries,
            &mut total_bytes,
        )
        .unwrap();
        assert_eq!(total_bytes, 4);
        assert!(entries.iter().any(|entry| entry.path == "new-dir/empty"));

        fs::remove_dir_all(&source).unwrap();
        restore_unversioned_files(root.to_string_lossy().as_ref(), &entries, true).unwrap();
        assert!(!source.exists());
        restore_unversioned_files(root.to_string_lossy().as_ref(), &entries, false).unwrap();
        assert_eq!(
            fs::read(source.join("binary.dat")).unwrap(),
            [0, 1, 127, 255]
        );
        assert!(source.join("empty").is_dir());
        assert!(
            restore_unversioned_files(root.to_string_lossy().as_ref(), &entries, true).is_err()
        );
        fs::remove_dir_all(&root).unwrap();
    }
}

#[cfg(test)]
#[cfg(unix)]
mod delete_link_tests {
    use super::delete_unversioned_files;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn deletes_only_selected_links_and_rejects_paths_through_outside_parents() {
        let root = std::env::temp_dir().join(format!(
            "gpuisvn-delete-links-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(root.join("wc/important-dir")).unwrap();
        fs::write(root.join("wc/important.txt"), "unsaved work").unwrap();
        fs::write(root.join("wc/important-dir/keep.txt"), "keep").unwrap();
        fs::write(root.join("outside.txt"), "outside").unwrap();
        let wc = root.join("wc");
        for (name, destination) in [
            ("file-link", "important.txt"),
            ("dir-link", "important-dir"),
            ("root-link", "."),
            ("dangling-link", "missing"),
            ("outside-link", "../outside.txt"),
        ] {
            symlink(destination, wc.join(name)).unwrap();
        }
        symlink("..", wc.join("outside-parent")).unwrap();
        let path = wc.to_string_lossy().into_owned();
        for name in [
            "file-link",
            "dir-link",
            "root-link",
            "dangling-link",
            "outside-link",
        ] {
            delete_unversioned_files(&path, &[name.to_string()]).unwrap();
            assert!(fs::symlink_metadata(wc.join(name)).is_err());
        }
        assert!(delete_unversioned_files(&path, &["outside-parent/outside.txt".into()]).is_err());
        for name in ["", ".", "../outside.txt"] {
            assert!(delete_unversioned_files(&path, &[name.to_string()]).is_err());
        }
        assert_eq!(
            fs::read_to_string(wc.join("important.txt")).unwrap(),
            "unsaved work"
        );
        assert_eq!(
            fs::read_to_string(wc.join("important-dir/keep.txt")).unwrap(),
            "keep"
        );
        assert_eq!(
            fs::read_to_string(root.join("outside.txt")).unwrap(),
            "outside"
        );
        fs::remove_dir_all(root).unwrap();
    }
}
