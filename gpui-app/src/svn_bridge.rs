use std::future::Future;
use std::process::Command;
use std::sync::OnceLock;
use tokio::runtime::{Builder, Runtime};

/// SVN integration runs blocking processes on a dedicated Tokio runtime so the
/// GPUI foreground thread never waits on `svn`.
fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .thread_name("gpuisvn-svn")
            .build()
            .expect("failed to create SVN runtime")
    })
}

pub async fn run<T, F>(task: F) -> Result<T, String>
where
    T: Send + 'static,
    F: Future<Output = Result<T, String>> + Send + 'static,
{
    match runtime().spawn(task).await {
        Ok(result) => result,
        Err(error) => Err(format!("后台任务中断: {error}")),
    }
}

/// 在 SVN 运行时上启动任务并返回句柄，调用方可用 `abort_handle()` 中止它。
///
/// 中止会 drop 掉 task 的 future，进而 drop 掉仍在运行的子进程（`svn` 命令
/// 已设置 `kill_on_drop`），所以用户切走或点取消时不会留下孤儿进程。
pub fn spawn<T, F>(task: F) -> tokio::task::JoinHandle<Result<T, String>>
where
    T: Send + 'static,
    F: Future<Output = Result<T, String>> + Send + 'static,
{
    runtime().spawn(task)
}

/// Serializes SVN integration tests: concurrent `svn` processes share the
/// user's `~/.subversion` configuration and can fail intermittently.
#[cfg(test)]
pub static SVN_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Builds a `file://` URL that SVN accepts on every platform.
pub fn file_url(path: &std::path::Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        format!("file:///{normalized}")
    } else {
        format!("file://{normalized}")
    }
}

/// Runs a CLI for the integration tests and forces it to finish within 60 seconds.
/// SVN 进入交互式提示后，关闭的 stdin 只会让它反复重问，子进程永不退出。
#[cfg(test)]
pub fn command_output(dir: &std::path::Path, program: &str, args: &[&str]) -> std::process::Output {
    use std::io::Read;
    const LIMIT: std::time::Duration = std::time::Duration::from_secs(60);
    let mut child = std::process::Command::new(program)
        .args(args)
        .current_dir(dir)
        .env("LC_ALL", "C")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    // 两个管道必须并发读取，写满任意一侧都会把子进程卡住。
    let out_thread = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stdout.read_to_end(&mut buffer);
        buffer
    });
    let err_thread = std::thread::spawn(move || {
        let mut buffer = Vec::new();
        let _ = stderr.read_to_end(&mut buffer);
        buffer
    });
    let deadline = std::time::Instant::now() + LIMIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("`{program} {args:?}` 超过 {} 秒未结束", LIMIT.as_secs());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            Err(error) => panic!("无法运行 {program}: {error}"),
        }
    };
    std::process::Output {
        status,
        stdout: out_thread.join().unwrap_or_default(),
        stderr: err_thread.join().unwrap_or_default(),
    }
}

/// 在系统默认应用中打开路径。
///
/// - `default` / `text`：按操作系统的文件关联打开（目录即文件管理器）；
/// - `path` / `explorer`：按操作系统的文件关联打开；
/// - `terminal`：在光标所在目录打开终端；
/// - `vscode`：用 VS Code 打开（旧调用点兼容），未安装时退化为系统默认。
pub fn open_in(target: &str, path: &str) {
    let result: std::io::Result<()> = match target {
        "default" | "text" => open_with_system(path).map(|_| ()),
        "terminal" => open_terminal(path).map(|_| ()),
        "vscode" => {
            if open_cli_editor("code", path) {
                Ok(())
            } else {
                open_with_system(path).map(|_| ())
            }
        }
        _ => open_with_system(path).map(|_| ()),
    };
    let _ = result;
}

/// 用设置中选定的开发编辑器打开文件。编辑器不可用时回退到系统默认应用。
pub fn open_editor(preset: &str, custom: &str, path: &str) {
    let opened = match preset {
        "vscode" => open_cli_editor("code", path),
        "cursor" => open_cli_editor("cursor", path),
        "sublime" => open_cli_editor("subl", path),
        "zed" => open_cli_editor("zed", path),
        "idea" => open_cli_editor("idea", path),
        "custom" => open_custom_editor(custom, path),
        _ => false,
    };
    if !opened {
        let _ = open_with_system(path);
    }
}

/// 当前预设的编辑器在本机是否可用，用于设置页提示，避免静默回退。
pub fn editor_available(preset: &str, custom: &str) -> bool {
    match preset {
        "vscode" => executable_available("code"),
        "cursor" => executable_available("cursor"),
        "sublime" => executable_available("subl"),
        "zed" => executable_available("zed"),
        "idea" => executable_available("idea"),
        "custom" => custom_command_available(custom),
        // 系统默认应用总能打开。
        _ => true,
    }
}

fn executable_available(executable: &str) -> bool {
    if resolve_executable(executable).is_some() {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(app) = macos_app_name(executable) {
            if resolve_macos_app(app).is_some() {
                return true;
            }
        }
    }
    false
}

fn custom_command_available(command: &str) -> bool {
    let parts = split_command(command);
    let Some((executable, _)) = parts.split_first() else {
        return false;
    };
    if resolve_executable(executable).is_some() {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        // 允许直接填写 `.app` 包路径。
        if executable.ends_with(".app") && std::path::Path::new(executable).is_dir() {
            return true;
        }
    }
    false
}

/// 外部比对工具的预设列表，`none` 表示只使用应用内 diff。
pub const DIFF_TOOL_PRESETS: &[&str] = &[
    "none",
    "beyond-compare",
    "kdiff3",
    "meld",
    "winmerge",
    "p4merge",
    "custom",
];

/// 在三个平台上定位外部比对工具的可执行文件。
pub fn diff_tool_executable(preset: &str, custom: &str) -> Option<std::path::PathBuf> {
    match preset {
        "beyond-compare" => beyond_compare_executable(),
        "kdiff3" => resolve_executable("kdiff3"),
        "meld" => resolve_executable("meld"),
        "winmerge" => winmerge_executable(),
        "p4merge" => p4merge_executable(),
        "custom" => {
            let custom = custom.trim();
            if custom.is_empty() {
                None
            } else {
                resolve_executable(custom)
            }
        }
        _ => None,
    }
}

/// 当前预设的外部比对工具在本机是否可用，用于设置页提示与入口显隐。
pub fn diff_tool_available(preset: &str, custom: &str) -> bool {
    preset != "none" && diff_tool_executable(preset, custom).is_some()
}

fn beyond_compare_executable() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        // BC for Mac 要用包内 `bcomp` 传文件参数：直调 `BCompare` 只会唤起
        // 主程序，比对参数会被丢弃。
        if let Some(bundle) = resolve_macos_app("Beyond Compare") {
            for name in ["bcomp", "BCompare"] {
                let binary = bundle.join("Contents/MacOS").join(name);
                if binary.is_file() {
                    return Some(binary);
                }
            }
        }
        for name in ["bcomp", "bcompare"] {
            if let Some(found) = resolve_executable(name) {
                return Some(found);
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(found) = resolve_executable("BCompare") {
            return Some(found);
        }
        for env_key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            let Ok(base) = std::env::var(env_key) else {
                continue;
            };
            for version in ["Beyond Compare 5", "Beyond Compare 4", "Beyond Compare 3"] {
                let candidate = std::path::Path::new(&base)
                    .join(version)
                    .join("BCompare.exe");
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        None
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for name in ["bcompare", "bcomp", "Beyond-Compare"] {
            if let Some(found) = resolve_executable(name) {
                return Some(found);
            }
        }
        for version in ["bcompare5", "bcompare4"] {
            let candidate = std::path::PathBuf::from("/opt")
                .join(version)
                .join("bcompare");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        None
    }
}

fn winmerge_executable() -> Option<std::path::PathBuf> {
    if let Some(found) = resolve_executable("WinMergeU") {
        return Some(found);
    }
    #[cfg(target_os = "windows")]
    {
        for env_key in ["ProgramFiles", "ProgramFiles(x86)"] {
            let Ok(base) = std::env::var(env_key) else {
                continue;
            };
            let candidate = std::path::Path::new(&base)
                .join("WinMerge")
                .join("WinMergeU.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn p4merge_executable() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        if let Some(bundle) = resolve_macos_app("p4merge") {
            let binary = bundle.join("Contents/MacOS/p4merge");
            if binary.is_file() {
                return Some(binary);
            }
        }
    }
    resolve_executable("p4merge")
}

/// 启动外部比对工具。
///
/// - 两栏场景传 `left`（旧版/本地）与 `right`（新版/仓库），`base`/`result` 为 `None`；
/// - 冲突三栏场景附带 `base`（共同祖先）与 `result`（合并输出临时文件）。
///
/// 各工具的文件参数顺序按自身约定映射：BC 为 left/right/center/output，
/// KDiff3 与 p4merge 以 BASE 开头，WinMerge 无三栏模式（忽略 base）。
pub fn launch_diff_tool(
    preset: &str,
    custom: &str,
    left: &std::path::Path,
    right: &std::path::Path,
    base: Option<&std::path::Path>,
    result: Option<&std::path::Path>,
) -> Result<(), String> {
    let Some(program) = diff_tool_executable(preset, custom) else {
        return Err(if preset == "custom" {
            "未找到自定义比对工具，请在设置页填写可执行文件路径".to_string()
        } else {
            "未检测到外部比对工具，请在设置页配置".to_string()
        });
    };
    let mut command = Command::new(&program);
    match preset {
        "beyond-compare" => {
            command.arg(left).arg(right);
            if let Some(base) = base {
                command.arg(base);
            }
            if let Some(result) = result {
                command.arg(result);
            }
        }
        "kdiff3" => {
            if let Some(base) = base {
                command.arg(base);
            }
            command.arg(left).arg(right);
            if let Some(result) = result {
                command.arg("-o").arg(result);
            }
        }
        "meld" => {
            command.arg(left);
            if let Some(base) = base {
                command.arg(base);
            }
            command.arg(right);
            if let Some(result) = result {
                command.arg(result);
            }
        }
        "winmerge" => {
            command.args(["/e", "/x", "/nosplash"]);
            command.arg(left).arg(right);
            if let Some(result) = result {
                command.arg(result);
            }
        }
        "p4merge" => {
            if let Some(base) = base {
                command.arg(base);
            }
            command.arg(right).arg(left);
            if let Some(result) = result {
                command.arg(result);
            }
        }
        _ => {
            command.arg(left).arg(right);
            if let Some(base) = base {
                command.arg(base);
            }
            if let Some(result) = result {
                command.arg(result);
            }
        }
    }
    no_console_window(&mut command);
    command
        .spawn()
        .map(|_| ())
        .map_err(|error| format!("启动比对工具失败：{error}"))
}

/// 将路径交给操作系统的默认文件关联。
fn open_with_system(path: &str) -> std::io::Result<std::process::Child> {
    #[cfg(target_os = "windows")]
    {
        // `start` 的第一个带引号参数会被当作窗口标题，因此显式传空标题。
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", path]);
        no_console_window(&mut command);
        return command.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("open");
        command.arg(path);
        return command.spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut command = Command::new("xdg-open");
        command.arg(path);
        return command.spawn();
    }
}

/// 在系统文件管理器中定位目标（macOS `open -R`、Windows `/select`、Linux 打开父目录）。
/// 用系统默认浏览器打开 URL（macOS `open` / Windows `start` / `xdg-open`）。
pub fn open_url(url: &str) {
    let _ = open_with_system(url);
}

pub fn reveal_in_manager(path: &str) {
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg("-R").arg(path).spawn();
    }
    #[cfg(target_os = "windows")]
    {
        let mut command = Command::new("explorer");
        command.arg(format!("/select,{path}"));
        no_console_window(&mut command);
        let _ = command.spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = std::path::Path::new(path);
        let parent = target.parent().unwrap_or(target);
        let _ = Command::new("xdg-open").arg(parent).spawn();
    }
}

/// 尝试用命令行编辑器打开；返回是否成功启动进程。
fn open_cli_editor(executable: &str, path: &str) -> bool {
    #[cfg(target_os = "windows")]
    {
        if let Some(resolved) = resolve_executable(executable) {
            let mut direct = Command::new(resolved);
            direct.arg(path);
            no_console_window(&mut direct);
            if direct.spawn().is_ok() {
                return true;
            }
        }
        // `code` / `cursor` 常以 `.cmd` 安装，需要经 cmd 解析 PATHEXT。
        let mut shell = Command::new("cmd");
        shell.args(["/C", executable]).arg(path);
        no_console_window(&mut shell);
        return shell.spawn().is_ok();
    }
    #[cfg(not(target_os = "windows"))]
    {
        // 从 Finder/Dock 启动时 PATH 很短，`code` / `zed` 等常常不在其中，
        // 所以先解析到绝对路径再执行。
        if let Some(resolved) = resolve_executable(executable) {
            let mut command = Command::new(resolved);
            command.arg(path);
            if command.spawn().is_ok() {
                return true;
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(app) = macos_app_name(executable) {
            // 优先打开已知目录下的应用包，避免依赖 LaunchServices 的注册名；
            // 找不到时再按应用名回退一次（应用可能装在非标准目录）。
            let bundle = resolve_macos_app(app);
            let mut command = Command::new("open");
            match &bundle {
                Some(bundle) => {
                    command.arg("-a").arg(bundle).arg(path);
                }
                None => {
                    command.args(["-a", app, path]);
                }
            }
            // `open` 启动成功不代表应用存在：应用缺失时它会立即以非零码退出，
            // 因此必须检查退出状态，否则不会回退到系统默认应用。
            if command
                .status()
                .map(|status| status.success())
                .unwrap_or(false)
            {
                return true;
            }
        }
    }
    false
}

#[cfg(target_os = "macos")]
fn macos_app_name(executable: &str) -> Option<&'static str> {
    match executable {
        "code" => Some("Visual Studio Code"),
        "code-insiders" => Some("Visual Studio Code - Insiders"),
        "cursor" => Some("Cursor"),
        "subl" => Some("Sublime Text"),
        "zed" => Some("Zed"),
        "idea" => Some("IntelliJ IDEA"),
        "mate" => Some("TextMate"),
        "bbedit" | "bbedit-cli" => Some("BBEdit"),
        "nova" => Some("Nova"),
        _ => None,
    }
}

/// 在 macOS 常见应用目录中定位应用包。
#[cfg(target_os = "macos")]
fn resolve_macos_app(app_name: &str) -> Option<std::path::PathBuf> {
    let bundle = format!("{app_name}.app");
    let mut dirs = vec![
        std::path::PathBuf::from("/Applications"),
        std::path::PathBuf::from("/Applications/Utilities"),
        std::path::PathBuf::from("/System/Applications"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(std::path::PathBuf::from(home).join("Applications"));
    }
    dirs.into_iter()
        .map(|dir| dir.join(&bundle))
        .find(|path| path.is_dir())
}

/// 定位可执行文件：同时搜索 PATH 与常见安装目录。
fn resolve_executable(executable: &str) -> Option<std::path::PathBuf> {
    let candidate = std::path::PathBuf::from(executable);
    if executable.contains('/') || executable.contains('\\') {
        return candidate.is_file().then_some(candidate);
    }
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    dirs.extend(extra_executable_dirs());
    let names = executable_names(executable);
    for dir in dirs {
        for name in &names {
            let path = dir.join(name);
            if path.is_file() {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(target_os = "windows")]
fn executable_names(executable: &str) -> Vec<String> {
    if std::path::Path::new(executable).extension().is_some() {
        return vec![executable.to_string()];
    }
    // 与 cmd 的 PATHEXT 对齐，兼容 `code.cmd` 这类包装脚本。
    vec![
        format!("{executable}.exe"),
        format!("{executable}.cmd"),
        format!("{executable}.bat"),
        format!("{executable}.ps1"),
        executable.to_string(),
    ]
}

#[cfg(not(target_os = "windows"))]
fn executable_names(executable: &str) -> Vec<String> {
    vec![executable.to_string()]
}

#[cfg(target_os = "windows")]
fn extra_executable_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let local = std::path::PathBuf::from(local);
        // 用户级安装的编辑器自带 bin 目录，但未必出现在启动进程的 PATH 中。
        dirs.push(local.join("Programs").join("Microsoft VS Code").join("bin"));
        dirs.push(
            local
                .join("Programs")
                .join("cursor")
                .join("resources")
                .join("app")
                .join("bin"),
        );
    }
    dirs
}

#[cfg(not(target_os = "windows"))]
fn extra_executable_dirs() -> Vec<std::path::PathBuf> {
    let mut dirs = vec![
        std::path::PathBuf::from("/opt/homebrew/bin"),
        std::path::PathBuf::from("/usr/local/bin"),
        std::path::PathBuf::from("/opt/local/bin"),
        std::path::PathBuf::from("/usr/bin"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        dirs.push(home.join(".local").join("bin"));
        dirs.push(home.join(".cargo").join("bin"));
        // JetBrains Toolbox 生成的 idea / webstorm 等启动脚本。
        dirs.push(home.join("Library/Application Support/JetBrains/Toolbox/scripts"));
    }
    dirs
}

/// 执行设置中的自定义命令，并把文件路径作为最后一个参数传入。
fn open_custom_editor(command: &str, path: &str) -> bool {
    let parts = split_command(command);
    let Some((executable, args)) = parts.split_first() else {
        return false;
    };
    // macOS 允许直接填写 `.app` 包路径。
    #[cfg(target_os = "macos")]
    {
        if executable.ends_with(".app") && std::path::Path::new(executable).is_dir() {
            let mut process = Command::new("open");
            process.arg("-a").arg(executable).args(args).arg(path);
            return process
                .status()
                .map(|status| status.success())
                .unwrap_or(false);
        }
    }
    let Some(program) = resolve_executable(executable) else {
        return false;
    };
    let mut process = Command::new(&program);
    process.args(args).arg(path);
    no_console_window(&mut process);
    // `open` 只是转发给 LaunchServices，等待退出码可判断应用是否存在；
    // 其他编辑器 CLI 可能常驻，不能用阻塞等待。
    let is_open = program.file_name().and_then(|name| name.to_str()) == Some("open");
    if is_open {
        return process
            .status()
            .map(|status| status.success())
            .unwrap_or(false);
    }
    process.spawn().is_ok()
}

/// 拆分带引号的自定义命令；反斜杠按字面保留，避免破坏 Windows 路径。
fn split_command(input: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote = None;
    for ch in input.trim().chars() {
        match quote {
            Some(expected) => {
                if ch == expected {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                ch if ch.is_whitespace() => {
                    if !current.is_empty() {
                        parts.push(std::mem::take(&mut current));
                    }
                }
                ch => current.push(ch),
            },
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

/// 在给定路径的目录中打开终端。
fn open_terminal(path: &str) -> std::io::Result<std::process::Child> {
    let directory = if std::path::Path::new(path).is_dir() {
        path.to_string()
    } else {
        std::path::Path::new(path)
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .to_string_lossy()
            .into_owned()
    };
    #[cfg(target_os = "windows")]
    {
        // 优先 Windows Terminal，其次 PowerShell，最后退回 cmd。
        for (executable, args) in [
            ("wt", vec!["-d", directory.as_str()]),
            ("pwsh", vec!["-NoExit"]),
            ("powershell", vec!["-NoExit"]),
        ] {
            let mut command = Command::new(executable);
            command.args(args);
            if executable != "wt" {
                command.current_dir(&directory);
            }
            if let Ok(child) = command.spawn() {
                return Ok(child);
            }
        }
        let mut command = Command::new("cmd");
        command.arg("/K").current_dir(&directory);
        return command.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let mut command = Command::new("open");
        command.args(["-a", "Terminal", &directory]);
        return command.spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let candidates: [(&str, Vec<&str>); 4] = [
            (
                "x-terminal-emulator",
                vec!["--working-directory", directory.as_str()],
            ),
            (
                "gnome-terminal",
                vec!["--working-directory", directory.as_str()],
            ),
            ("konsole", vec!["--workdir", directory.as_str()]),
            (
                "xfce4-terminal",
                vec!["--working-directory", directory.as_str()],
            ),
        ];
        for (executable, args) in candidates {
            let mut command = Command::new(executable);
            command.args(args);
            if let Ok(child) = command.spawn() {
                return Ok(child);
            }
        }
        let mut command = Command::new("xterm");
        command.current_dir(&directory);
        command.spawn()
    }
}

#[cfg(target_os = "windows")]
fn no_console_window(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    command.creation_flags(0x0800_0000);
}

#[cfg(not(target_os = "windows"))]
fn no_console_window(_: &mut Command) {}

#[cfg(test)]
mod abort_tests {
    use super::spawn;
    use std::time::{Duration, Instant};

    /// 中止 spawn 出来的任务后，JoinHandle 应立刻以 cancelled 错误结束，
    /// 而不是等到任务自己跑完（用户切文件/点取消就是靠这个）。
    #[test]
    fn aborting_a_spawned_task_resolves_it_immediately() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let handle = spawn(async { std::future::pending::<Result<(), String>>().await });
            let abort = handle.abort_handle();
            abort.abort();
            let started = Instant::now();
            let result = handle.await;
            assert!(started.elapsed() < Duration::from_secs(1));
            assert!(result
                .expect_err("aborted task must not produce a value")
                .is_cancelled());
        });
    }
}

#[cfg(test)]
mod open_command_tests {
    use super::split_command;

    #[test]
    fn resolves_existing_executable_paths() {
        let exe = std::env::current_exe().expect("test binary path");
        assert!(super::resolve_executable(&exe.to_string_lossy()).is_some());
        // 不存在的命令必须返回 None，否则回退逻辑会失效。
        assert!(super::resolve_executable("gpuisvn-no-such-editor").is_none());
    }

    #[test]
    fn splits_editor_commands_and_keeps_paths() {
        assert_eq!(
            split_command("code --reuse-window"),
            vec!["code", "--reuse-window"]
        );
        assert_eq!(
            split_command("\"/Applications/My Editor\" -n"),
            vec!["/Applications/My Editor", "-n"]
        );
        assert_eq!(
            split_command("\"C:\\Program Files\\Editor\\editor.exe\" -n"),
            vec!["C:\\Program Files\\Editor\\editor.exe", "-n"]
        );
    }
}

/// Native macOS folder picker. Falls back to `None` when the user cancels.
///
/// The blocking `osascript` call runs on the SVN runtime: GPUI's executor is
/// not a Tokio runtime, so calling `spawn_blocking` from a GPUI task panics.
pub async fn pick_folder() -> Option<String> {
    let picked = run(async {
        tokio::task::spawn_blocking(pick_folder_blocking)
            .await
            .map_err(|error| format!("目录选择中断: {error}"))
    })
    .await;
    picked.ok().flatten()
}

fn pick_folder_blocking() -> Option<String> {
    let output = Command::new("osascript")
        .args(["-e", "POSIX path of (choose folder)"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    normalize_picked_path(&output.stdout)
}

/// Native macOS file picker. `default_dir` seeds the dialog so tracing a file
/// starts inside the working copy. Falls back to `None` when the user cancels.
pub async fn pick_file(default_dir: Option<String>) -> Option<String> {
    let picked = run(async move {
        tokio::task::spawn_blocking(move || pick_file_blocking(default_dir))
            .await
            .map_err(|error| format!("文件选择中断: {error}"))
    })
    .await;
    picked.ok().flatten()
}

fn pick_file_blocking(default_dir: Option<String>) -> Option<String> {
    let script = match default_dir.filter(|dir| !dir.trim().is_empty()) {
        Some(dir) => format!(
            "POSIX path of (choose file default location (POSIX file \"{}\"))",
            escape_applescript_string(&dir)
        ),
        None => "POSIX path of (choose file)".to_string(),
    };
    let output = Command::new("osascript")
        .args(["-e", &script])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    normalize_picked_path(&output.stdout)
}

fn escape_applescript_string(value: &str) -> String {
    value.replace('\\', "\\\\").replace('"', "\\\"")
}

fn normalize_picked_path(bytes: &[u8]) -> Option<String> {
    let mut path = String::from_utf8_lossy(bytes).trim().to_string();
    while path.ends_with('/') && path.len() > 1 {
        path.pop();
    }
    if path.is_empty() {
        None
    } else {
        Some(path)
    }
}
