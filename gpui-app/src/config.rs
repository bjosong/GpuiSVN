use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

/// Persistent application settings for the GPUI desktop client.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub recent_workspaces: Vec<String>,
    pub last_workspace: Option<String>,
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

impl Default for Config {
    fn default() -> Self {
        Self {
            recent_workspaces: Vec::new(),
            last_workspace: None,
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

/// One-time migration from the pre-rename brand directory.
fn legacy_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").ok()?;
        Some(
            PathBuf::from(home)
                .join("Library/Application Support")
                .join("StoneSVN"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var("APPDATA").ok()?;
        Some(PathBuf::from(base).join("StoneSVN"))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let base = std::env::var("XDG_CONFIG_HOME").ok().or_else(|| {
            std::env::var("HOME")
                .ok()
                .map(|home| format!("{home}/.config"))
        })?;
        Some(PathBuf::from(base).join("StoneSVN"))
    }
}

pub fn migrate_legacy_data() {
    if std::env::var_os("GPUISVN_DATA_DIR").is_some() {
        return;
    }
    let target = app_data_dir();
    if target.exists() {
        return;
    }
    let Some(source) = legacy_data_dir() else {
        return;
    };
    if !source.is_dir() {
        return;
    }
    let _ = copy_tree(&source, &target);
}

fn copy_tree(source: &std::path::Path, target: &std::path::Path) -> std::io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let destination = target.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &destination)?;
        } else {
            fs::copy(entry.path(), destination)?;
        }
    }
    Ok(())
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
}
