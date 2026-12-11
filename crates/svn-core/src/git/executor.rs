//! Git 侧的运行时探测与子进程封装，供 SVN→Git 迁移使用。
//!
//! 迁移只需要 `git init` 与 `git fast-import`，因此这里刻意不复刻 SVN 执行器的凭据、
//! TLS 例外与代理逻辑：写入的是本地仓库，不触碰远端。

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{OnceLock, RwLock};
use std::time::Duration;
use thiserror::Error;
use tokio::io::{AsyncWriteExt, BufWriter};
use tokio::process::{Child, ChildStdin, Command};
use tokio::time::timeout;

/// 普通 Git 命令（探测、show-ref、读提交信息）的上限，与 SVN 侧同量级。
pub const GIT_TIMEOUT: Duration = Duration::from_secs(120);

/// 一批 fast-import 可能内联数百 MB 内容，超时放宽到批处理级。
/// 真正的取消走任务 abort：future 被 drop 时子进程随之被杀。
pub const GIT_BATCH_TIMEOUT: Duration = Duration::from_secs(3600);

#[derive(Error, Debug)]
pub enum GitError {
    #[error("Git 命令执行失败：{0}")]
    CommandFailed(String),
    #[error("Git 未安装或不在 PATH 中")]
    GitNotFound,
    #[error("Git 操作超时")]
    Timeout,
    #[error("无效的 Git 参数：{0}")]
    InvalidArguments(String),
}

impl From<std::io::Error> for GitError {
    fn from(error: std::io::Error) -> Self {
        if error.kind() == std::io::ErrorKind::NotFound {
            GitError::GitNotFound
        } else {
            GitError::CommandFailed(error.to_string())
        }
    }
}

static GIT_EXECUTABLE: OnceLock<RwLock<PathBuf>> = OnceLock::new();

#[derive(Debug, Clone, serde::Serialize)]
pub struct GitRuntimeInfo {
    pub version: String,
    pub path: PathBuf,
    pub source: &'static str,
}

/// 探测可用的 git 可执行文件并写入全局配置，语义对齐 `configure_svn_executable`。
///
/// 本项目不内置 Git（与不内置 SVN 同一立场），因此只有 `custom` 与 `system` 两种来源。
pub async fn configure_git_executable(explicit: Option<&str>) -> Result<GitRuntimeInfo, GitError> {
    let explicit_path = explicit.map(str::trim).filter(|value| !value.is_empty());
    let candidates = git_executable_candidates(explicit_path, std::env::consts::OS, |key| {
        std::env::var_os(key)
    });
    let mut failure = GitError::GitNotFound;
    for candidate in candidates {
        // 绝对路径不存在时不必起进程；探测限时 3 秒，避免坏安装拖住预检页。
        if candidate.is_absolute() && !candidate.is_file() {
            continue;
        }
        let probe = timeout(
            Duration::from_secs(3),
            execute_git_with(candidate.clone(), &["--version"], None),
        )
        .await
        .unwrap_or(Err(GitError::Timeout));
        match probe {
            Ok(version) if valid_git_version(&version) => {
                let mut configured = GIT_EXECUTABLE
                    .get_or_init(Default::default)
                    .write()
                    .map_err(|_| GitError::CommandFailed("Git 可执行文件配置锁已损坏".into()))?;
                let source = if explicit_path.is_some() {
                    "custom"
                } else {
                    "system"
                };
                *configured = candidate.clone();
                return Ok(GitRuntimeInfo {
                    version: version.trim().to_string(),
                    path: candidate,
                    source,
                });
            }
            Ok(_) => failure = GitError::CommandFailed("Git 版本输出无效".to_string()),
            Err(error) => failure = error,
        }
    }
    Err(failure)
}

/// `git --version` 形如 `git version 2.54.0 (Apple Git-157)`，取开头的 x.y.z。
/// Windows 版会带 `.windows.1` 后缀，只要求前三段是数字。
fn valid_git_version(version: &str) -> bool {
    let core = version
        .trim()
        .strip_prefix("git version")
        .map(str::trim)
        .unwrap_or_else(|| version.trim())
        .split(['-', ' '])
        .next()
        .unwrap_or_default();
    let parts: Vec<_> = core.split('.').collect();
    parts.len() >= 3
        && parts[..3]
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

fn git_executable_candidates(
    executable: Option<&str>,
    platform: &str,
    env_value: impl Fn(&str) -> Option<OsString>,
) -> Vec<PathBuf> {
    if let Some(value) = executable {
        return vec![PathBuf::from(value)];
    }
    let filename = if platform == "windows" {
        "git.exe"
    } else {
        "git"
    };
    let mut candidates = Vec::new();
    if let Some(path) = env_value("PATH") {
        candidates.extend(
            std::env::split_paths(&path)
                .filter(|directory| directory.is_absolute())
                .map(|directory| directory.join(filename)),
        );
    }
    candidates.push(PathBuf::from("git"));
    match platform {
        "macos" => candidates.extend(
            [
                "/usr/bin/git",
                "/opt/homebrew/bin/git",
                "/usr/local/bin/git",
                "/opt/local/bin/git",
            ]
            .map(PathBuf::from),
        ),
        "windows" => {
            // Git for Windows 把 git.exe 放在 cmd\ 下（bin\ 里的是另一份）。
            for key in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
                if let Some(root) = env_value(key).filter(|value| !value.is_empty()) {
                    let root = PathBuf::from(root);
                    for relative in ["Git/cmd/git.exe", "Git/bin/git.exe"] {
                        candidates.push(root.join(relative));
                    }
                }
            }
            if let Some(root) = env_value("LOCALAPPDATA").filter(|value| !value.is_empty()) {
                candidates.push(PathBuf::from(root).join("Programs/Git/cmd/git.exe"));
            }
            if let Some(root) = env_value("USERPROFILE").filter(|value| !value.is_empty()) {
                let root = PathBuf::from(root);
                for relative in ["scoop/shims/git.exe", "scoop/apps/git/current/cmd/git.exe"] {
                    candidates.push(root.join(relative));
                }
            }
        }
        _ => {
            candidates.extend(
                [
                    "/usr/bin/git",
                    "/usr/local/bin/git",
                    "/bin/git",
                    "/snap/bin/git",
                ]
                .map(PathBuf::from),
            );
            if let Some(home) = env_value("HOME").filter(|value| !value.is_empty()) {
                candidates.push(PathBuf::from(home).join(".local/bin/git"));
            }
        }
    }
    let mut unique: Vec<PathBuf> = Vec::new();
    for candidate in candidates {
        if !unique.contains(&candidate) {
            unique.push(candidate);
        }
    }
    unique
}

fn git_executable_lock() -> &'static RwLock<PathBuf> {
    GIT_EXECUTABLE.get_or_init(|| RwLock::new(PathBuf::from("git")))
}

pub fn current_git_executable() -> Result<PathBuf, GitError> {
    git_executable_lock()
        .read()
        .map(|path| path.clone())
        .map_err(|_| GitError::CommandFailed("Git 可执行文件配置锁已损坏".to_string()))
}

/// 运行一条 Git 命令并返回解码后的 stdout。失败时报 stderr（Git 的错误基本都在 stderr）。
pub async fn execute_git(args: &[&str], cwd: Option<&Path>) -> Result<String, GitError> {
    execute_git_with(current_git_executable()?, args, cwd).await
}

async fn execute_git_with(
    executable: PathBuf,
    args: &[&str],
    cwd: Option<&Path>,
) -> Result<String, GitError> {
    let mut cmd = git_command(&executable);
    cmd.args(args);
    if let Some(dir) = cwd {
        cmd.current_dir(dir);
    }
    cmd.stdin(Stdio::null());
    let output = timeout(GIT_TIMEOUT, cmd.output())
        .await
        .map_err(|_| GitError::Timeout)??;
    if output.status.success() {
        Ok(crate::text_encoding::decode_output(&output.stdout))
    } else {
        Err(GitError::CommandFailed(git_failure_text(
            &output.stdout,
            &output.stderr,
        )))
    }
}

/// 组装 Git 子进程：与 SVN 侧同样禁止随应用起控制台窗口，并固定 UTF-8 locale。
fn git_command(executable: &Path) -> Command {
    let mut cmd = Command::new(executable);
    // Git 的输出（路径、提交信息）按 UTF-8 处理，避免桌面启动时继承到 ASCII locale。
    #[cfg(unix)]
    {
        #[cfg(target_os = "macos")]
        const GIT_LOCALE: &str = "en_US.UTF-8";
        #[cfg(not(target_os = "macos"))]
        const GIT_LOCALE: &str = "C.UTF-8";
        cmd.env("LC_ALL", GIT_LOCALE);
    }
    // 迁移不读用户全局配置里的签名/钩子设置，关掉交互式编辑的可能。
    cmd.env("GIT_TERMINAL_PROMPT", "0");
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn git_failure_text(stdout: &[u8], stderr: &[u8]) -> String {
    let stdout = crate::text_encoding::decode_output(stdout);
    let stderr = crate::text_encoding::decode_output(stderr);
    format!("{}\n{}", stdout.trim(), stderr.trim())
        .trim()
        .to_string()
}

/// 在目标目录建立空仓库。目标必须是绝对路径且不存在，避免误覆盖已有工作区。
pub async fn init_repository(target: &Path) -> Result<(), GitError> {
    if !target.is_absolute() {
        return Err(GitError::InvalidArguments(
            "目标目录必须是绝对路径".to_string(),
        ));
    }
    if target.exists() {
        return Err(GitError::InvalidArguments(format!(
            "目标目录已存在：{}",
            target.display()
        )));
    }
    std::fs::create_dir_all(target)?;
    execute_git(&["init", "--quiet", "."], Some(target))
        .await
        .map(|_| ())
}

/// 一次 fast-import 批处理。
///
/// 关键前提（实测 git 2.54）：**不发送 `checkpoint` 时，fast-import 只在收到 EOF 后写
/// refs**。因此「进程退出码 0」就是本批已落盘的屏障；进程中途被杀（用户取消或崩溃）时
/// refs 保持在本批开始之前，迁移可以整批重跑而不产生重复提交。
pub struct FastImport {
    stdin: BufWriter<ChildStdin>,
    child: Child,
}

impl FastImport {
    /// 在 `repo_dir` 里启动 fast-import。stdout 直接丢弃：没有 ack 协议可收，
    /// 只有 `progress` 指令会回显，而本模块不使用它。stderr 保留用于报错。
    pub async fn spawn(repo_dir: &Path) -> Result<Self, GitError> {
        let mut cmd = git_command(&current_git_executable()?);
        // `--max-mem` 不是命令行选项（实测 unknown option），内存上限用流内 `option` 设置。
        cmd.args(["fast-import", "--quiet"]);
        cmd.current_dir(repo_dir);
        cmd.stdin(Stdio::piped());
        cmd.stdout(Stdio::null());
        cmd.stderr(Stdio::piped());
        // 任务取消时随 future 一起杀掉 fast-import，不留孤儿进程。
        cmd.kill_on_drop(true);
        let mut child = cmd.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| GitError::CommandFailed("无法接入 fast-import 标准输入".to_string()))?;
        Ok(Self {
            stdin: BufWriter::new(stdin),
            child,
        })
    }

    pub async fn write(&mut self, data: &[u8]) -> Result<(), GitError> {
        self.stdin.write_all(data).await?;
        // 每块写完就推给 fast-import，避免整批数据堆在用户态缓冲里。
        self.stdin.flush().await?;
        Ok(())
    }

    /// 关闭输入并等待 fast-import 完成打包与写 refs。
    pub async fn finish(mut self) -> Result<(), GitError> {
        self.stdin.flush().await?;
        self.stdin.shutdown().await?;
        let output = timeout(GIT_BATCH_TIMEOUT, self.child.wait_with_output())
            .await
            .map_err(|_| GitError::Timeout)??;
        if output.status.success() {
            Ok(())
        } else {
            Err(GitError::CommandFailed(git_failure_text(
                &output.stdout,
                &output.stderr,
            )))
        }
    }
}

/// 列出目标仓库当前的分支与标签（`show-ref` 原始输出，交给调用方解析）。
pub async fn list_refs(repo_dir: &Path) -> Result<Vec<(String, String)>, GitError> {
    let text = execute_git(&["show-ref"], Some(repo_dir)).await?;
    Ok(parse_show_ref(&text))
}

/// 解析 `git show-ref` 的 `<oid> <ref>` 行。refs 不存在时 Git 以退出码 1 结束，
/// 由调用方按「空仓库」处理，因此这里只做纯文本切分。
pub fn parse_show_ref(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let oid = fields.next()?;
            let reference = fields.next()?;
            Some((reference.to_string(), oid.to_string()))
        })
        .collect()
}

/// 读取某个 ref 顶端提交的信息原文，用于解析 `SVN-Revision:` 尾注做断点续跑。
pub async fn tip_message(repo_dir: &Path, reference: &str) -> Result<String, GitError> {
    // `%B` 是未裁剪的提交信息；不用 `%(trailers:key=)`，Apple Git 2.54 不支持该参数。
    // 分隔符放在 ref 之后，否则 Git 会把它当 pathspec 解析。
    execute_git(
        &["show", "-s", "--format=%B", reference, "--"],
        Some(repo_dir),
    )
    .await
}

/// 列出某个 ref 上从新到旧的全部提交信息，供续跑时还原「ref → 已写修订序列」。
/// 用 `%x00` 作分隔符，提交信息本身可以含任意文本。
pub async fn rev_messages(repo_dir: &Path, reference: &str) -> Result<Vec<String>, GitError> {
    let raw = execute_git(&["log", "--format=%x00%B", reference, "--"], Some(repo_dir)).await?;
    Ok(raw
        .split('\u{0}')
        .map(|message| message.trim_matches('\n'))
        .filter(|message| !message.is_empty())
        .map(str::to_string)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env_none(_: &str) -> Option<OsString> {
        None
    }

    #[test]
    fn explicit_executable_skips_probing_other_candidates() {
        let candidates = git_executable_candidates(Some("/opt/custom/bin/git"), "macos", env_none);
        assert_eq!(candidates, vec![PathBuf::from("/opt/custom/bin/git")]);
    }

    // 用例把 `:` 拼成的 PATH 喂给按宿主平台切分的 split_paths，Windows 上切不开，只能在类 Unix 上验。
    #[cfg(unix)]
    #[test]
    fn macos_candidates_prefer_path_then_system_git() {
        let candidates = git_executable_candidates(None, "macos", |key| {
            (key == "PATH").then(|| OsString::from("/usr/local/bin:/opt/homebrew/bin"))
        });
        let position_of = |value: &str| {
            candidates
                .iter()
                .position(|candidate| candidate == &PathBuf::from(value))
                .unwrap_or(usize::MAX)
        };
        assert!(position_of("/usr/local/bin/git") < position_of("/usr/bin/git"));
        assert!(position_of("/opt/homebrew/bin/git") < position_of("/usr/bin/git"));
        // PATH 目录展开在前，裸命令名兜底在后。
        assert!(position_of("/usr/local/bin/git") < position_of("git"));
    }

    #[test]
    fn windows_candidates_use_git_cmd_directory() {
        let candidates = git_executable_candidates(None, "windows", |key| match key {
            "ProgramFiles" => Some(OsString::from(r"C:\Program Files")),
            _ => None,
        });
        // 断言在非 Windows 宿主上也要成立，所以统一分隔符再比较。
        let normalized: Vec<_> = candidates
            .iter()
            .map(|candidate| candidate.to_string_lossy().replace(['/', '\\'], "/"))
            .collect();
        let cmd = "C:/Program Files/Git/cmd/git.exe".to_string();
        let bin = "C:/Program Files/Git/bin/git.exe".to_string();
        let cmd_index = normalized
            .iter()
            .position(|value| value == &cmd)
            .unwrap_or_else(|| panic!("缺少 cmd 路径: {normalized:?}"));
        let bin_index = normalized
            .iter()
            .position(|value| value == &bin)
            .unwrap_or_else(|| panic!("缺少 bin 路径: {normalized:?}"));
        assert!(cmd_index < bin_index, "cmd 应排在 bin 之前: {normalized:?}");
        assert!(!normalized.iter().any(|value| value.ends_with("/svn")));
    }

    #[test]
    fn accepts_plain_and_apple_git_versions() {
        assert!(valid_git_version("git version 2.54.0 (Apple Git-157)"));
        assert!(valid_git_version("git version 2.45.2.windows.1"));
        assert!(!valid_git_version("not a git"));
        assert!(!valid_git_version("git version 2.54"));
    }

    #[test]
    fn parses_show_ref_lines_and_ignores_noise() {
        let refs = parse_show_ref(
            "1111111111111111111111111111111111111111 refs/heads/main\n\
             2222222222222222222222222222222222222222 refs/tags/v1\n",
        );
        assert_eq!(
            refs,
            vec![
                (
                    "refs/heads/main".to_string(),
                    "1111111111111111111111111111111111111111".to_string()
                ),
                (
                    "refs/tags/v1".to_string(),
                    "2222222222222222222222222222222222222222".to_string()
                ),
            ]
        );
    }

    #[test]
    fn rejects_non_absolute_and_existing_targets() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            assert!(matches!(
                init_repository(Path::new("relative/target")).await,
                Err(GitError::InvalidArguments(_))
            ));
            let existing = std::env::temp_dir().join("gpuisvn-git-init-existing");
            std::fs::create_dir_all(&existing).unwrap();
            let error = init_repository(&existing).await.unwrap_err();
            assert!(matches!(error, GitError::InvalidArguments(_)));
            std::fs::remove_dir_all(&existing).unwrap();
        });
    }

    /// 真实 git 的往返测试：缺 git 时跳过，避免在无 Git 环境里把流水线打红。
    #[test]
    fn fast_import_batch_writes_refs_only_on_clean_exit() {
        let Some(runtime) = git_runtime() else {
            eprintln!("skipping fast-import test: git unavailable");
            return;
        };
        runtime.block_on(async {
            let directory = temp_repo_dir("gpuisvn-fast-import");
            init_repository(&directory).await.unwrap();
            let stream = "blob\nmark :1\ndata 3\nhi\n\ncommit refs/heads/main\nmark :2\nauthor A <a@x> 1700000000 +0800\ncommitter A <a@x> 1700000000 +0800\ndata 22\nsync\n\nSVN-Revision: 42\nM 100644 :1 f.txt\n\ndone\n";
            let mut batch = FastImport::spawn(&directory).await.unwrap();
            batch.write(stream.as_bytes()).await.unwrap();
            batch.finish().await.unwrap();

            let refs = list_refs(&directory).await.unwrap();
            assert_eq!(refs.len(), 1, "实际 refs: {refs:?}");
            assert_eq!(refs[0].0, "refs/heads/main");
            let message = tip_message(&directory, "refs/heads/main").await.unwrap();
            assert!(message.contains("SVN-Revision: 42"), "实际信息: {message}");

            std::fs::remove_dir_all(&directory).unwrap();
        });
    }

    /// 中途丢弃 future（等价于用户取消）时不得留下任何 ref。
    #[test]
    fn aborted_batch_leaves_no_refs() {
        let Some(runtime) = git_runtime() else {
            eprintln!("skipping abort test: git unavailable");
            return;
        };
        runtime.block_on(async {
            let directory = temp_repo_dir("gpuisvn-fast-import-abort");
            init_repository(&directory).await.unwrap();
            {
                let mut batch = FastImport::spawn(&directory).await.unwrap();
                batch
                    .write(b"blob\nmark :1\ndata 3\nhi\n\ncommit refs/heads/main\nauthor A <a@x> 1700000000 +0800\ncommitter A <a@x> 1700000000 +0800\ndata 3\nabc\nM 100644 :1 f.txt\n\n")
                    .await
                    .unwrap();
                // 不调用 finish：drop future → kill_on_drop 杀掉进程。
            }
            // 空仓库时 `git show-ref` 以非 0 退出，正好用来断言「没有 ref」。
            let refs = list_refs(&directory).await;
            match refs {
                Ok(entries) => assert!(entries.is_empty(), "取消后仍有 refs: {entries:?}"),
                Err(GitError::CommandFailed(_)) => {}
                Err(other) => panic!("意外错误: {other:?}"),
            }
            std::fs::remove_dir_all(&directory).unwrap();
        });
    }

    fn git_runtime() -> Option<tokio::runtime::Runtime> {
        if std::process::Command::new("git")
            .arg("--version")
            .output()
            .is_err()
        {
            return None;
        }
        // 本 crate 未启用 tokio 的 rt-multi-thread 特性，测试用单线程 runtime。
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .ok()?;
        let configured = runtime.block_on(async { configure_git_executable(None).await });
        configured.ok()?;
        Some(runtime)
    }

    fn temp_repo_dir(label: &str) -> PathBuf {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|value| value.subsec_nanos())
            .unwrap_or_default();
        std::env::temp_dir().join(format!("{label}-{unique}"))
    }
}
