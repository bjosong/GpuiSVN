use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, Icon, IconName, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
use crate::model;
use crate::ui::{self, badge, Palette};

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
    let total = this.incoming.as_ref().map(|state| state.total).unwrap_or(0);
    let revision = this
        .incoming
        .as_ref()
        .map(|state| state.revision)
        .unwrap_or(0);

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
                .child(lang.pick("更新工作副本", "Update working copy")),
        )
        .child(badge(
            format!("{total}"),
            p.status_modified_bg,
            p.status_modified_fg,
        ))
        .child(div().text_xs().text_color(p.muted).child(if revision > 0 {
            format!("r{revision}")
        } else {
            String::new()
        }))
        .child(div().flex_1())
        .child(
            Button::new("update-check")
                .ghost()
                .small()
                .icon(IconName::RefreshCw)
                .label(lang.pick("检查更新", "Check"))
                .disabled(this.update_loading)
                .on_click(cx.listener(|this, _, _, cx| this.load_incoming(cx))),
        )
        .child(
            Button::new("update-run")
                .primary()
                .small()
                .icon(IconName::ArrowDown)
                .label(lang.pick("立即更新", "Update now"))
                .disabled(this.busy || this.update_loading)
                .on_click(cx.listener(|this, _, _, cx| this.run_update(cx))),
        );

    let left = if this.update_loading {
        ui::empty_panel(
            IconName::Loader,
            lang.pick("正在检查更新…", "Checking for updates…"),
            lang.pick(
                "正在比较工作副本与仓库。",
                "Comparing the working copy with the repository.",
            ),
            p,
        )
    } else if this.incoming.is_none() || total == 0 {
        ui::empty_panel(
            IconName::CircleCheck,
            lang.pick("已是最新", "Up to date"),
            lang.pick(
                "没有需要从仓库合并的提交。",
                "No incoming revisions to merge from the repository.",
            ),
            p,
        )
    } else {
        let palette = *p;
        let logs = this
            .incoming
            .as_ref()
            .map(|state| state.logs.clone())
            .unwrap_or_default();
        let count = logs.len();
        if count == 0 {
            ui::empty_panel(
                IconName::Inbox,
                lang.pick("待更新", "Incoming"),
                format!("{total}"),
                p,
            )
        } else {
            div()
                .size_full()
                .child(
                    uniform_list(
                        "incoming-log-list",
                        count,
                        cx.processor(
                            move |_this: &mut AppView,
                                  range: std::ops::Range<usize>,
                                  _window: &mut Window,
                                  _cx: &mut Context<AppView>| {
                                let mut rows = Vec::with_capacity(range.len());
                                for index in range {
                                    let Some(entry) = logs.get(index) else {
                                        continue;
                                    };
                                    rows.push(incoming_row(index, entry, &palette));
                                }
                                rows
                            },
                        ),
                    )
                    .with_sizing_behavior(ListSizingBehavior::Infer),
                )
                .into_any_element()
        }
    };

    let right = update_result_panel(this, p);

    v_flex()
        .size_full()
        .child(toolbar)
        .child(
            h_flex()
                .flex_1()
                .min_h(px(0.))
                .child(
                    div()
                        .w(px(520.))
                        .h_full()
                        .flex_none()
                        .border_r_1()
                        .border_color(p.outline_variant)
                        .bg(p.surface_low)
                        .child(left),
                )
                .child(right),
        )
        .into_any_element()
}

fn incoming_row(_index: usize, entry: &svn_core::SvnLogEntry, p: &Palette) -> AnyElement {
    let short: String = entry
        .message
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(90)
        .collect();
    v_flex()
        .gap_1()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(p.outline_variant)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(badge(
                    format!("r{}", entry.revision),
                    p.status_modified_bg,
                    p.status_modified_fg,
                ))
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(p.muted)
                        .child(SharedString::from(entry.author.clone())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(SharedString::from(model::format_log_date(&entry.date))),
                ),
        )
        .child(div().text_sm().child(SharedString::from(short)))
        .into_any_element()
}

fn update_result_panel(this: &mut AppView, p: &Palette) -> AnyElement {
    let lang = this.lang();
    let Some(result) = &this.update_result else {
        return v_flex()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .child(ui::empty_panel(
                IconName::ArrowDown,
                lang.pick("更新结果", "Update result"),
                lang.pick(
                    "执行更新后，这里会列出实际变更的文件。",
                    "Files changed by the update are listed here.",
                ),
                p,
            ))
            .into_any_element();
    };

    let mut body = v_flex().gap_2().p_4();
    body = body
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(badge(
                    if result.success { "OK" } else { "!" },
                    if result.success {
                        p.status_added_bg
                    } else {
                        p.status_error_bg
                    },
                    if result.success {
                        p.status_added_fg
                    } else {
                        p.status_error_fg
                    },
                ))
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(lang.pick("更新完成", "Update complete")),
                ),
        )
        .child(super::section_title(
            format!(
                "{} ({})",
                lang.pick("变更文件", "Changed files"),
                result.files.len()
            ),
            p,
        ));

    if result.files.is_empty() {
        body = body.child(
            div()
                .text_sm()
                .text_color(p.muted)
                .child(lang.pick("没有文件变更。", "No files changed.")),
        );
    } else {
        let mut list = v_flex().gap_1();
        for file in result.files.iter().take(600) {
            list = list.child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .text_xs()
                    .child(badge(
                        file.action.clone(),
                        p.surface_container_high,
                        p.on_surface_variant,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .text_color(p.on_surface_variant)
                            .child(SharedString::from(file.path.clone())),
                    )
                    .child(
                        div()
                            .text_color(p.muted)
                            .child(format!("r{} → r{}", file.old_revision, file.new_revision)),
                    ),
            );
        }
        body = body.child(list);
    }

    if let Some(warning) = &result.warning {
        body = body.child(
            h_flex()
                .gap_1()
                .items_center()
                .text_xs()
                .text_color(p.warning)
                .child(Icon::new(IconName::TriangleAlert).xsmall())
                .child(SharedString::from(warning.clone())),
        );
    }

    div()
        .id("update-result-scroll")
        .flex_1()
        .h_full()
        .min_w(px(0.))
        .overflow_y_scroll()
        .child(body)
        .into_any_element()
}
