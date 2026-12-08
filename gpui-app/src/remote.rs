use std::collections::{HashMap, HashSet};

use svn_core::svn::RemoteEntry;

/// 仓库根在浏览状态里的键。
pub const ROOT: &str = "";

/// 远端浏览树中当前可见的一行。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteRow {
    /// 相对仓库根的路径，根目录的子项即名称本身。
    pub path: String,
    pub name: String,
    pub directory: bool,
    pub depth: usize,
    pub expanded: bool,
    pub loading: bool,
}

/// 检出前的远端仓库浏览状态：按目录懒加载，键为相对仓库根的路径。
#[derive(Clone, Debug, Default)]
pub struct RemoteBrowse {
    /// 仓库根 URL，末尾不带斜杠。
    pub root: String,
    /// 已读到的子项缓存。
    pub entries: HashMap<String, Vec<RemoteEntry>>,
    /// 已展开的目录。
    pub expanded: HashSet<String>,
    /// 正在加载的目录。
    pub loading: HashSet<String>,
    /// 选中的目录路径，空串表示仓库根。
    pub selected: Option<String>,
    /// 最近一次加载失败的目录，供「重试」使用。
    pub failed: Option<String>,
    /// 最近一次加载失败的错误原文。
    pub error: Option<String>,
    /// 代次：关闭或重开浮层后，迟到的响应不得回写状态。
    pub generation: usize,
}

impl RemoteBrowse {
    /// 打开一次新的浏览会话，根目录视为正在加载。
    /// `generation` 由调用方单调递增，用于丢弃上一会话的迟到响应。
    pub fn begin(generation: usize) -> Self {
        let mut browse = RemoteBrowse::default();
        browse.generation = generation;
        browse.loading.insert(ROOT.to_string());
        browse
    }

    /// 相对路径拼成可访问的仓库 URL。
    pub fn url_for(&self, path: &str) -> String {
        if path.is_empty() {
            self.root.clone()
        } else {
            format!("{}/{}", self.root, path)
        }
    }

    /// 深度优先展开可见行：目录在前、名称其次，展开的目录紧随其子项。
    pub fn rows(&self) -> Vec<RemoteRow> {
        let mut rows = Vec::new();
        self.append_rows(ROOT, 0, &mut rows);
        rows
    }

    fn append_rows(&self, parent: &str, depth: usize, out: &mut Vec<RemoteRow>) {
        let Some(children) = self.entries.get(parent) else {
            return;
        };
        let mut ordered: Vec<&RemoteEntry> = children.iter().collect();
        ordered.sort_by(|a, b| {
            b.directory
                .cmp(&a.directory)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        for child in ordered {
            let path = join_path(parent, &child.name);
            let expanded = child.directory && self.expanded.contains(&path);
            out.push(RemoteRow {
                loading: child.directory && self.loading.contains(&path),
                name: child.name.clone(),
                directory: child.directory,
                path: path.clone(),
                depth,
                expanded,
            });
            if expanded {
                self.append_rows(&path, depth + 1, out);
            }
        }
    }
}

/// 拼接浏览路径，避免出现重复斜杠。
pub fn join_path(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.trim_matches('/').to_string()
    } else {
        format!("{}/{}", parent, name.trim_matches('/'))
    }
}

/// 从仓库根到 `path` 的每一级祖先（含 `path`，不含根）。
pub fn ancestor_paths(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    for part in path.split('/').filter(|value| !value.is_empty()) {
        if !current.is_empty() {
            current.push('/');
        }
        current.push_str(part);
        out.push(current.clone());
    }
    out
}

/// 计算 URL 相对仓库根的浏览路径；不属于该仓库时返回 `None`。
pub fn path_under_root(root: &str, url: &str) -> Option<String> {
    let root = root.trim_end_matches('/');
    let url = url.trim_end_matches('/');
    let rest = url.strip_prefix(root)?;
    if rest.is_empty() || rest.starts_with('/') {
        Some(rest.trim_matches('/').to_string())
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, directory: bool) -> RemoteEntry {
        RemoteEntry {
            name: name.to_string(),
            directory,
            revision: 7,
        }
    }

    #[test]
    fn rows_list_directories_before_files_and_follow_expansion() {
        let mut browse = RemoteBrowse::default();
        browse.root = "https://svn.example.com/repo".to_string();
        browse.entries.insert(
            ROOT.to_string(),
            vec![entry("README", false), entry("trunk", true)],
        );
        browse
            .entries
            .insert("trunk".to_string(), vec![entry("pom.xml", false)]);
        browse.expanded.insert("trunk".to_string());
        let rows = browse.rows();
        let paths: Vec<&str> = rows.iter().map(|row| row.path.as_str()).collect();
        assert_eq!(paths, vec!["trunk", "trunk/pom.xml", "README"]);
        assert_eq!(rows[1].depth, 1);
        assert!(rows[0].expanded);
    }

    #[test]
    fn collapsed_directories_hide_their_children() {
        let mut browse = RemoteBrowse::default();
        browse
            .entries
            .insert(ROOT.to_string(), vec![entry("trunk", true)]);
        browse
            .entries
            .insert("trunk".to_string(), vec![entry("src", true)]);
        assert_eq!(browse.rows().len(), 1);
    }

    #[test]
    fn urls_are_built_from_the_root() {
        let mut browse = RemoteBrowse::default();
        browse.root = "svn://host/repo".to_string();
        assert_eq!(browse.url_for(ROOT), "svn://host/repo");
        assert_eq!(browse.url_for("trunk/app"), "svn://host/repo/trunk/app");
    }

    #[test]
    fn ancestors_include_the_leaf_only_once() {
        assert_eq!(
            ancestor_paths("trunk/app/src"),
            vec!["trunk", "trunk/app", "trunk/app/src"]
        );
        assert!(ancestor_paths("").is_empty());
    }

    #[test]
    fn path_under_root_requires_the_same_repository() {
        assert_eq!(
            path_under_root("https://h/repo/", "https://h/repo/trunk/").as_deref(),
            Some("trunk")
        );
        assert_eq!(
            path_under_root("https://h/repo", "https://h/repo").as_deref(),
            Some("")
        );
        assert_eq!(
            path_under_root("https://h/repo", "https://h/other/trunk"),
            None
        );
        assert_eq!(path_under_root("https://h/repo", "https://h/repoX/y"), None);
    }
}
