mod app;
mod config;
mod conflict;
mod connection;
mod i18n;
mod model;
mod remote;
mod stash;
mod svn_bridge;
mod ui;
mod update;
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
        if let Some((_, bytes)) = TYPE_ICONS.iter().find(|(icon_path, _)| *icon_path == path) {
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
    // 内置 CLI 标志：--version / --help 打印后直接退出，不拉起窗口。
    if let Some(flag) = std::env::args().skip(1).find(|arg| arg.starts_with('-')) {
        if let Some(text) = update::cli_flag_output(&flag) {
            println!("{text}");
            return;
        }
    }
    let mut cfg = config::Config::load();
    if let Some(path) = launch_workspace_arg() {
        cfg.last_workspace = Some(path);
    }
    gpui_kit::application()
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
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(1024.), px(680.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("GpuiSVN".into()),
                    appears_transparent: false,
                    traffic_light_position: None,
                }),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, move |window, cx| {
                let cfg = cfg.clone();
                cx.new(|cx| app::AppView::new(cfg, window, cx))
            })
            .expect("failed to open window");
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
}
