// Windows 上默认是控制台子系统，从快捷方式启动会先弹一个终端窗口并驻留到退出。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod config;
mod conflict;
mod connection;
mod i18n;
mod menu;
mod migrate;
mod model;
mod remote;
mod stash;
mod svn_bridge;
mod ui;
mod update;
mod update_preview;
mod views;

use std::borrow::Cow;

use gpui_kit::component::Theme;
use gpui_kit::*;

use app::{ApplyConflict, NextConflictBlock, PrevConflictBlock, ToggleConflictEditor};

/// Serves the bundled product icon alongside the gpui-kit icon set.
struct AppAssets;

/// 类型图标补充集：gpui-kit 默认组件图标之外的 Lucide 子集（ISC，见 ATTRIBUTION.md）。
const TYPE_ICONS: &[(&str, &[u8])] = &[
    (
        "icons/file-code.svg",
        include_bytes!("../assets/icons/file-code.svg"),
    ),
    (
        "icons/file-braces.svg",
        include_bytes!("../assets/icons/file-braces.svg"),
    ),
    (
        "icons/file-image.svg",
        include_bytes!("../assets/icons/file-image.svg"),
    ),
    (
        "icons/file-video-camera.svg",
        include_bytes!("../assets/icons/file-video-camera.svg"),
    ),
    (
        "icons/file-music.svg",
        include_bytes!("../assets/icons/file-music.svg"),
    ),
    (
        "icons/file-archive.svg",
        include_bytes!("../assets/icons/file-archive.svg"),
    ),
    (
        "icons/file-spreadsheet.svg",
        include_bytes!("../assets/icons/file-spreadsheet.svg"),
    ),
    (
        "icons/file-type.svg",
        include_bytes!("../assets/icons/file-type.svg"),
    ),
    (
        "icons/file-cog.svg",
        include_bytes!("../assets/icons/file-cog.svg"),
    ),
];

/// 分支/切换/合并/清理/迁移入口图标：同样不在 gpui-kit 默认集内，需随应用打包。
const ACTION_ICONS: &[(&str, &[u8])] = &[
    (
        "icons/git-branch.svg",
        include_bytes!("../assets/icons/git-branch.svg"),
    ),
    (
        "icons/git-merge.svg",
        include_bytes!("../assets/icons/git-merge.svg"),
    ),
    (
        "icons/repeat.svg",
        include_bytes!("../assets/icons/repeat.svg"),
    ),
    ("icons/tag.svg", include_bytes!("../assets/icons/tag.svg")),
    (
        "icons/arrow-right-left.svg",
        include_bytes!("../assets/icons/arrow-right-left.svg"),
    ),
    (
        "icons/wrench.svg",
        include_bytes!("../assets/icons/wrench.svg"),
    ),
    (
        "icons/folder-git.svg",
        include_bytes!("../assets/icons/folder-git.svg"),
    ),
];

impl gpui_kit::AssetSource for AppAssets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if path == "icons/gpuisvn.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/gpuisvn.png"
            ))));
        }
        if path == "icons/gpuisvn-dark.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/gpuisvn-dark.png"
            ))));
        }
        // Lucide `monitor`，用于“跟随系统”主题选项。
        if path == "icons/monitor.svg" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../assets/icons/monitor.svg"
            ))));
        }
        if let Some((_, bytes)) = TYPE_ICONS
            .iter()
            .chain(ACTION_ICONS.iter())
            .find(|(icon_path, _)| *icon_path == path)
        {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        <gpui_kit::assets::Assets as gpui_kit::AssetSource>::load(&gpui_kit::assets::Assets, path)
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<gpui_kit::SharedString>> {
        Ok(<gpui_kit::assets::Assets as gpui_kit::AssetSource>::list(
            &gpui_kit::assets::Assets,
            path,
        )?)
    }
}

fn launch_workspace_arg() -> Option<String> {
    std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .filter(|path| !path.to_string_lossy().starts_with('-'))
        .find(|path| path.is_dir())
        .and_then(|path| std::fs::canonicalize(path).ok())
        .map(|path| path.to_string_lossy().into_owned())
}

fn main() {
    let cli_args: Vec<String> = std::env::args().skip(1).collect();
    // 内置 CLI 标志：--version / --help 打印后直接退出，不拉起窗口。
    if let Some(flag) = cli_args.iter().find(|arg| arg.starts_with('-')) {
        if let Some(text) = update::cli_flag_output(flag) {
            println!("{text}");
            return;
        }
    }
    let mut cfg = config::Config::load();
    // `--migrate-to-git` 是纯命令行迁移，跑完即退出，与图形界面互斥。
    if let Some(parsed) = migrate::parse_cli(&cli_args) {
        let code = match parsed {
            Ok(options) => migrate::run(options, cfg.last_workspace.as_deref()),
            Err(message) => {
                eprintln!("{message}");
                eprintln!(
                    "用法: gpuisvn --migrate-to-git <目标git目录> [--source=<工作副本或仓库URL>] \
                     [--history=full|from:N|snapshot] [--trunk-name=main] [--email-domain=example.com] [--resume]"
                );
                2
            }
        };
        std::process::exit(code);
    }
    if let Some(path) = launch_workspace_arg() {
        cfg.last_workspace = Some(path);
    }
    gpui_kit::application()
        // GPUI 默认在 macOS 上关掉最后一个窗口仍保留进程，而本应用没有新建窗口入口，
        // 所以关闭即退出，避免留下只剩菜单栏的空壳状态。
        .with_quit_mode(QuitMode::LastWindowClosed)
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            gpui_kit::component::set_locale(
                crate::i18n::Lang::from_code(&cfg.language).pick("zh-CN", "en"),
            );
            // `auto` 跟随系统外观，固定模式则强制窗口外观与主题一致。
            cx.set_window_appearance(app::theme_appearance_preference(&cfg.theme));
            Theme::change(
                app::resolve_theme_mode(&cfg.theme, cx.window_appearance()),
                None,
                cx,
            );
            // macOS 的自动隐藏设置会让主题把滚动条切成「仅滚动时显示、停手即淡出」，
            // diff 的长行因此完全看不到横向滚动条。这里固定为常显，让回退虚拟列表和
            // Diff 组件表现一致。
            Theme::set_scrollbar_mode(gpui_kit::component::scroll::ScrollbarMode::Always, cx);

            let apply_keystroke = if cfg!(target_os = "macos") {
                "cmd-enter"
            } else {
                "ctrl-enter"
            };
            cx.bind_keys([
                KeyBinding::new("alt-up", PrevConflictBlock, None),
                KeyBinding::new("alt-down", NextConflictBlock, None),
                KeyBinding::new("alt-e", ToggleConflictEditor, None),
                KeyBinding::new(apply_keystroke, ApplyConflict, None),
            ]);

            let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
            // 顶栏由应用自绘：macOS 隐藏系统标题栏、把红绿灯嵌进 56px 工具栏（y = (56 - 14) / 2）；
            // Windows 靠 appears_transparent 去掉系统标题栏并改用组件绘制的窗口按钮；
            // Linux 请求客户端装饰，WM 不支持时会自动退回服务端装饰（不重复画按钮）。
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1024.), px(680.))),
                window_decorations: Some(WindowDecorations::Client),
                titlebar: Some(TitlebarOptions {
                    title: Some("GpuiSVN".into()),
                    traffic_light_position: Some(point(px(18.), px(21.))),
                    ..component::TitleBar::title_bar_options()
                }),
                ..component::TitleBar::window_options()
            };

            // `cfg` 会被窗口闭包接管，菜单文案的语言先取出来。
            let app_lang = crate::i18n::Lang::from_code(&cfg.language);
            // 0.13 起 open_window 变异步，菜单要等拿到窗口句柄后再装。
            let open_window = gpui_kit::open_window(options, cx, move |window, cx| {
                let cfg = cfg.clone();
                cx.new(|cx| app::AppView::new(cfg, window, cx))
            });
            cx.spawn(async move |cx| -> gpui_kit::Result<()> {
                let (handle, root) = open_window.await?;
                cx.update(|cx| menu::install(handle, root, app_lang, cx));
                Ok(())
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(test)]
mod asset_tests {
    use super::AppAssets;
    use gpui_kit::AssetSource as _;

    #[test]
    fn serves_the_product_icon() {
        let assets = AppAssets;
        for path in ["icons/gpuisvn.png", "icons/gpuisvn-dark.png"] {
            let bytes = assets.load(path).unwrap().unwrap();
            assert!(bytes.starts_with(b"\x89PNG"), "{path}");
        }
    }

    #[test]
    fn serves_the_branch_action_icons() {
        let assets = AppAssets;
        for path in [
            "icons/git-branch.svg",
            "icons/git-merge.svg",
            "icons/repeat.svg",
            "icons/tag.svg",
            "icons/arrow-right-left.svg",
            "icons/wrench.svg",
        ] {
            let bytes = assets.load(path).unwrap().unwrap();
            assert!(bytes.starts_with(b"<svg"), "{path}");
        }
    }
}
