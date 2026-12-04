use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, IconName, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
use crate::ui::{self, Palette};

pub fn render(
    this: &mut AppView,
    _window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    if this.current_path.is_none() {
        return super::no_workspace(this, cx, p);
    }
    let lang = this.lang();

    let toolbar = h_flex()
        .h(px(52.))
        .flex_none()
        .items_center()
        .gap_2()
        .px_4()
        .bg(p.surface_lowest)
        .border_b_1()
        .border_color(p.outline_variant)
        .child(
            div()
                .text_base()
                .font_weight(FontWeight::SEMIBOLD)
                .child(lang.pick("逐行追溯", "Line blame")),
        )
        .child(div().flex_1())
        .child(Input::new(&this.blame_file).small().w(px(320.)))
        .child(
            Button::new("blame-browse")
                .ghost()
                .small()
                .label(lang.pick("浏览", "Browse"))
                .on_click(cx.listener(|this, _, window, cx| this.pick_blame_file(window, cx))),
        )
        .child(
            Button::new("blame-run")
                .primary()
                .small()
                .label(lang.pick("追溯", "Blame"))
                .disabled(this.blame_loading)
                .on_click(cx.listener(|this, _, _, cx| this.run_blame(cx))),
        );

    let body = if this.blame_loading {
        ui::empty_panel(
            IconName::Loader,
            lang.pick("正在读取逐行信息…", "Loading blame…"),
            lang.pick("这可能需要几秒钟。", "This may take a few seconds."),
            p,
        )
    } else if this.blame_lines.is_empty() {
        ui::empty_panel(
            IconName::User,
            lang.pick("输入文件路径或点击浏览开始追溯", "Enter a file path or browse"),
            lang.pick(
                "可填写工作副本内的相对路径，如 src/main.rs；也可从日志或工作区直接跳转。",
                "Use a workspace-relative path such as src/main.rs, or jump here from the log or workspace.",
            ),
            p,
        )
    } else {
        let palette = *p;
        let count = this.blame_lines.len();
        div()
            .size_full()
            .child(
                uniform_list(
                    "blame-line-list",
                    count,
                    cx.processor(
                        move |this: &mut AppView,
                              range: std::ops::Range<usize>,
                              _window: &mut Window,
                              _cx: &mut Context<AppView>| {
                            let lines = this.blame_lines.clone();
                            let mut rows = Vec::with_capacity(range.len());
                            for index in range {
                                let Some(line) = lines.get(index) else {
                                    continue;
                                };
                                rows.push(blame_row(index, line, &palette));
                            }
                            rows
                        },
                    ),
                )
                .with_sizing_behavior(ListSizingBehavior::Infer),
            )
            .into_any_element()
    };

    v_flex()
        .size_full()
        .child(toolbar)
        .child(div().flex_1().min_h(px(0.)).child(body))
        .into_any_element()
}

fn blame_row(index: usize, line: &svn_core::svn::BlameLine, p: &Palette) -> AnyElement {
    h_flex()
        .gap_2()
        .items_center()
        .px_3()
        .h(px(24.))
        .border_b_1()
        .border_color(p.outline_variant)
        .text_xs()
        .child(
            div()
                .w(px(70.))
                .text_color(p.primary)
                .child(format!("r{}", line.revision)),
        )
        .child(
            div()
                .w(px(120.))
                .overflow_hidden()
                .text_color(p.muted)
                .child(SharedString::from(line.author.clone())),
        )
        .child(
            div()
                .flex_1()
                .overflow_hidden()
                .font_family("Menlo")
                .child(SharedString::from(line.line.clone())),
        )
        .id(format!("blame-{index}"))
        .into_any_element()
}
