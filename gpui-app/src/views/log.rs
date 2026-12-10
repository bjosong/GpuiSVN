use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::date_picker::DatePicker;
use gpui_kit::component::diff::Diff;
use gpui_kit::component::input::Input;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{
    button::Button, h_resizable, resizable_panel, v_resizable, IconName, Sizable as _,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::prelude::FluentBuilder as _;

use crate::app::{AppView, LOG_PAGE_SIZES, LOG_ROW_MIN_HEIGHT};
use crate::model;
use crate::ui::{self, badge, Palette};

pub fn render(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    if this.current_path.is_none() {
        return super::no_workspace(this, cx, p);
    }
    let lang = this.lang();

    let header = h_flex()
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
                .child(lang.pick("提交日志", "Commit log")),
        )
        .child(badge(
            this.logs.len().to_string(),
            p.surface_container_high,
            p.on_surface_variant,
        ))
        .child(div().flex_1())
        .child(if this.log_loading {
            h_flex()
                .gap_1()
                .items_center()
                .text_xs()
                .text_color(p.muted)
                .child(Spinner::new().xsmall().color(p.on_surface_variant.into()))
                .child(lang.pick("正在读取日志…", "Loading log…"))
        } else {
            h_flex()
        })
        .child(
            Button::new("log-refresh")
                .ghost()
                .small()
                .icon(IconName::RefreshCw)
                .tooltip(lang.pick("刷新", "Refresh"))
                .disabled(this.log_loading)
                .on_click(cx.listener(|this, _, _, cx| this.load_logs(cx))),
        );

    let filters = h_flex()
        .min_h(px(48.))
        .flex_none()
        .flex_wrap()
        .items_center()
        .gap_2()
        .py_1()
        .px_4()
        .bg(p.surface_lowest)
        .border_b_1()
        .border_color(p.outline_variant)
        .child(filter_label(lang.pick("关键词", "Keyword"), p))
        .child(Input::new(&this.log_keyword).small().w(px(180.)))
        .child(filter_label(lang.pick("作者", "Author"), p))
        .child(Input::new(&this.log_author).small().w(px(120.)))
        .child(filter_label(lang.pick("开始", "From"), p))
        .child(
            DatePicker::new(&this.log_date_from)
                .small()
                .cleanable(true)
                .placeholder(lang.pick("不限", "Any"))
                .w(px(150.)),
        )
        .child(filter_label(lang.pick("结束", "To"), p))
        .child(
            DatePicker::new(&this.log_date_to)
                .small()
                .cleanable(true)
                .placeholder(lang.pick("不限", "Any"))
                .w(px(150.)),
        )
        .child(div().flex_1())
        .child(
            Button::new("log-query")
                .primary()
                .small()
                .icon(IconName::Search)
                .label(lang.pick("查询", "Search"))
                .disabled(this.log_loading)
                .on_click(cx.listener(|this, _, _, cx| this.load_logs(cx))),
        )
        .child(
            Button::new("log-reset")
                .ghost()
                .small()
                .icon(IconName::Close)
                .tooltip(lang.pick("清空筛选条件", "Clear filters"))
                .disabled(this.log_loading)
                .on_click(cx.listener(|this, _, window, cx| this.reset_log_filters(window, cx))),
        );

    let count = this.logs.len();
    let page = this.log_page;
    let page_size = this.log_page_size();
    if std::env::var_os("GPUISVN_DEBUG").is_some() {
        eprintln!("[gpuisvn] log page {} rows {count} / {page_size}", page + 1);
    }

    let scroll = this.log_scroll.clone();
    let list = if count == 0 {
        div()
            .flex_1()
            .min_h(px(0.))
            .child(ui::empty_panel(
                IconName::FileText,
                if this.log_loading {
                    lang.pick("正在读取日志…", "Loading log…")
                } else {
                    lang.pick("暂无日志", "No revisions")
                },
                lang.pick(
                    "填写筛选条件后点击查询，从仓库读取提交记录。",
                    "Set filters and run a query to read revisions from the repository.",
                ),
                p,
            ))
            .into_any_element()
    } else {
        let mut rows = v_flex();
        for index in 0..count {
            let entry = this.logs[index].clone();
            rows = rows.child(log_row(this, index, &entry, p, cx));
        }
        let veil: Hsla = p.surface_low.into();
        div()
            .relative()
            .flex_1()
            .min_h(px(0.))
            .child(
                v_flex()
                    .id("log-list-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&scroll)
                    .child(rows),
            )
            // The bar is pinned to the list's own box rather than to the scrolled
            // content, so its track stays put and only the thumb travels.
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::new(&scroll)
                        .axis(ScrollbarAxis::Vertical)
                        .viewport_from_layout(),
                ),
            )
            // Keep the rows already read on screen, dimmed, while the next page loads.
            .when(this.log_loading, |this| {
                this.child(
                    h_flex()
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full()
                        .items_center()
                        .justify_center()
                        .bg(Hsla { a: 0.72, ..veil })
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .child(Spinner::new().small().color(p.primary.into()))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.on_surface_variant)
                                        .child(lang.pick("正在读取日志…", "Loading log…")),
                                ),
                        ),
                )
            })
            .into_any_element()
    };

    let mut pager = h_flex()
        .h(px(38.))
        .flex_none()
        .items_center()
        .gap_1()
        .px_3()
        .border_t_1()
        .border_color(p.outline_variant)
        .child(
            Button::new("log-prev")
                .ghost()
                .xsmall()
                .icon(IconName::ChevronLeft)
                .tooltip(lang.pick("上一页", "Previous page"))
                .disabled(this.log_loading || page == 0)
                .on_click(cx.listener(|this, _, _, cx| this.log_prev_page(cx))),
        )
        .child(
            Button::new("log-next")
                .ghost()
                .xsmall()
                .icon(IconName::ChevronRight)
                .tooltip(lang.pick("下一页", "Next page"))
                .disabled(this.log_loading || !this.log_has_more)
                .on_click(cx.listener(|this, _, _, cx| this.log_next_page(cx))),
        )
        .child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(SharedString::from(if lang == crate::i18n::Lang::ZhCn {
                    format!("第 {} 页 · 本页 {} 条", page + 1, count)
                } else {
                    format!("Page {} · {} rows", page + 1, count)
                })),
        )
        .child(div().flex_1())
        .child(
            div()
                .text_xs()
                .text_color(p.muted)
                .child(SharedString::from(lang.pick("每页", "Per page"))),
        );

    for size in LOG_PAGE_SIZES {
        pager = pager.child(
            Button::new(SharedString::from(format!("log-page-size-{size}")))
                .ghost()
                .xsmall()
                .label(SharedString::from(size.to_string()))
                .tooltip(SharedString::from(if lang == crate::i18n::Lang::ZhCn {
                    format!("每页 {size} 条")
                } else {
                    format!("{size} rows per page")
                }))
                .toggled(page_size == size)
                .disabled(this.log_loading)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_log_page_size(size, cx);
                })),
        );
    }

    let detail = log_detail(this, window, cx, p);

    // The split starts out even; give the list a third of the width once the
    // group has been laid out and knows how wide it is.
    if !this.log_split_ready.get() {
        let state = this.log_split.clone();
        let ready = this.log_split_ready.clone();
        window.defer(cx, move |window, cx| {
            if ready.get() {
                return;
            }
            let container = state.read(cx).container_size();
            if container <= px(0.) {
                return;
            }
            ready.set(true);
            state.update(cx, |state, cx| {
                state.resize_panel(0, container / 3., window, cx)
            });
        });
    }
    let split = this.log_split.clone();

    v_flex()
        .size_full()
        .child(header)
        .child(filters)
        .child(
            div().flex_1().min_h(px(0.)).child(
                h_resizable("log-split")
                    .with_state(&split)
                    .child(
                        resizable_panel().size_range(px(320.)..px(1200.)).child(
                            v_flex()
                                .size_full()
                                .bg(p.surface_low)
                                .child(list)
                                .child(pager),
                        ),
                    )
                    .child(resizable_panel().child(detail)),
            ),
        )
        .into_any_element()
}

fn filter_label(label: &'static str, p: &Palette) -> AnyElement {
    div()
        .text_xs()
        .text_color(p.muted)
        .child(SharedString::from(label))
        .into_any_element()
}

fn log_row(
    this: &mut AppView,
    index: usize,
    entry: &svn_core::SvnLogEntry,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let selected = this.log_selected == Some(index);
    let mut row = v_flex()
        .id(format!("log-row-{index}"))
        .cursor_pointer()
        .flex_none()
        .gap_1()
        .min_h(px(LOG_ROW_MIN_HEIGHT))
        .overflow_hidden()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(p.outline_variant);
    if selected {
        row = row.bg(p.primary_container);
    }
    row.child(
        h_flex()
            .items_center()
            .gap_2()
            .child(badge(
                format!("r{}", entry.revision),
                p.primary_container,
                p.on_primary_container,
            ))
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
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
    .child(
        div()
            .text_sm()
            .whitespace_nowrap()
            .overflow_hidden()
            .text_ellipsis()
            .child(SharedString::from(flatten_log_message(&entry.message))),
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        if this.log_selected != Some(index) {
            // The preview followed the previous revision, so it must go.
            this.clear_log_diff();
        }
        this.log_selected = Some(index);
        cx.notify();
    }))
    .into_any_element()
}

/// Commit message collapsed onto a single line; the row clips it with an ellipsis.
fn flatten_log_message(message: &str) -> String {
    message.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn log_detail(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let lang = this.lang();
    let Some(entry) = this
        .log_selected
        .and_then(|index| this.logs.get(index))
        .cloned()
    else {
        return v_flex()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .child(ui::empty_panel(
                IconName::FileText,
                lang.pick("选择一条提交记录", "Select a revision"),
                lang.pick(
                    "右侧展示提交说明与变更路径。",
                    "Revision details and changed paths are shown here.",
                ),
                p,
            ))
            .into_any_element();
    };

    let mut details = v_flex().gap_2().p_4();
    details = details
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .child(format!("r{}", entry.revision)),
        )
        .child(
            h_flex()
                .gap_3()
                .text_xs()
                .text_color(p.muted)
                .child(SharedString::from(format!("{}", entry.author)))
                .child(SharedString::from(model::format_log_date(&entry.date))),
        )
        .child(
            div()
                .rounded(px(8.))
                .border_1()
                .border_color(p.outline_variant)
                .bg(p.surface_lowest)
                .p_3()
                .text_sm()
                .child(SharedString::from(if entry.message.trim().is_empty() {
                    lang.pick("（无提交说明）", "(no commit message)")
                        .to_string()
                } else {
                    entry.message.clone()
                })),
        );

    if !entry.changed_paths.is_empty() {
        let export_revision = entry.revision;
        details = details
            .child(
                h_flex()
                    .items_center()
                    .justify_between()
                    .child(super::section_title(
                        lang.pick("变更路径", "Changed paths"),
                        p,
                    ))
                    .child(
                        Button::new(SharedString::from(format!(
                            "log-export-revision-{export_revision}"
                        )))
                        .ghost()
                        .xsmall()
                        .icon(IconName::ArrowDown)
                        .label(lang.pick("导出此修订的变更", "Export this revision"))
                        .disabled(this.busy)
                        .tooltip(lang.pick(
                            "只导出本次修订碰过的路径，不会改动工作副本",
                            "Exports only the paths this revision touched, leaving the copy intact",
                        ))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.export_revision_changes(export_revision, window, cx);
                            },
                        )),
                    ),
            )
            .child(div().text_xs().text_color(p.muted).child(lang.pick(
                "点击路径查看该次提交的文本对比。",
                "Pick a path to compare its text in this revision.",
            )));
        let mut paths = v_flex().gap_1();
        for path in entry.changed_paths.iter().take(300) {
            let active = this
                .log_diff_request
                .as_ref()
                .is_some_and(|(revision, target)| {
                    *revision == entry.revision && target == &path.path
                });
            let revision = entry.revision;
            let repo_path = path.path.clone();
            // 删除的文件用上一个版本作为 peg，否则路径在提交后不存在。
            let peg_rev = if path.action == "D" {
                revision.saturating_sub(1)
            } else {
                revision
            };
            let blame_target = format!("^/{}@{peg_rev}", repo_path.trim_start_matches('/'));
            paths = paths.child(
                h_flex()
                    .id(SharedString::from(format!(
                        "log-change-{revision}-{}",
                        path.path
                    )))
                    .gap_2()
                    .px_2()
                    .py(px(3.))
                    .rounded(px(6.))
                    .cursor_pointer()
                    .text_xs()
                    .when(active, |this| this.bg(p.surface_container_high))
                    .hover(|this| this.bg(p.surface_container))
                    .child(badge(
                        path.action.clone(),
                        p.surface_container_high,
                        p.on_surface_variant,
                    ))
                    .child(
                        div()
                            .flex_1()
                            .overflow_hidden()
                            .text_color(if active {
                                p.on_surface
                            } else {
                                p.on_surface_variant
                            })
                            .child(SharedString::from(path.path.clone())),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "log-blame-{revision}-{}",
                            path.path
                        )))
                        .ghost()
                        .xsmall()
                        .icon(IconName::User)
                        .tooltip(lang.pick("追溯此文件", "Blame this file"))
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.open_blame(blame_target.clone(), window, cx);
                            },
                        )),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_log_change(revision, repo_path.clone(), cx);
                    })),
            );
        }
        details = details.child(paths);
    }

    let detail_body = div()
        .id("log-detail-scroll")
        .flex_1()
        .h_full()
        .min_w(px(0.))
        .overflow_y_scroll()
        .child(details)
        .into_any_element();

    // Half the pane goes to the diff once opened; the user can drag it after.
    if !this.log_detail_split_ready.get() {
        let state = this.log_detail_split.clone();
        let ready = this.log_detail_split_ready.clone();
        window.defer(cx, move |window, cx| {
            if ready.get() {
                return;
            }
            let container = state.read(cx).container_size();
            if container <= px(0.) {
                return;
            }
            ready.set(true);
            state.update(cx, |state, cx| {
                state.resize_panel(0, container * 0.5, window, cx)
            });
        });
    }

    let diff = log_diff_pane(this, window, cx, p);
    let split = this.log_detail_split.clone();

    v_resizable("log-detail-split")
        .with_state(&split)
        .child(
            resizable_panel()
                .size_range(px(120.)..px(1600.))
                .child(detail_body),
        )
        .child(resizable_panel().child(diff))
        .into_any_element()
}

/// Text diff of the changed path picked in the selected revision, compared
/// across the revision itself so deleted files are covered too.
fn log_diff_pane(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let lang = this.lang();
    let mut header = h_flex()
        .h(px(34.))
        .flex_none()
        .items_center()
        .gap_2()
        .px_4()
        .border_t_1()
        .border_color(p.outline_variant)
        .bg(p.surface_low);

    header = match this.log_diff_request.clone() {
        Some((revision, path)) => header
            .child(badge(
                format!("r{revision}"),
                p.surface_container_high,
                p.on_surface_variant,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_xs()
                    .text_color(p.on_surface_variant)
                    .child(SharedString::from(path)),
            ),
        None => header.child(
            div()
                .text_xs()
                .text_color(p.muted)
                .child(lang.pick("文本对比", "Text diff")),
        ),
    };

    if this.log_diff.is_some()
        && this.cfg.diff_tool_preset != "none"
        && crate::svn_bridge::diff_tool_available(
            &this.cfg.diff_tool_preset,
            &this.cfg.diff_tool_path,
        )
    {
        header = header.child(
            Button::new("log-diff-external")
                .ghost()
                .xsmall()
                .icon(IconName::ArrowRight)
                .label(lang.pick("外部比对", "Compare"))
                .tooltip(SharedString::from(this.diff_tool_tooltip()))
                .on_click(cx.listener(|this, _, _, cx| this.open_external_log_diff(cx))),
        );
    }

    if this.cfg.experimental_features && this.log_diff_state.is_some() {
        header = header.child(
            Button::new("log-diff-split-toggle")
                .ghost()
                .xsmall()
                .label(if this.log_diff_split {
                    lang.pick("行内", "Unified")
                } else {
                    lang.pick("并排", "Split")
                })
                .tooltip(lang.pick(
                    "切换并排 / 行内差异视图",
                    "Toggle split / unified diff view",
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    let split = !this.log_diff_split;
                    this.set_log_diff_split(split, cx);
                })),
        );
    }

    let scroll = this.log_diff_scroll.clone();
    let mut body = v_flex()
        .id("log-diff-scroll")
        .size_full()
        .p_2()
        .font_family("Menlo");
    // 实验性 Diff 组件自带滚动条，外层再叠一条会与各页位置不一致。
    let mut diff_owns_scrollbar = false;

    if this.log_diff_request.is_none() {
        body = body.child(div().p_3().text_sm().text_color(p.muted).child(lang.pick(
            "选择上方的变更路径查看文本对比。",
            "Pick a changed path above to see its text diff.",
        )));
    } else if this.log_diff_loading {
        body = body.child(
            h_flex()
                .gap_2()
                .items_center()
                .p_3()
                .child(Spinner::new().xsmall().color(p.primary.into()))
                .child(
                    div()
                        .text_sm()
                        .text_color(p.muted)
                        .child(lang.pick("正在读取差异…", "Loading diff…")),
                )
                .child(
                    Button::new("log-diff-cancel")
                        .ghost()
                        .xsmall()
                        .label(lang.pick("取消", "Cancel"))
                        .tooltip(lang.pick("停止正在计算的 svn diff", "Stop the running svn diff"))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_log_diff(cx))),
                ),
        );
    } else if let Some(error) = &this.log_diff_error {
        body = body.child(
            div()
                .p_3()
                .text_sm()
                .text_color(p.error)
                .child(SharedString::from(error.clone())),
        );
    } else if this.log_diff_binary {
        body = body.child(div().p_3().text_sm().text_color(p.muted).child(lang.pick(
            "二进制文件不提供文本对比，可用右上角「外部比对」查看。",
            "Binary files have no textual diff; use \u{201c}Compare\u{201d} to inspect them externally.",
        )));
    } else if let Some(image) = this.log_diff_image.clone() {
        body = body.child(
            div().flex_1().min_h(px(0.)).p_3().child(
                img(ImageSource::Image(image))
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            ),
        );
    } else if let Some(diff) = &this.log_diff {
        if diff.truncated {
            body = body.child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(p.error)
                    .child(SharedString::from(diff.diff.clone())),
            );
        } else if diff.diff.trim().is_empty() {
            body = body.child(div().p_3().text_sm().text_color(p.muted).child(lang.pick(
                "没有文本差异（可能是二进制文件或仅属性变更）。",
                "No textual diff (binary file or property-only change).",
            )));
        } else if let Some(state) = this.log_diff_state.clone() {
            diff_owns_scrollbar = true;
            body = body.child(Diff::new(&state).flex_1().min_h(px(0.)));
        } else {
            let count = diff.line_offsets.len();
            let content_width =
                super::workspace::diff_content_width(&diff.diff, &diff.line_offsets, window);
            body = body.child(super::workspace::virtual_diff_list(
                "log-diff-lines",
                count,
                AppView::log_diff_line,
                &scroll,
                &this.log_diff_h_scroll,
                content_width,
                *p,
                cx,
            ));
        }
    }

    v_flex()
        .size_full()
        .min_w(px(0.))
        .bg(p.surface_lowest)
        .child(header)
        .child(div().relative().flex_1().min_h(px(0.)).child(body).when(
            !diff_owns_scrollbar,
            |this| {
                this.child(
                    div().absolute().inset_0().child(
                        Scrollbar::new(&scroll)
                            .axis(ScrollbarAxis::Vertical)
                            .viewport_from_layout(),
                    ),
                )
            },
        ))
        .into_any_element()
}
