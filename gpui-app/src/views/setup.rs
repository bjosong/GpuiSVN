use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, Icon, IconName, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
use crate::ui::Palette;

pub fn render(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let lang = this.lang();
    let mut body = v_flex().gap_3();
    body = body.child(
        div()
            .text_sm()
            .text_color(p.on_surface_variant)
            .child(lang.pick(
                "未找到可用的 SVN 命令行工具。请安装 SVN，或填写 svn 可执行文件的完整路径（macOS/Linux 为 svn 文件，Windows 为 svn.exe）。",
                "No usable SVN command line tool was found. Install SVN, or enter the full path to the svn executable (svn on macOS/Linux, svn.exe on Windows).",
            )),
    );
    body = body.child(
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(p.on_surface_variant)
                    .child(lang.pick("SVN 可执行文件", "SVN executable")),
            )
            .child(Input::new(&this.settings_svn_path).w_full()),
    );

    if let Some(error) = &this.svn_setup_error {
        body = body.child(
            div()
                .rounded(px(6.))
                .bg(p.status_error_bg)
                .px_3()
                .py_2()
                .text_xs()
                .text_color(p.status_error_fg)
                .child(SharedString::from(error.clone())),
        );
    }

    body = body.child(
        h_flex()
            .gap_2()
            .justify_end()
            .child(
                Button::new("svn-setup-detect")
                    .ghost()
                    .small()
                    .icon(IconName::RefreshCw)
                    .label(lang.pick("自动探测", "Detect"))
                    .disabled(this.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.apply_svn_executable(None, cx))),
            )
            .child(
                Button::new("svn-setup-apply")
                    .primary()
                    .small()
                    .icon(IconName::Check)
                    .label(lang.pick("验证并继续", "Validate and continue"))
                    .disabled(this.busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let value = this.settings_svn_path.read(cx).value().to_string();
                        let executable = if value.trim().is_empty() {
                            None
                        } else {
                            Some(value.trim().to_string())
                        };
                        this.apply_svn_executable(executable, cx);
                    })),
            ),
    );

    let card = v_flex()
        .w(px(560.))
        .gap_3()
        .p_4()
        .rounded(px(12.))
        .border_1()
        .border_color(p.outline_variant)
        .bg(p.surface_lowest)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(IconName::TriangleAlert)
                        .with_size(px(20.))
                        .text_color(p.warning),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(lang.pick("配置 SVN 路径", "Configure SVN")),
                )
                .child(div().flex_1())
                .child(div().text_xs().text_color(p.muted).child(if this.busy {
                    lang.pick("正在检测…", "Detecting…")
                } else {
                    ""
                })),
        )
        .child(body);

    div()
        .id("svn-setup-overlay")
        .absolute()
        .left(px(0.))
        .top(px(0.))
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(rgba(0x00000066))
        .child(card)
        .into_any_element()
}
