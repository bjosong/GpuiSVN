//! macOS 菜单栏：菜单项显示的快捷键取自 keymap 中同 action 的绑定，
//! 所以菜单与按键必须成对注册，缺任一边系统菜单里就不会显示组合键。

use crate::app::AppView;
use crate::i18n::Lang;

#[cfg(target_os = "macos")]
use crate::app::{
    HideApp, HideOtherApps, MinimizeWindow, OpenSettings, QuitApp, ToggleFullScreen, ZoomWindow,
};
#[cfg(target_os = "macos")]
use crate::model::Page;
#[cfg(target_os = "macos")]
use gpui_kit::{base, KeyBinding, Menu, MenuItem, OsAction, SystemMenuType};

/// 安装系统菜单栏与对应快捷键；其他平台沿用应用内导航，不做任何事。
pub fn install(
    handle: gpui_kit::AnyWindowHandle,
    root: gpui_kit::Entity<AppView>,
    lang: Lang,
    cx: &mut gpui_kit::App,
) {
    #[cfg(target_os = "macos")]
    {
        cx.bind_keys([
            KeyBinding::new("cmd-,", OpenSettings, None),
            KeyBinding::new("cmd-h", HideApp, None),
            KeyBinding::new("cmd-alt-h", HideOtherApps, None),
            KeyBinding::new("cmd-q", QuitApp, None),
            KeyBinding::new("cmd-m", MinimizeWindow, None),
            KeyBinding::new("ctrl-cmd-f", ToggleFullScreen, None),
        ]);
        cx.on_action(move |_: &OpenSettings, cx| {
            let _ = root.update(cx, |app, cx| app.set_page(Page::Settings, cx));
        });
        cx.on_action(move |_: &MinimizeWindow, cx| {
            let _ = handle.update(cx, |_, window, _| window.minimize_window());
        });
        cx.on_action(move |_: &ZoomWindow, cx| {
            let _ = handle.update(cx, |_, window, _| window.zoom_window());
        });
        cx.on_action(move |_: &ToggleFullScreen, cx| {
            let _ = handle.update(cx, |_, window, _| window.toggle_fullscreen());
        });
        cx.on_action(|_: &HideApp, cx| cx.hide());
        cx.on_action(|_: &HideOtherApps, cx| cx.hide_other_apps());
        cx.on_action(|_: &QuitApp, cx| cx.quit());
        cx.set_menus(application_menus(lang));
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (handle, root, lang);
    }
}

/// 切换语言后刷新菜单文案，避免系统菜单栏停留在旧语言。
pub fn refresh(lang: Lang, cx: &mut gpui_kit::App) {
    #[cfg(target_os = "macos")]
    cx.set_menus(application_menus(lang));
    #[cfg(not(target_os = "macos"))]
    let _ = lang;
}

#[cfg(target_os = "macos")]
fn application_menus(lang: Lang) -> Vec<Menu> {
    vec![
        Menu::new("GpuiSVN").items(vec![
            MenuItem::action(lang.pick("设置…", "Settings…"), OpenSettings),
            MenuItem::separator(),
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action(lang.pick("隐藏 GpuiSVN", "Hide GpuiSVN"), HideApp),
            MenuItem::action(lang.pick("隐藏其他", "Hide Others"), HideOtherApps),
            MenuItem::separator(),
            MenuItem::action(lang.pick("退出 GpuiSVN", "Quit GpuiSVN"), QuitApp),
        ]),
        // 编辑项复用 gpui-base 输入框的 action：菜单触发与焦点校验都由输入组件接管，
        // 没有聚焦输入框时系统自动置灰。
        Menu::new(lang.pick("编辑", "Edit")).items(vec![
            MenuItem::os_action(lang.pick("撤销", "Undo"), base::input::Undo, OsAction::Undo),
            MenuItem::os_action(lang.pick("重做", "Redo"), base::input::Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(lang.pick("剪切", "Cut"), base::input::Cut, OsAction::Cut),
            MenuItem::os_action(lang.pick("复制", "Copy"), base::input::Copy, OsAction::Copy),
            MenuItem::os_action(
                lang.pick("粘贴", "Paste"),
                base::input::Paste,
                OsAction::Paste,
            ),
            MenuItem::separator(),
            MenuItem::os_action(
                lang.pick("全选", "Select All"),
                base::input::SelectAll,
                OsAction::SelectAll,
            ),
        ]),
        // GPUI 按 "Window" 这个字面名把它交给 AppKit 作窗口菜单（见 gpui-pre-macos
        // platform.rs 的 create_menu_bar），改名会丢掉系统窗口列表。
        Menu::new("Window").items(vec![
            MenuItem::action(lang.pick("最小化", "Minimize"), MinimizeWindow),
            MenuItem::action(lang.pick("缩放", "Zoom"), ZoomWindow),
            MenuItem::action(
                lang.pick("进入全屏幕", "Enter Full Screen"),
                ToggleFullScreen,
            ),
        ]),
    ]
}
