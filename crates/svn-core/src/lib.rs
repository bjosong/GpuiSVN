//! Framework independent SVN integration core shared by the Tauri shell and
//! the GPUI desktop application.

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

pub mod diff_document;
pub mod git;
pub mod migrate;
pub mod svn;
mod text_encoding;

/// Resolves a workspace-relative path while rejecting absolute paths and any
/// traversal outside the workspace root.
pub fn resolve_workspace_child(workspace: &Path, file: &str) -> Result<PathBuf, String> {
    let relative = Path::new(file);
    if relative.is_absolute() {
        return Err(format!("absolute paths are not allowed: {file}"));
    }

    let mut target = workspace.to_path_buf();
    for component in relative.components() {
        match component {
            Component::Normal(part) => target.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                return Err(format!("invalid path outside workspace: {file}"));
            }
        }
    }

    Ok(target)
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SvnStatus {
    pub path: String,
    #[serde(default)]
    pub directory: bool,
    pub status: String,
    pub status_code: String,
    pub prop_status: String,
    #[serde(default)]
    pub tree_conflicted: bool,
    #[serde(default)]
    pub text_conflicted: bool,
    pub locked: bool,
    pub history: bool,
    pub switched: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SvnLogEntry {
    pub revision: u64,
    pub author: String,
    pub date: String,
    pub message: String,
    pub changed_paths: Vec<SvnLogPath>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SvnLogPath {
    pub path: String,
    pub action: String,
    /// `<path kind="dir">`：目录变更只需建目录，文件变更才导出内容。
    #[serde(default)]
    pub directory: bool,
    /// `<path action="A" copyfrom-path="/trunk/x" copyfrom-rev="3">`：复制来源。
    /// SVN 的分支/标签创建本质是一次 copy，迁移到 Git 时据此还原分支与标签。
    #[serde(default)]
    pub copy_from_path: Option<String>,
    #[serde(default)]
    pub copy_from_rev: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SvnInfo {
    pub path: String,
    pub url: String,
    pub repository_root: String,
    pub revision: u64,
    pub node_kind: String,
    pub schedule: String,
    /// `Repository UUID`：迁移功能用它按库隔离作者映射缓存。
    #[serde(default)]
    pub repository_uuid: String,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct SvnAuthUser {
    pub username: String,
    pub realm: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct DiffResult {
    pub path: String,
    pub diff: String,
    pub old_revision: u64,
    pub new_revision: u64,
}
