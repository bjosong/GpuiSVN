use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, h_flex, v_flex, Icon, IconName, Sizable as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::AppView;
use crate::remote::ROOT;
use crate::ui::Palette;

/// 检出前的远端仓库浏览浮层：懒加载目录树，只允许选中目录。
pub fn render(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(browse) = this.remote_browse.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let rows = browse.rows();
    let root_loading = browse.loading.contains(ROOT);
    let selected_url = browse
        .selected
        .as_ref()
        .map(|path| browse.url_for(path))
        .unwrap_or_default();

    let mut tree = v_flex().gap_1();
    for row in &rows {
        let folder_name = row.name.clone();
        let toggle_path = row.path.clone();
        let row_path = row.path.clone();
        let directory = row.directory;
        let selected = browse.selected.as_deref() == Some(row.path.as_str());
        let icon = if row.loading {
            Icon::new(IconName::Loader)
                .with_size(px(14.))
                .text_color(p.on_surface_variant)
                .into_any_element()
        } else if row.directory {
            Icon::new(if row.expanded {
                IconName::ChevronDown
            } else {
                IconName::ChevronRight
            })
            .with_size(px(14.))
            .text_color(p.on_surface_variant)
            .into_any_element()
        } else {
            div().w(px(14.)).into_any_element()
        };
        let marker = if row.directory {
            Icon::new(if row.expanded {
                IconName::FolderOpen
            } else {
                IconName::Folder
            })
            .with_size(px(14.))
            .text_color(p.primary)
            .into_any_element()
        } else {
            div().w(px(14.)).into_any_element()
        };
        // 箭头热区和名称热区分开摆放：GPUI 的点击会沿父级冒泡，嵌套两个处理器会互相抵消。
        let toggle = div()
            .id(SharedString::from(format!("remote-toggle-{toggle_path}")))
            .w(px(18.))
            .flex()
            .items_center()
            .justify_center()
            .when(directory, |el| {
                el.cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_remote_dir(toggle_path.clone(), cx)
                    }))
            })
            .child(icon);
        let label = div()
            .id(SharedString::from(format!("remote-name-{row_path}")))
            .flex_1()
            .flex()
            .items_center()
            .gap_1p5()
            .overflow_hidden()
            .when(directory, |el| {
                el.cursor_pointer().on_click(
                    cx.listener(move |this, _, _, cx| this.open_remote_dir(row_path.clone(), cx)),
                )
            })
            .child(marker)
            .child(
                div()
                    .text_sm()
                    .when(!directory, |el| el.text_color(p.on_surface_variant))
                    .child(SharedString::from(folder_name)),
            );
        tree = tree.child(
            div()
                .w_full()
                .flex()
                .items_center()
                .py_0p5()
                .pl(px(4. + row.depth as f32 * 14.))
                .pr_2()
                .rounded(px(6.))
                .when(selected, |el| el.bg(p.surface_container))
                .child(toggle)
                .child(label),
        );
    }

    let body = if let Some(error) = &browse.error {
        v_flex()
            .gap_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(p.warning)
            .child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::CircleAlert)
                            .with_size(px(16.))
                            .text_color(p.warning),
                    )
                    .child(
                        div()
                            .text_sm()
                            .child(lang.pick("读取仓库失败", "Could not read the repository")),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .font_family("Menlo")
                    .child(SharedString::from(error.clone())),
            )
            .child(
                h_flex().justify_end().child(
                    Button::new("remote-retry")
                        .small()
                        .outline()
                        .label(lang.pick("重试", "Retry"))
                        .on_click(cx.listener(|this, _, _, cx| this.retry_remote_browse(cx))),
                ),
            )
            .into_any_element()
    } else if root_loading && rows.is_empty() {
        h_flex()
            .items_center()
            .gap_2()
            .p_3()
            .child(
                Icon::new(IconName::Loader)
                    .with_size(px(16.))
                    .text_color(p.on_surface_variant),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(p.on_surface_variant)
                    .child(lang.pick("正在读取仓库…", "Reading the repository…")),
            )
            .into_any_element()
    } else if rows.is_empty() {
        div()
            .p_3()
            .text_sm()
            .text_color(p.on_surface_variant)
            .child(lang.pick("该仓库没有可浏览的条目", "This repository has no entries"))
            .into_any_element()
    } else {
        div()
            .id("remote-browse-tree")
            .max_h(px(320.))
            .overflow_y_scroll()
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .p_2()
            .child(tree)
            .into_any_element()
    };

    let has_selection = !selected_url.is_empty();
    let selected_label = if selected_url.is_empty() {
        lang.pick("尚未选择目录", "No folder selected").to_string()
    } else {
        selected_url.clone()
    };
    let mut card = v_flex()
        .w(px(620.))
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
                    Icon::new(IconName::Network)
                        .with_size(px(20.))
                        .text_color(p.primary),
                )
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(lang.pick("浏览仓库", "Browse repository").to_string()),
                )
                .child(div().flex_1())
                .child(
                    Button::new("remote-close")
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .tooltip(lang.pick("关闭", "Close"))
                        .on_click(cx.listener(|this, _, _, cx| this.close_remote_browse(cx))),
                ),
        )
        .child(
            div()
                .text_xs()
                .font_family("Menlo")
                .overflow_hidden()
                .child(SharedString::from(
                    if browse.root.is_empty() {
                        lang.pick("正在解析仓库地址…", "Resolving the repository root…")
                    } else {
                        &browse.root
                    }
                    .to_string(),
                )),
        )
        .child(body)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .font_family("Menlo")
                        .overflow_hidden()
                        .child(SharedString::from(selected_label)),
                )
                .child(
                    Button::new("remote-cancel")
                        .ghost()
                        .small()
                        .label(lang.pick("取消", "Cancel"))
                        .on_click(cx.listener(|this, _, _, cx| this.close_remote_browse(cx))),
                )
                .child(
                    Button::new("remote-confirm")
                        .primary()
                        .small()
                        .label(lang.pick("选用此目录", "Use this folder"))
                        .disabled(!has_selection)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.confirm_remote_browse(window, cx)
                        })),
                ),
        );

    if !browse.loading.is_empty() && browse.error.is_none() && !root_loading {
        card = card.child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(lang.pick("部分目录仍在加载…", "Some folders are still loading…")),
        );
    }

    div()
        .id("remote-browse-overlay")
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
