use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, Icon, IconName, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
use crate::ui::{self, Palette};

pub fn render(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let _ = &window;
    let lang = this.lang();

    let form = v_flex()
        .max_w(px(680.))
        .gap_3()
        .p_5()
        .rounded(px(12.))
        .border_1()
        .border_color(p.outline_variant)
        .bg(p.surface_lowest)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(Icon::new(IconName::ArrowDown).small().text_color(p.primary))
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(lang.pick("检出远程副本", "Check out a repository")),
                ),
        )
        .child(div().text_xs().text_color(p.muted).child(lang.pick(
            "从 SVN 仓库检出一个新的工作副本。目录必须不存在或为空。",
            "Check out a new working copy. The target folder must be empty or absent.",
        )))
        .child(field(
            lang.pick("仓库地址", "Repository URL"),
            Input::new(&this.checkout_url).w_full(),
            p,
        ))
        .child(field(
            lang.pick("本地目录", "Local folder"),
            Input::new(&this.checkout_path).w_full(),
            p,
        ))
        .child(
            h_flex()
                .gap_2()
                .justify_end()
                .child(
                    Button::new("checkout-browse")
                        .ghost()
                        .label(lang.pick("选择目录…", "Choose folder…"))
                        .on_click(
                            cx.listener(|this, _, window, cx| {
                                this.pick_checkout_folder(window, cx)
                            }),
                        ),
                )
                .child(
                    Button::new("checkout-run")
                        .primary()
                        .icon(IconName::ArrowDown)
                        .label(lang.pick("开始检出", "Check out"))
                        .disabled(this.busy)
                        .on_click(cx.listener(|this, _, window, cx| this.run_checkout(window, cx))),
                ),
        );

    let hint = ui::empty_panel(
        IconName::FolderClosed,
        lang.pick("检出后自动打开", "Opens automatically"),
        lang.pick(
            "检出完成后，GpuiSVN 会切换到新的工作副本。",
            "GpuiSVN switches to the new working copy when checkout finishes.",
        ),
        p,
    );

    h_flex()
        .size_full()
        .gap_4()
        .p_4()
        .items_start()
        .child(form)
        .child(div().flex_1().h(px(360.)).child(hint))
        .into_any_element()
}

fn field(label: &str, control: impl IntoElement, p: &Palette) -> AnyElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.on_surface_variant)
                .child(SharedString::from(label.to_string())),
        )
        .child(control)
        .into_any_element()
}

#[allow(dead_code)]
fn unused(_window: &mut Window) {}
