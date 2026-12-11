use std::path::{Path, PathBuf};

use serde::Deserialize;

/// 产品发布页（与 README 中的 GitHub 仓库一致）。
pub const RELEASES_PAGE: &str = "https://github.com/bjosong/GpuiSVN/releases";
const LATEST_RELEASE_API: &str = "https://api.github.com/repos/bjosong/GpuiSVN/releases/latest";
const REQUEST_TIMEOUT_SECS: u64 = 10;
/// Linux 用户级 PATH 目录，macOS 下同样作为 /usr/local/bin 不可写时的回退。
const USER_BIN_DIR: &str = ".local/bin";
const CLI_NAME: &str = "gpuisvn";

/// 应用更新检查状态机，对齐旧版 useUpdateCheck。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate,
    Available,
    Failed,
}

/// 检查到的新版本信息。
#[derive(Clone, Debug)]
pub struct UpdateInfo {
    /// 去掉 v 前缀的最新版本号。
    pub version: String,
    /// 该版本的发布页地址。
    pub url: String,
}

#[derive(Deserialize)]
struct ReleaseJson {
    tag_name: Option<String>,
    html_url: Option<String>,
}

/// 解析 `v1.2.3` / `1.2.3`；预发布或畸形标签返回 None（对齐旧版 version.ts）。
pub fn parse_stable_version(tag: &str) -> Option<[u32; 3]> {
    let trimmed = tag.trim();
    let body = trimmed.strip_prefix('v').unwrap_or(trimmed);
    let parts: Vec<&str> = body.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut out = [0u32; 3];
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        out[index] = part.parse().ok()?;
    }
    Some(out)
}

/// `candidate` 是否比 `current` 更新；任一方无法解析时按“不更新”处理。
pub fn is_newer_version(candidate: &str, current: &str) -> bool {
    match (
        parse_stable_version(candidate),
        parse_stable_version(current),
    ) {
        (Some(next), Some(now)) => next > now,
        _ => false,
    }
}

/// 请求 GitHub 最新 Release。阻塞调用，须放在后台线程执行。
/// 有更新返回 Some(info)，无更新返回 Ok(None)，网络/解析失败返回 Err。
pub fn fetch_latest_release() -> Result<Option<UpdateInfo>, String> {
    let response = ureq::get(LATEST_RELEASE_API)
        .timeout(std::time::Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .set("Accept", "application/vnd.github+json")
        .set("User-Agent", concat!("GpuiSVN/", env!("CARGO_PKG_VERSION")))
        .call()
        .map_err(|error| error.to_string())?;
    let release: ReleaseJson = response.into_json().map_err(|error| error.to_string())?;
    let tag = release.tag_name.unwrap_or_default();
    if !is_newer_version(&tag, env!("CARGO_PKG_VERSION")) {
        return Ok(None);
    }
    let url = release
        .html_url
        .filter(|url| url.starts_with("https://"))
        .unwrap_or_else(|| RELEASES_PAGE.to_string());
    Ok(Some(UpdateInfo {
        version: tag.trim().trim_start_matches('v').to_string(),
        url,
    }))
}

/// 解析内置 CLI 入口的 `--version` / `--help` 参数；其余参数交回窗口启动流程。
pub fn cli_flag_output(flag: &str) -> Option<String> {
    match flag {
        "-V" | "--version" => Some(format!("GpuiSVN {}", env!("CARGO_PKG_VERSION"))),
        "-h" | "--help" => Some(
            "用法: gpuisvn [工作副本目录]\nUsage: gpuisvn [working-copy directory]\n\n\
             不带参数时打开上次的工作副本；带一个目录参数则直接打开该 SVN 工作副本。\n\
             迁移到 Git: gpuisvn --migrate-to-git <目标目录> [--source=<副本或URL>] \
             [--history=full|from:N|snapshot] [--trunk-name=main] [--email-domain=<域>] [--resume]"
                .to_string(),
        ),
        _ => None,
    }
}

/// 在 PATH 目录为当前可执行文件创建 `gpuisvn` 符号链接（类 Unix）。
/// 依次尝试 /usr/local/bin 与 ~/.local/bin，返回最终链接路径。
#[cfg(unix)]
pub fn install_cli_symlink(exe: &Path) -> Result<PathBuf, String> {
    let mut candidates = vec![PathBuf::from("/usr/local/bin")];
    if let Some(home) = std::env::var_os("HOME") {
        candidates.push(Path::new(&home).join(USER_BIN_DIR));
    }
    let mut last_error = String::from("目标目录不可写");
    for dir in candidates {
        if !dir.exists() {
            // ~/.local/bin 可能尚未创建；/usr/local/bin 创建失败则继续下一个候选。
            let _ = std::fs::create_dir_all(&dir);
        }
        if !dir.is_dir() {
            continue;
        }
        let link = dir.join(CLI_NAME);
        match std::os::unix::fs::symlink(exe, &link) {
            Ok(()) => return Ok(link),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let current = std::fs::read_link(&link).ok();
                if current.as_deref() == Some(exe) {
                    return Ok(link);
                }
                return Err(format!("{} 已存在且指向其他程序", link.display()));
            }
            Err(error) => last_error = error.to_string(),
        }
    }
    Err(format!(
        "无法创建符号链接（{last_error}），可手动执行: ln -s \"{}\" ~/.local/bin/{CLI_NAME}",
        exe.display()
    ))
}

#[cfg(test)]
mod tests {
    use super::{cli_flag_output, is_newer_version, parse_stable_version};

    #[test]
    fn parses_stable_version_tags() {
        assert_eq!(parse_stable_version("v1.2.3"), Some([1, 2, 3]));
        assert_eq!(parse_stable_version(" 1.2.3 "), Some([1, 2, 3]));
        assert_eq!(parse_stable_version("1.2.3-rc1"), None);
        assert_eq!(parse_stable_version("1.2"), None);
        assert_eq!(parse_stable_version("v1.2.x"), None);
        assert_eq!(parse_stable_version(""), None);
    }

    #[test]
    fn compares_versions_for_update_prompt() {
        // 与旧版 isNewerVersion 一致：仅在可解析的稳定三段号上逐段比较。
        assert!(is_newer_version("v9.9.9", env!("CARGO_PKG_VERSION")));
        assert!(is_newer_version("1.4.0", "1.3.1"));
        assert!(is_newer_version("1.3.2", "1.3.1"));
        assert!(!is_newer_version("1.3.1", "1.3.1"));
        assert!(!is_newer_version("1.3.0", "1.3.1"));
        assert!(!is_newer_version("2.0", "1.3.1"));
        assert!(!is_newer_version("v2.0.0-rc1", "1.3.1"));
    }

    #[test]
    fn handles_builtin_cli_flags() {
        assert!(cli_flag_output("--version")
            .unwrap()
            .starts_with("GpuiSVN "));
        assert!(cli_flag_output("-h").unwrap().contains("gpuisvn"));
        assert_eq!(cli_flag_output("/tmp/wc"), None);
    }
}
