use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

/// Persistent application settings for the GPUI desktop client.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub recent_workspaces: Vec<String>,
    pub last_workspace: Option<String>,
    /// 工作副本的自定义显示名（路径 -> 名称），仅影响本机展示，空表示沿用目录名。
    pub workspace_names: HashMap<String, String>,
    /// 侧边栏分组，按数组顺序自上而下展示；分组为单层。
    pub sidebar_groups: Vec<SidebarGroup>,
    /// 工作副本所属分组名（路径 -> 分组名），未记录即视为未分组。
    pub workspace_group: HashMap<String, String>,
    pub theme: String,
    pub language: String,
    pub svn_executable: String,
    pub filter_rules: String,
    pub sidebar_width: f32,
    pub security_exceptions: Vec<SecurityException>,
    pub log_page_size: usize,
    /// 打开文件时使用的编辑器：`system`、`vscode`、`cursor`、`sublime` 或 `custom`。
    pub editor_preset: String,
    /// `custom` 预设使用的命令，例如 `code --reuse-window`。
    pub editor_command: String,
    /// `off`、`auto` 或 `manual`。
    pub proxy_mode: String,
    pub proxy_host: String,
    pub proxy_port: String,
    pub proxy_username: String,
    pub proxy_exceptions: String,
    /// 外部比对工具：`none`、`beyond-compare`、`kdiff3`、`meld`、`winmerge`、`p4merge` 或 `custom`。
    pub diff_tool_preset: String,
    /// `custom` 预设使用的外部比对程序完整路径。
    pub diff_tool_path: String,
    /// 实验性功能总开关：目前控制用 gpui-component 的 Diff 组件渲染差异视图。
    pub experimental_features: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SecurityException {
    pub server: String,
    #[serde(default)]
    pub legacy_tls: bool,
    #[serde(default)]
    pub trust_certificate: bool,
}

/// 侧边栏的一个工作副本分组；折叠状态只在本机记忆。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SidebarGroup {
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            recent_workspaces: Vec::new(),
            last_workspace: None,
            workspace_names: HashMap::new(),
            sidebar_groups: Vec::new(),
            workspace_group: HashMap::new(),
            theme: "auto".into(),
            language: "zh-CN".into(),
            svn_executable: String::new(),
            filter_rules: String::new(),
            sidebar_width: 248.0,
            security_exceptions: Vec::new(),
            log_page_size: crate::app::DEFAULT_LOG_PAGE_SIZE,
            editor_preset: "system".into(),
            editor_command: String::new(),
            proxy_mode: "auto".into(),
            proxy_host: String::new(),
            proxy_port: String::new(),
            proxy_username: String::new(),
            proxy_exceptions: String::new(),
            diff_tool_preset: "none".into(),
            diff_tool_path: String::new(),
            experimental_features: false,
        }
    }
}

impl Config {
    pub fn remember_security_exception(&mut self, server: &str, legacy_tls: bool, trust: bool) {
        self.security_exceptions
            .retain(|exception| exception.server != server);
        if legacy_tls || trust {
            self.security_exceptions.push(SecurityException {
                server: server.to_string(),
                legacy_tls,
                trust_certificate: trust,
            });
        }
        self.save();
    }
}

pub fn app_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("GPUISVN_DATA_DIR") {
        return PathBuf::from(dir);
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join("Library/Application Support/GpuiSVN")
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
        PathBuf::from(base).join("GpuiSVN")
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let base = std::env::var("XDG_CONFIG_HOME")
            .or_else(|_| std::env::var("HOME").map(|home| format!("{home}/.config")))
            .unwrap_or_else(|_| ".".into());
        PathBuf::from(base).join("GpuiSVN")
    }
}

impl Config {
    fn path() -> PathBuf {
        app_data_dir().join("gpui-config.json")
    }

    pub fn load() -> Self {
        fs::read_to_string(Self::path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let _ = fs::create_dir_all(app_data_dir());
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(Self::path(), text);
        }
    }

    pub fn remember_workspace(&mut self, path: &str) {
        if !self.recent_workspaces.iter().any(|item| item == path) {
            self.recent_workspaces.push(path.to_string());
        }
        self.last_workspace = Some(path.to_string());
        self.save();
    }

    /// 展示名：用户填过就用用户的，否则回退到目录名。
    pub fn display_name(&self, path: &str) -> String {
        self.workspace_names
            .get(path)
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| crate::model::workspace_name(path))
    }

    pub fn group_of(&self, path: &str) -> &str {
        self.workspace_group
            .get(path)
            .map(String::as_str)
            .unwrap_or("")
    }

    /// 新建分组；名称为空或重名时返回 false，由界面提示。
    pub fn create_group(&mut self, name: &str) -> bool {
        let name = name.trim();
        if name.is_empty() || self.sidebar_groups.iter().any(|g| g.name == name) {
            return false;
        }
        self.sidebar_groups.push(SidebarGroup {
            name: name.to_string(),
            collapsed: false,
        });
        true
    }

    /// 重命名分组，同步改写所有成员的归属；与既有分组撞名时失败。
    pub fn rename_group(&mut self, old: &str, new: &str) -> bool {
        let new = new.trim();
        if new.is_empty() || self.sidebar_groups.iter().any(|g| g.name == new) {
            return false;
        }
        let Some(group) = self.sidebar_groups.iter_mut().find(|g| g.name == old) else {
            return false;
        };
        group.name = new.to_string();
        for value in self.workspace_group.values_mut() {
            if value == old {
                *value = new.to_string();
            }
        }
        true
    }

    /// 删除分组：成员退回未分组，本地文件与工作副本列表都不动。
    pub fn delete_group(&mut self, name: &str) {
        self.sidebar_groups.retain(|group| group.name != name);
        self.workspace_group.retain(|_, group| group != name);
    }

    /// 记忆分组的折叠状态。
    pub fn set_group_collapsed(&mut self, name: &str, collapsed: bool) {
        if let Some(group) = self.sidebar_groups.iter_mut().find(|g| g.name == name) {
            group.collapsed = collapsed;
        }
    }

    /// 把分组在侧边栏里上移/下移一位。
    pub fn move_group(&mut self, name: &str, offset: isize) {
        let Some(index) = self
            .sidebar_groups
            .iter()
            .position(|group| group.name == name)
        else {
            return;
        };
        let target = index as isize + offset;
        if target < 0 || target >= self.sidebar_groups.len() as isize {
            return;
        }
        let group = self.sidebar_groups.remove(index);
        self.sidebar_groups.insert(target as usize, group);
    }

    /// 把工作副本移入某个分组，`group` 为空表示移到未分组。
    pub fn assign_group(&mut self, path: &str, group: &str) {
        if group.is_empty() {
            self.workspace_group.remove(path);
        } else {
            self.workspace_group
                .insert(path.to_string(), group.to_string());
        }
    }

    /// 设置显示名，传空字符串表示恢复目录名。
    pub fn set_display_name(&mut self, path: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.workspace_names.remove(path);
        } else {
            self.workspace_names
                .insert(path.to_string(), name.to_string());
        }
    }

    /// 工作副本从列表移除后，顺手清掉它的展示偏好。
    pub fn forget_workspace(&mut self, path: &str) {
        self.workspace_names.remove(path);
        self.workspace_group.remove(path);
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn display_name_falls_back_to_the_folder_name() {
        let mut cfg = Config::default();
        assert_eq!(cfg.display_name("/srv/wc/03-Build"), "03-Build");
        cfg.set_display_name("/srv/wc/03-Build", "trunk 构建");
        assert_eq!(cfg.display_name("/srv/wc/03-Build"), "trunk 构建");
        // 留空即恢复目录名。
        cfg.set_display_name("/srv/wc/03-Build", "  ");
        assert_eq!(cfg.display_name("/srv/wc/03-Build"), "03-Build");
    }

    #[test]
    fn renaming_a_group_follows_its_members() {
        let mut cfg = Config::default();
        assert!(cfg.create_group("内网"));
        // 空名与重名都建不出来。
        assert!(!cfg.create_group("  "));
        assert!(!cfg.create_group("内网"));
        cfg.assign_group("/srv/wc/a", "内网");
        assert_eq!(cfg.group_of("/srv/wc/a"), "内网");
        assert!(cfg.rename_group("内网", "intranet"));
        assert_eq!(cfg.group_of("/srv/wc/a"), "intranet");
        assert!(!cfg.rename_group("intranet", ""));
    }

    #[test]
    fn deleting_a_group_only_moves_copies_back_to_ungrouped() {
        let mut cfg = Config::default();
        cfg.create_group("内网");
        cfg.assign_group("/srv/wc/a", "内网");
        cfg.delete_group("内网");
        assert!(cfg.sidebar_groups.is_empty());
        assert_eq!(cfg.group_of("/srv/wc/a"), "");
        // 工作副本本身仍在列表里，本地文件不受影响。
        assert_eq!(cfg.recent_workspaces.len(), 0);
    }

    #[test]
    fn assigning_to_an_empty_group_clears_membership() {
        let mut cfg = Config::default();
        cfg.create_group("内网");
        cfg.assign_group("/srv/wc/a", "内网");
        cfg.assign_group("/srv/wc/a", "");
        assert_eq!(cfg.group_of("/srv/wc/a"), "");
        assert!(!cfg.workspace_group.contains_key("/srv/wc/a"));
    }

    #[test]
    fn forgetting_a_workspace_drops_its_display_preferences() {
        let mut cfg = Config::default();
        cfg.create_group("内网");
        cfg.assign_group("/srv/wc/a", "内网");
        cfg.set_display_name("/srv/wc/a", "alpha");
        cfg.forget_workspace("/srv/wc/a");
        assert_eq!(cfg.group_of("/srv/wc/a"), "");
        assert_eq!(cfg.display_name("/srv/wc/a"), "a");
    }
}
