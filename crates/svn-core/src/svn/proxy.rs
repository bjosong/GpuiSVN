//! 网络代理解析。
//!
//! SVN 只读取自身 `servers` 配置文件中的代理设置，不会主动读取操作系统的
//! 网络代理。本模块负责把系统代理（macOS `scutil`、Windows 注册表、GNOME
//! `gsettings` 或代理环境变量）转换为 SVN 的 `--config-option` 参数，并且只
//! 作用于本次子进程，不修改用户环境或 `~/.subversion`。

use serde::{Deserialize, Serialize};
use std::sync::{Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use super::executor::SvnError;

/// 系统代理可能随时变化，自动检测结果只缓存一小段时间。
const CACHE_TTL: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyMode {
    /// 不使用代理。
    Off,
    /// 自动读取系统网络代理。
    #[default]
    Auto,
    /// 使用用户手动填写的代理。
    Manual,
}

/// 已解析的 HTTP 代理。SVN 的 `http-proxy-*` 同时覆盖 HTTP 与 HTTPS。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProxyConfig {
    pub host: String,
    #[serde(default)]
    pub port: Option<u16>,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    /// 不使用代理的主机，逗号分隔。
    #[serde(default)]
    pub exceptions: String,
}

/// 自动检测到的系统代理及来源，供设置页展示。
#[derive(Clone, Debug)]
pub struct SystemProxy {
    pub config: ProxyConfig,
    /// `macos`、`windows`、`gnome` 或 `environment`。
    pub source: &'static str,
}

#[derive(Clone)]
struct Settings {
    mode: ProxyMode,
    manual: ProxyConfig,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            mode: ProxyMode::default(),
            manual: ProxyConfig::default(),
        }
    }
}

static SETTINGS: OnceLock<RwLock<Settings>> = OnceLock::new();
static DETECTED: OnceLock<Mutex<Option<(Instant, Option<SystemProxy>)>>> = OnceLock::new();

fn settings() -> &'static RwLock<Settings> {
    SETTINGS.get_or_init(|| RwLock::new(Settings::default()))
}

fn detection_cache() -> &'static Mutex<Option<(Instant, Option<SystemProxy>)>> {
    DETECTED.get_or_init(Default::default)
}

/// 设置代理模式与手动代理。手动模式下地址无效时返回错误。
pub fn configure_proxy(mode: ProxyMode, manual: ProxyConfig) -> Result<(), SvnError> {
    let manual = match mode {
        ProxyMode::Manual => normalize(manual)
            .ok_or_else(|| SvnError::InvalidArguments("代理服务器地址无效".into()))?,
        // 自动/关闭模式保留手填内容，方便用户稍后切换回来，但不校验。
        _ => manual,
    };
    let mut current = settings()
        .write()
        .map_err(|_| SvnError::CommandFailed("代理配置锁已损坏".into()))?;
    current.mode = mode;
    current.manual = manual;
    Ok(())
}

/// 立即读取系统网络代理（绕过缓存），用于设置页的「重新读取」。
pub fn detect_system_proxy() -> Option<SystemProxy> {
    let detected = detect_uncached();
    if let Ok(mut cache) = detection_cache().lock() {
        *cache = Some((Instant::now(), detected.clone()));
    }
    detected
}

/// 当前命令应当使用的代理；由执行器在本地操作之外调用。
pub(super) fn effective_proxy() -> Option<ProxyConfig> {
    let (mode, manual) = {
        let current = settings().read().ok()?;
        (current.mode, current.manual.clone())
    };
    match mode {
        ProxyMode::Off => None,
        ProxyMode::Manual => normalize(manual),
        ProxyMode::Auto => detected_cached().map(|detected| detected.config),
    }
}

fn detected_cached() -> Option<SystemProxy> {
    let mut cache = detection_cache().lock().ok()?;
    if let Some((at, detected)) = cache.as_ref() {
        if at.elapsed() < CACHE_TTL {
            return detected.clone();
        }
    }
    let detected = detect_uncached();
    *cache = Some((Instant::now(), detected.clone()));
    detected
}

impl ProxyConfig {
    /// 以子进程参数形式注入，避免修改用户环境或全局 SVN 配置。
    pub(super) fn apply(&self, command: &mut tokio::process::Command) {
        if self.host.is_empty() {
            return;
        }
        command.arg(format!(
            "--config-option=servers:global:http-proxy-host={}",
            self.host
        ));
        if let Some(port) = self.port {
            command.arg(format!(
                "--config-option=servers:global:http-proxy-port={port}"
            ));
        }
        if !self.username.is_empty() {
            command.arg(format!(
                "--config-option=servers:global:http-proxy-username={}",
                self.username
            ));
            if !self.password.is_empty() {
                // SVN 没有从标准输入读取代理密码的选项；该值会出现在本机进程
                // 参数中，与 `--password` 的可见性相同。
                command.arg(format!(
                    "--config-option=servers:global:http-proxy-password={}",
                    self.password
                ));
            }
        }
        let exceptions = self.exceptions.replace(';', ",");
        let exceptions = exceptions.trim().trim_matches(',');
        if !exceptions.is_empty() {
            command.arg(format!(
                "--config-option=servers:global:http-proxy-exceptions={exceptions}"
            ));
        }
    }
}

/// 规范化并校验代理地址，无效时返回 `None`。
fn normalize(mut config: ProxyConfig) -> Option<ProxyConfig> {
    config.host = config.host.trim().to_string();
    config.username = config.username.trim().to_string();
    config.exceptions = config.exceptions.trim().to_string();
    for value in [&config.host, &config.username, &config.password] {
        if value.contains(['\r', '\n']) {
            return None;
        }
    }
    // 允许用户直接粘贴 `http://host:port`。
    if let Some(rest) = config
        .host
        .strip_prefix("http://")
        .or_else(|| config.host.strip_prefix("https://"))
    {
        config.host = rest.split('/').next().unwrap_or(rest).to_string();
    }
    config.host = config.host.trim_end_matches('/').to_string();
    if config.host.is_empty() || config.host.contains(char::is_whitespace) {
        return None;
    }
    if config.port.is_none() {
        if let Some((host, port)) = config.host.rsplit_once(':') {
            // 避免把 IPv6 字面量里的冒号当作端口分隔符。
            if !host.is_empty() && !host.contains(':') {
                if let Ok(port) = port.parse::<u16>() {
                    config.host = host.to_string();
                    config.port = Some(port);
                }
            }
        }
    }
    if config.port == Some(0) {
        return None;
    }
    Some(config)
}

fn detect_uncached() -> Option<SystemProxy> {
    platform_proxy().or_else(detect_from_environment)
}

#[cfg(target_os = "macos")]
fn platform_proxy() -> Option<SystemProxy> {
    let output = std::process::Command::new("scutil")
        .arg("--proxy")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_scutil(&String::from_utf8_lossy(&output.stdout))
}

#[cfg(target_os = "windows")]
fn platform_proxy() -> Option<SystemProxy> {
    let enabled = reg_value("ProxyEnable")?;
    if enabled.trim() != "1" && !enabled.trim().eq_ignore_ascii_case("0x1") {
        return None;
    }
    let server = reg_value("ProxyServer")?;
    let (host, port) = windows_proxy_endpoint(&server)?;
    let exceptions = reg_value("ProxyOverride")
        .map(|value| windows_exceptions(&value))
        .unwrap_or_default();
    Some(SystemProxy {
        config: ProxyConfig {
            host,
            port,
            exceptions,
            ..Default::default()
        },
        source: "windows",
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_proxy() -> Option<SystemProxy> {
    gnome_proxy()
}

#[cfg(not(any(target_os = "macos", target_os = "windows", unix)))]
fn platform_proxy() -> Option<SystemProxy> {
    None
}

#[cfg(target_os = "macos")]
fn parse_scutil(text: &str) -> Option<SystemProxy> {
    let (host, port) = if scutil_flag(text, "HTTPEnable") {
        (
            scutil_value(text, "HTTPProxy"),
            scutil_value(text, "HTTPPort"),
        )
    } else if scutil_flag(text, "HTTPSEnable") {
        (
            scutil_value(text, "HTTPSProxy"),
            scutil_value(text, "HTTPSPort"),
        )
    } else {
        (None, None)
    };
    let host = host?.trim().to_string();
    if host.is_empty() {
        return None;
    }
    Some(SystemProxy {
        config: ProxyConfig {
            host,
            port: port
                .and_then(|value| value.trim().parse::<u16>().ok())
                .filter(|port| *port != 0),
            exceptions: scutil_exceptions(text).join(","),
            ..Default::default()
        },
        source: "macos",
    })
}

#[cfg(target_os = "macos")]
fn scutil_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        let (name, value) = line.trim().split_once(':')?;
        (name.trim() == key).then_some(value.trim())
    })
}

#[cfg(target_os = "macos")]
fn scutil_flag(text: &str, key: &str) -> bool {
    scutil_value(text, key).is_some_and(|value| value == "1")
}

#[cfg(target_os = "macos")]
fn scutil_exceptions(text: &str) -> Vec<String> {
    let mut items = Vec::new();
    let mut inside = false;
    let mut depth = 0usize;
    for line in text.lines() {
        let line = line.trim();
        if !inside {
            if line.starts_with("ExceptionsList") {
                inside = true;
                depth = 1;
            }
            continue;
        }
        if line == "}" {
            depth -= 1;
            if depth == 0 {
                break;
            }
            continue;
        }
        if let Some((_, value)) = line.split_once(':') {
            let value = value.trim();
            if !value.is_empty() {
                items.push(value.to_string());
            }
        }
    }
    items
}

#[cfg(target_os = "windows")]
fn reg_value(name: &str) -> Option<String> {
    let mut command = std::process::Command::new("reg");
    command.args([
        "query",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Internet Settings",
        "/v",
        name,
    ]);
    // GUI 进程调用 reg 时不要弹出控制台窗口。
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x08000000);
    }
    let output = command.output().ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        if parts.next()? != name {
            return None;
        }
        parts.next()?; // REG_SZ / REG_DWORD
        let value = parts.collect::<Vec<_>>().join(" ");
        (!value.is_empty()).then_some(value)
    })
}

/// `ProxyServer` 可能是裸 `host:port`，也可能是 `http=...;https=...`。
#[cfg(any(target_os = "windows", test))]
fn windows_proxy_endpoint(server: &str) -> Option<(String, Option<u16>)> {
    let mut plain = None;
    let mut http = None;
    let mut https = None;
    for entry in server.split(';') {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        match entry.split_once('=') {
            Some((scheme, value)) => match scheme.trim().to_ascii_lowercase().as_str() {
                "https" => https = Some(value.trim().to_string()),
                "http" => http = Some(value.trim().to_string()),
                _ => {}
            },
            None => plain = Some(entry.to_string()),
        }
    }
    split_host_port(https.or(http).or(plain)?.as_str())
}

#[cfg(any(target_os = "windows", test))]
fn windows_exceptions(value: &str) -> String {
    value
        .split(';')
        .map(str::trim)
        .filter(|item| !item.is_empty() && !item.eq_ignore_ascii_case("<local>"))
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(any(target_os = "windows", test))]
fn split_host_port(value: &str) -> Option<(String, Option<u16>)> {
    let value = value.trim().trim_end_matches('/');
    if value.is_empty() {
        return None;
    }
    if let Some(rest) = value.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail
                .strip_prefix(':')
                .and_then(|port| port.parse::<u16>().ok())
                .filter(|port| *port != 0);
            return Some((host.to_string(), port));
        }
    }
    match value.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => Some((
            host.to_string(),
            port.parse::<u16>().ok().filter(|port| *port != 0),
        )),
        _ => Some((value.to_string(), None)),
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn gnome_proxy() -> Option<SystemProxy> {
    let mode = gsettings_get("org.gnome.system.proxy", "mode")?;
    if mode.trim_matches('\'').trim() != "manual" {
        return None;
    }
    let mut endpoint = None;
    for schema in [
        "org.gnome.system.proxy.https",
        "org.gnome.system.proxy.http",
    ] {
        let Some(host) = gsettings_get(schema, "host") else {
            continue;
        };
        let host = host.trim_matches('\'').trim();
        if host.is_empty() {
            continue;
        }
        let port = gsettings_get(schema, "port")
            .and_then(|port| port.trim().parse::<u16>().ok())
            .filter(|port| *port != 0);
        endpoint = Some((host.to_string(), port));
        break;
    }
    let (host, port) = endpoint?;
    let exceptions = gsettings_get("org.gnome.system.proxy", "ignore-hosts")
        .map(|value| gnome_exceptions(&value))
        .unwrap_or_default();
    Some(SystemProxy {
        config: ProxyConfig {
            host,
            port,
            exceptions,
            ..Default::default()
        },
        source: "gnome",
    })
}

#[cfg(all(unix, not(target_os = "macos")))]
fn gsettings_get(schema: &str, key: &str) -> Option<String> {
    let output = std::process::Command::new("gsettings")
        .args(["get", schema, key])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_string();
    (!value.is_empty()).then_some(value)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn gnome_exceptions(value: &str) -> String {
    value
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|item| item.trim().trim_matches('\''))
        .filter(|item| !item.is_empty())
        .collect::<Vec<_>>()
        .join(",")
}

/// 代理环境变量作为所有平台的后备方案。
fn detect_from_environment() -> Option<SystemProxy> {
    let value = [
        "https_proxy",
        "HTTPS_PROXY",
        "http_proxy",
        "HTTP_PROXY",
        "all_proxy",
        "ALL_PROXY",
    ]
    .into_iter()
    .find_map(|key| {
        std::env::var(key)
            .ok()
            .filter(|value| !value.trim().is_empty())
    })?;
    let mut config = proxy_from_url(&value)?;
    config.exceptions = std::env::var("no_proxy")
        .or_else(|_| std::env::var("NO_PROXY"))
        .map(|value| {
            value
                .split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .collect::<Vec<_>>()
                .join(",")
        })
        .unwrap_or_default();
    Some(SystemProxy {
        config,
        source: "environment",
    })
}

fn proxy_from_url(value: &str) -> Option<ProxyConfig> {
    let value = value.trim();
    let with_scheme = if value.contains("://") {
        value.to_string()
    } else {
        format!("http://{value}")
    };
    let url = url::Url::parse(&with_scheme).ok()?;
    let host = url.host_str()?.to_string();
    Some(ProxyConfig {
        host,
        port: url.port().filter(|port| *port != 0),
        username: url.username().to_string(),
        password: url.password().unwrap_or_default().to_string(),
        exceptions: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_manual_proxy_forms() {
        let config = normalize(ProxyConfig {
            host: "http://127.0.0.1:7890/".into(),
            ..Default::default()
        })
        .expect("valid proxy");
        assert_eq!(config.host, "127.0.0.1");
        assert_eq!(config.port, Some(7890));

        let config = normalize(ProxyConfig {
            host: " proxy.example.com ".into(),
            port: Some(8080),
            ..Default::default()
        })
        .expect("valid proxy");
        assert_eq!(config.host, "proxy.example.com");
        assert_eq!(config.port, Some(8080));

        for host in ["", "bad host", "proxy\nhost"] {
            assert!(normalize(ProxyConfig {
                host: host.into(),
                ..Default::default()
            })
            .is_none());
        }
        assert!(normalize(ProxyConfig {
            host: "proxy.example.com".into(),
            port: Some(0),
            ..Default::default()
        })
        .is_none());
    }

    #[test]
    fn parses_windows_proxy_server_forms() {
        assert_eq!(
            windows_proxy_endpoint("proxy.example.com:8080"),
            Some(("proxy.example.com".to_string(), Some(8080)))
        );
        assert_eq!(
            windows_proxy_endpoint("http=127.0.0.1:8080;https=127.0.0.1:8443"),
            Some(("127.0.0.1".to_string(), Some(8443)))
        );
        assert_eq!(
            windows_proxy_endpoint("[::1]:8080"),
            Some(("::1".to_string(), Some(8080)))
        );
        assert_eq!(windows_proxy_endpoint(" ; "), None);
        assert_eq!(
            windows_exceptions("<local>;*.corp.example;172.16.0.0/12"),
            "*.corp.example,172.16.0.0/12"
        );
    }

    #[test]
    fn parses_proxy_environment_urls() {
        let config = proxy_from_url("http://alice:secret@proxy.example.com:3128").unwrap();
        assert_eq!(config.host, "proxy.example.com");
        assert_eq!(config.port, Some(3128));
        assert_eq!(config.username, "alice");
        assert_eq!(config.password, "secret");
        assert_eq!(
            proxy_from_url("127.0.0.1:7890").map(|config| (config.host, config.port)),
            Some(("127.0.0.1".to_string(), Some(7890)))
        );
        assert!(proxy_from_url("").is_none());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn parses_scutil_proxy_output() {
        let text = r#"<dictionary> {
  ExceptionsList : <array> {
    0 : *.local
    1 : 169.254/16
  }
  HTTPEnable : 1
  HTTPPort : 7890
  HTTPProxy : 127.0.0.1
  HTTPSEnable : 0
  HTTPSPort : 0
  HTTPSProxy :
}"#;
        let proxy = parse_scutil(text).expect("proxy detected");
        assert_eq!(proxy.source, "macos");
        assert_eq!(proxy.config.host, "127.0.0.1");
        assert_eq!(proxy.config.port, Some(7890));
        assert_eq!(proxy.config.exceptions, "*.local,169.254/16");
        assert!(parse_scutil("<dictionary> {\n  HTTPEnable : 0\n}").is_none());
    }

    #[test]
    fn proxy_arguments_are_scoped_and_ordered() {
        let config = ProxyConfig {
            host: "127.0.0.1".into(),
            port: Some(7890),
            username: "alice".into(),
            password: "secret".into(),
            exceptions: "*.local;10.0.0.0/8".into(),
        };
        let mut command = tokio::process::Command::new("svn");
        config.apply(&mut command);
        let args: Vec<String> = command
            .as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "--config-option=servers:global:http-proxy-host=127.0.0.1",
                "--config-option=servers:global:http-proxy-port=7890",
                "--config-option=servers:global:http-proxy-username=alice",
                "--config-option=servers:global:http-proxy-password=secret",
                "--config-option=servers:global:http-proxy-exceptions=*.local,10.0.0.0/8",
            ]
        );
    }
}
