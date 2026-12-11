pub mod blame;
pub mod branches;
pub mod checkout;
pub mod commit;
pub mod confirm;
pub mod conflict;
pub mod file_op;
pub mod log;
pub mod migrate;
pub mod name_prompt;
pub mod prompt;
pub mod properties;
pub mod remote_browse;
pub mod revert_review;
pub mod settings;
pub mod setup;
pub mod stash;
pub mod update;
pub mod workspace;

use crate::app::AppView;
use crate::ui::Palette;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::component::{Icon, IconName, Sizable as _};
use gpui_kit::*;

pub fn no_workspace(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let lang = this.lang();
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_4()
        .child(
            div()
                .size(px(64.))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(18.))
                .bg(p.primary_container)
                .child(
                    Icon::new(IconName::FolderOpen)
                        .with_size(px(30.))
                        .text_color(p.primary),
                ),
        )
        .child(
            div()
                .text_xl()
                .font_weight(FontWeight::SEMIBOLD)
                .child(lang.pick("欢迎使用 GpuiSVN", "Welcome to GpuiSVN")),
        )
        .child(
            div()
                .max_w(px(460.))
                .text_sm()
                .text_color(p.on_surface_variant)
                .child(lang.pick(
                    "打开已有 SVN 工作副本，或从仓库检出一个新的工作副本。",
                    "Open an existing SVN working copy, or check out a new one from a repository.",
                )),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    gpui_kit::component::button::Button::new("welcome-open")
                        .primary()
                        .icon(IconName::FolderOpen)
                        .label(lang.pick("打开本地副本", "Open working copy"))
                        .on_click(cx.listener(|this, _, _, cx| this.pick_and_open(cx))),
                )
                .child(
                    gpui_kit::component::button::Button::new("welcome-checkout")
                        .outline()
                        .icon(IconName::ArrowDown)
                        .label(lang.pick("检出远程副本", "Check out repository"))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.set_page(crate::model::Page::Checkout, cx)
                        })),
                ),
        )
        .into_any_element()
}

pub fn section_title(text: impl Into<SharedString>, p: &Palette) -> AnyElement {
    div()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(p.muted)
        .child(text.into())
        .into_any_element()
}
