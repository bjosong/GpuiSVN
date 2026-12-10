use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::diff::Diff;
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, Icon, IconName, Sizable as _};
use gpui_kit::component::{h_flex, h_resizable, resizable_panel, v_flex, v_resizable};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{incoming_diff_request, updated_diff_request, AppView, UpdateFilesTab};
use crate::i18n::Lang;
use crate::model;
use crate::ui::{self, badge, Palette};

/// 版本行两行文字加内边距的高度，虚拟列表用第一行量出的高度铺其余行。
const INCOMING_ROW_HEIGHT: f32 = 58.;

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

    // 左栏默认宽度与工作区页一致：内容区宽度的 1/3，仅作首帧初始值，之后由拖拽维护。
    let content_width = window.bounds().size.width - px(this.cfg.sidebar_width);
    let left_default = (content_width / 3.).clamp(px(320.), px(1200.));
    let left = resizable_panel()
        .size(left_default)
        .size_range(px(320.)..px(1400.))
        .child(
            div()
                .size_full()
                .bg(p.surface_low)
                .child(incoming_column(this, cx, p)),
        );

    v_flex()
        .size_full()
        .child(toolbar)
        .child(
            div().flex_1().min_h(px(0.)).child(
                h_resizable("update-split").child(left).child(
                    resizable_panel()
                        .size_range(px(360.)..Pixels::MAX)
                        .child(right_column(this, window, cx, p)),
                ),
            ),
        )
        .into_any_element()
}

/// 左栏：待更新版本列表，点选后右栏上方列出该版本的变更路径。
fn incoming_column(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let lang = this.lang();
    if this.update_loading {
        return ui::empty_panel(
            IconName::Loader,
            lang.pick("正在检查更新…", "Checking for updates…"),
            lang.pick(
                "正在比较工作副本与仓库。",
                "Comparing the working copy with the repository.",
            ),
            p,
        );
    }
    let count = this
        .incoming
        .as_ref()
        .filter(|state| state.total > 0)
        .map(|state| state.logs.len())
        .unwrap_or(0);
    if count == 0 {
        let total = this.incoming.as_ref().map(|state| state.total).unwrap_or(0);
        if total == 0 {
            return ui::empty_panel(
                IconName::CircleCheck,
                lang.pick("已是最新", "Up to date"),
                lang.pick(
                    "没有需要从仓库合并的提交。",
                    "No incoming revisions to merge from the repository.",
                ),
                p,
            );
        }
        return ui::empty_panel(
            IconName::Inbox,
            lang.pick("待更新", "Incoming"),
            format!("{total}"),
            p,
        );
    }

    let hint = div()
        .flex_none()
        .px_3()
        .py_1()
        .text_xs()
        .text_color(p.muted)
        .child(lang.pick(
            "点击版本查看它的变更路径与文本差异。",
            "Pick a revision to list its changed paths.",
        ));

    // 列表按读到的日志渲染，选中状态从 AppView 上取，避免每帧复制整份日志。
    let palette = *p;
    let logs: Vec<svn_core::SvnLogEntry> = this
        .incoming
        .as_ref()
        .map(|state| state.logs.clone())
        .unwrap_or_default();
    // uniform_list 不自绘滚动条，需显式挂 Scrollbar（与差异面板同一模式）。
    let scroll = this.update_incoming_scroll.clone();
    v_flex()
        .size_full()
        .child(hint)
        .child(
            div()
                .relative()
                .flex_1()
                .min_h(px(0.))
                .overflow_hidden()
                .child(
                    uniform_list(
                        "incoming-log-list",
                        count,
                        cx.processor(
                            move |this: &mut AppView,
                                  range: std::ops::Range<usize>,
                                  _window: &mut Window,
                                  cx: &mut Context<AppView>| {
                                let mut rows = Vec::with_capacity(range.len());
                                for index in range {
                                    let Some(entry) = logs.get(index) else {
                                        continue;
                                    };
                                    rows.push(incoming_row(this, index, entry, &palette, cx));
                                }
                                rows
                            },
                        ),
                    )
                    .flex_grow_1()
                    .size_full()
                    .with_sizing_behavior(ListSizingBehavior::Auto)
                    .track_scroll(&scroll),
                )
                .child(
                    div().absolute().inset_0().child(
                        Scrollbar::new(&scroll)
                            .axis(ScrollbarAxis::Vertical)
                            .viewport_from_layout(),
                    ),
                ),
        )
        .into_any_element()
}

fn incoming_row(
    this: &AppView,
    index: usize,
    entry: &svn_core::SvnLogEntry,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let short: String = entry
        .message
        .lines()
        .next()
        .unwrap_or("")
        .chars()
        .take(90)
        .collect();
    let selected = this.incoming_selected == Some(index);
    v_flex()
        .id(format!("incoming-row-{index}"))
        .w_full()
        .flex_none()
        .min_h(px(INCOMING_ROW_HEIGHT))
        .overflow_hidden()
        .cursor_pointer()
        .gap_1()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(p.outline_variant)
        .when(selected, |this| this.bg(p.primary_container))
        .hover(|this| {
            this.bg(if selected {
                p.primary_container
            } else {
                p.surface_container
            })
        })
        .child(
            h_flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(badge(
                    format!("r{}", entry.revision),
                    if selected {
                        p.surface_container_high
                    } else {
                        p.status_modified_bg
                    },
                    if selected {
                        p.on_surface_variant
                    } else {
                        p.status_modified_fg
                    },
                ))
                // 版本清单的行高由 uniform_list 固定，任何一处换行都会压到下一行，
                // 所以这一行的每段都必须保持单行。
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .whitespace_nowrap()
                        .text_ellipsis()
                        .overflow_hidden()
                        .text_xs()
                        .text_color(p.muted)
                        .child(SharedString::from(entry.author.clone())),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_xs()
                        .text_color(p.muted)
                        .child(SharedString::from(model::format_log_date(&entry.date))),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("{}", entry.changed_paths.len())),
                ),
        )
        .child(
            div()
                .flex_none()
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .text_sm()
                .child(SharedString::from(short)),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.select_incoming(index, cx)))
        .into_any_element()
}

/// 右栏：上方是变更清单（选中版本的路径 / 更新结果），下方是文本差异。
fn right_column(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let files = files_pane(this, cx, p);
    let diff = diff_pane(this, window, cx, p);

    // 差异面板要有可读高度，首次布局后把清单压到 45%。
    if !this.update_detail_split_ready.get() {
        let state = this.update_detail_split.clone();
        let ready = this.update_detail_split_ready.clone();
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
                state.resize_panel(0, container * 0.45, window, cx)
            });
        });
    }
    let split = this.update_detail_split.clone();

    v_resizable("update-detail-split")
        .with_state(&split)
        .child(
            resizable_panel()
                .size_range(px(120.)..px(1600.))
                .child(files),
        )
        .child(resizable_panel().child(diff))
        .into_any_element()
}

fn files_pane(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let lang = this.lang();
    let tab = this.update_files_tab;
    let incoming_revision = match (this.incoming.as_ref(), this.incoming_selected) {
        (Some(state), Some(index)) => state.logs.get(index).map(|entry| entry.revision),
        _ => None,
    };
    let result_files = this.update_result.as_ref().map(|result| result.files.len());

    let mut tabs = h_flex()
        .h(px(38.))
        .flex_none()
        .items_center()
        .gap_1()
        .px_3()
        .border_b_1()
        .border_color(p.outline_variant)
        .bg(p.surface_lowest);

    if let Some(revision) = incoming_revision {
        let label = match lang {
            Lang::ZhCn => format!("待更新 r{revision}"),
            Lang::EnUs => format!("Incoming r{revision}"),
        };
        tabs = tabs.child(tab_button(
            "update-tab-incoming",
            label,
            tab == UpdateFilesTab::Incoming,
            cx,
            |this, cx| this.set_update_files_tab(UpdateFilesTab::Incoming, cx),
        ));
    }
    if let Some(count) = result_files {
        let label = match lang {
            Lang::ZhCn => format!("更新结果 ({count})"),
            Lang::EnUs => format!("Updated ({count})"),
        };
        tabs = tabs.child(tab_button(
            "update-tab-result",
            label,
            tab == UpdateFilesTab::Result,
            cx,
            |this, cx| this.set_update_files_tab(UpdateFilesTab::Result, cx),
        ));
    }
    // 只有更新结果、没有选中版本时，也不让标签栏空着。
    if incoming_revision.is_none() && result_files.is_none() {
        tabs = tabs.child(
            div()
                .flex_1()
                .text_xs()
                .text_color(p.muted)
                .child(lang.pick("变更清单", "Changed files")),
        );
    }

    v_flex()
        .size_full()
        .min_w(px(0.))
        .bg(p.surface_lowest)
        .child(tabs)
        .child(
            div()
                .id("update-files-scroll")
                .flex_1()
                .size_full()
                .overflow_y_scroll()
                .child(match tab {
                    UpdateFilesTab::Incoming => incoming_paths_body(this, p, cx),
                    UpdateFilesTab::Result => result_body(this, p, cx),
                }),
        )
        .into_any_element()
}

fn tab_button(
    id: &'static str,
    label: String,
    active: bool,
    cx: &mut Context<AppView>,
    on: impl Fn(&mut AppView, &mut Context<AppView>) + 'static,
) -> AnyElement {
    let button = Button::new(id).xsmall().label(label);
    let button = if active {
        button.primary()
    } else {
        button.ghost()
    };
    button
        .on_click(cx.listener(move |this, _, _, cx| on(this, cx)))
        .into_any_element()
}

/// 选中待更新版本的变更路径：点击任一条按该修订本身比对文本差异。
fn incoming_paths_body(this: &mut AppView, p: &Palette, cx: &mut Context<AppView>) -> AnyElement {
    let lang = this.lang();
    let entry = match (this.incoming.as_ref(), this.incoming_selected) {
        (Some(state), Some(index)) => state.logs.get(index),
        _ => None,
    };
    let Some(entry) = entry else {
        return div()
            .p_4()
            .text_sm()
            .text_color(p.muted)
            .child(lang.pick(
                "点击左侧的待更新版本查看变更路径。",
                "Pick an incoming revision to list its changed paths.",
            ))
            .into_any_element();
    };
    if entry.changed_paths.is_empty() {
        return div()
            .p_4()
            .text_sm()
            .text_color(p.muted)
            .child(lang.pick(
                "该修订没有记录变更路径。",
                "This revision recorded no changed paths.",
            ))
            .into_any_element();
    }

    // 滚动容器的交叉轴不会自动拉伸，缺少 w_full 时清单按最长路径撑宽，路径永远不折行。
    let mut body = v_flex().w_full().gap_1().p_3();
    let revision = entry.revision;
    for path in entry.changed_paths.iter().take(300) {
        let request = incoming_diff_request(revision, &path.path);
        let active = this
            .update_diff_request
            .as_ref()
            .is_some_and(|current| *current == request);
        body = body.child(change_row(
            format!("update-incoming-change-{revision}-{}", path.path),
            ChangeRow {
                action: path.action.clone(),
                path: path.path.clone(),
                trailing: String::new(),
            },
            active,
            p,
            cx,
            move |this, cx| this.open_update_diff(request.clone(), cx),
        ));
    }
    body.into_any_element()
}

/// 最近一次更新实际改动的文件：点击任一条按更新前后的两个修订比对。
fn result_body(this: &mut AppView, p: &Palette, cx: &mut Context<AppView>) -> AnyElement {
    let lang = this.lang();
    let Some(result) = &this.update_result else {
        return ui::empty_panel(
            IconName::ArrowDown,
            lang.pick("更新结果", "Update result"),
            lang.pick(
                "执行更新后，这里会列出实际变更的文件。",
                "Files changed by the update are listed here.",
            ),
            p,
        );
    };

    let mut body = v_flex().w_full().gap_2().p_3();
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
                )
                .child(div().flex_1()),
        )
        .child(super::section_title(
            lang.pick("点击文件查看差异", "Pick a file to compare"),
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
            let Some(request) = updated_diff_request(file) else {
                continue;
            };
            let active = this
                .update_diff_request
                .as_ref()
                .is_some_and(|current| *current == request);
            let label = format!("update-result-change-{}", file.path);
            let path = file.path.clone();
            let action = file.action.clone();
            let revisions = format!("r{} → r{}", file.old_revision, file.new_revision);
            list = list.child(change_row(
                label,
                ChangeRow {
                    action,
                    path,
                    trailing: revisions,
                },
                active,
                p,
                cx,
                move |this, cx| this.open_update_diff(request.clone(), cx),
            ));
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

    body.into_any_element()
}

/// 一行变更条目的内容：状态徽章 + 路径 + 可选的修订区间。
struct ChangeRow {
    action: String,
    path: String,
    trailing: String,
}

/// 一行可点击的变更条目。
fn change_row(
    id: String,
    row: ChangeRow,
    active: bool,
    p: &Palette,
    cx: &mut Context<AppView>,
    on: impl Fn(&mut AppView, &mut Context<AppView>) + 'static,
) -> AnyElement {
    change_row_content(id, row, active, p)
        .on_click(cx.listener(move |this, _, _, cx| on(this, cx)))
        .into_any_element()
}

/// 变更条目的布局本体，不含点击：长路径能否折行只取决于这里的宽度约束。
fn change_row_content(id: String, row: ChangeRow, active: bool, p: &Palette) -> Stateful<Div> {
    let ChangeRow {
        action,
        path,
        trailing,
    } = row;
    h_flex()
        .id(SharedString::from(id))
        .w_full()
        .items_start()
        .gap_2()
        .px_2()
        .py(px(3.))
        .rounded(px(6.))
        .cursor_pointer()
        .text_xs()
        .when(active, |this| this.bg(p.surface_container_high))
        .hover(|this| this.bg(p.surface_container))
        .child(badge(
            if action.is_empty() {
                "·".to_string()
            } else {
                action
            },
            p.surface_container_high,
            p.on_surface_variant,
        ))
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .text_color(if active {
                    p.on_surface
                } else {
                    p.on_surface_variant
                })
                .child(SharedString::from(path)),
        )
        .when(!trailing.is_empty(), |this| {
            this.child(div().flex_none().text_color(p.muted).child(trailing))
        })
}

fn diff_pane(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let lang = this.lang();
    let mut header = h_flex()
        .min_h(px(34.))
        .flex_none()
        .items_center()
        .gap_2()
        .py_1()
        .px_4()
        .border_t_1()
        .border_color(p.outline_variant)
        .bg(p.surface_low);

    header = match this.update_diff_request.clone() {
        Some(request) => header
            .child(badge(
                format!("r{}", request.revision),
                p.surface_container_high,
                p.on_surface_variant,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .text_xs()
                    .text_color(p.on_surface_variant)
                    .child(SharedString::from(request.path)),
            ),
        None => header.child(
            div()
                .text_xs()
                .text_color(p.muted)
                .child(lang.pick("文本对比", "Text diff")),
        ),
    };

    if this.update_diff.is_some()
        && this.cfg.diff_tool_preset != "none"
        && crate::svn_bridge::diff_tool_available(
            &this.cfg.diff_tool_preset,
            &this.cfg.diff_tool_path,
        )
    {
        header = header.child(
            Button::new("update-diff-external")
                .ghost()
                .xsmall()
                .icon(IconName::ArrowRight)
                .label(lang.pick("外部比对", "Compare"))
                .tooltip(SharedString::from(this.diff_tool_tooltip()))
                .on_click(cx.listener(|this, _, _, cx| this.open_external_update_diff(cx))),
        );
    }

    if this.cfg.experimental_features && this.update_diff_state.is_some() {
        header = header.child(
            Button::new("update-diff-split-toggle")
                .ghost()
                .xsmall()
                .label(if this.update_diff_split {
                    lang.pick("行内", "Unified")
                } else {
                    lang.pick("并排", "Split")
                })
                .tooltip(lang.pick(
                    "切换并排 / 行内差异视图",
                    "Toggle split / unified diff view",
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    let split = !this.update_diff_split;
                    this.set_update_diff_split(split, cx);
                })),
        );
    }

    let scroll = this.update_diff_scroll.clone();
    // 实验性 Diff 组件自带滚动条，外层再叠一条会与各页位置不一致。
    let mut diff_owns_scrollbar = false;
    let mut body = v_flex()
        .id("update-diff-scroll")
        .size_full()
        .p_2()
        .font_family("Menlo");

    if this.update_diff_request.is_none() {
        body = body.child(div().p_3().text_sm().text_color(p.muted).child(lang.pick(
            "选择上方的变更文件查看文本对比。",
            "Pick a changed file above to see its text diff.",
        )));
    } else if this.update_diff_loading {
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
                    Button::new("update-diff-cancel")
                        .ghost()
                        .xsmall()
                        .label(lang.pick("取消", "Cancel"))
                        .tooltip(lang.pick("停止正在计算的 svn diff", "Stop the running svn diff"))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_update_diff(cx))),
                ),
        );
    } else if let Some(error) = &this.update_diff_error {
        body = body.child(
            div()
                .p_3()
                .text_sm()
                .text_color(p.error)
                .child(SharedString::from(error.clone())),
        );
    } else if let Some(diff) = &this.update_diff {
        if let Some(image) = this.update_diff_image.clone() {
            body = body.child(
                div().flex_1().min_h(px(0.)).p_3().child(
                    img(ImageSource::Image(image))
                        .size_full()
                        .object_fit(ObjectFit::Contain),
                ),
            );
        } else if this.update_diff_binary {
            body = body.child(div().p_3().text_sm().text_color(p.muted).child(lang.pick(
                "二进制文件不提供文本对比，可用右上角「外部比对」查看。",
                "Binary files have no text diff; use “Compare” to view them externally.",
            )));
        } else if diff.truncated {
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
        } else if let Some(state) = this.update_diff_state.clone() {
            diff_owns_scrollbar = true;
            body = body.child(Diff::new(&state).flex_1().min_h(px(0.)));
        } else {
            let count = diff.line_offsets.len();
            let content_width =
                super::workspace::diff_content_width(&diff.diff, &diff.line_offsets, window);
            body = body.child(super::workspace::virtual_diff_list(
                "update-diff-lines",
                count,
                AppView::update_diff_line,
                &scroll,
                &this.update_diff_h_scroll,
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

#[cfg(test)]
mod files_list_layout_tests {
    use gpui_kit::component::{resizable_panel, v_flex, v_resizable};
    use gpui_kit::prelude::*;
    use gpui_kit::{
        div, px, run_test_once, Context, IntoElement, Render, ScrollHandle, TestAppContext, Window,
    };

    use super::{change_row_content, ChangeRow};
    use crate::ui::{palette, Palette};

    /// 一条典型的深层 Java 路径：宽度受限时必须折行，而不是横向溢出被裁掉。
    const LONG_PATH: &str =
        "src/main/java/com/comstar/mobl/external/service/impl/PlatformServiceImplExtremelyLongNameForWrapTest.java";

    /// 复刻右栏清单的容器链：520px 面板 → 上下分栏 → `overflow_y_scroll` 滚动容器 → 真实条目布局。
    struct FilesPaneHarness {
        scroll: ScrollHandle,
        palette: Palette,
    }

    impl Render for FilesPaneHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let row = change_row_content(
                "harness-change-row".to_string(),
                ChangeRow {
                    action: "M".to_string(),
                    path: LONG_PATH.to_string(),
                    trailing: String::new(),
                },
                false,
                &self.palette,
            );
            let files = v_flex()
                .size_full()
                .min_w(px(0.))
                .child(div().h(px(38.)).flex_none().child("tabs"))
                .child(
                    div()
                        .id("harness-files-scroll")
                        .flex_1()
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(v_flex().w_full().gap_1().p_3().child(row)),
                );
            div().w(px(520.)).h(px(300.)).child(
                v_resizable("harness-detail-split")
                    .child(
                        // 面板 90px 减去标签行与内边距后，正文只剩约 30px：
                        // 条目保持单行时不溢出，折成多行才滚动。
                        resizable_panel()
                            .size(px(90.))
                            .size_range(px(60.)..px(600.))
                            .child(files),
                    )
                    .child(resizable_panel().child("diff")),
            )
        }
    }

    /// 长路径若不折行，条目只有一行高，清单内容不会超出视口。
    #[test]
    fn long_changed_path_wraps_inside_the_files_list() {
        run_test_once(
            0,
            Box::new(|dispatcher| {
                let mut cx =
                    TestAppContext::build(dispatcher.clone(), Some("update files list wrap"));
                cx.update(|cx| {
                    gpui_kit::init(cx);
                    gpui_kit::component::Theme::change(
                        gpui_kit::component::ThemeMode::Light,
                        None,
                        cx,
                    );
                });
                let scroll = ScrollHandle::new();
                let harness_scroll = scroll.clone();
                let palette = palette(false);
                let (_view, cx) = cx.add_window_view(move |_window, _cx| FilesPaneHarness {
                    scroll: harness_scroll.clone(),
                    palette,
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));

                let overflow = scroll.max_offset().y;
                assert!(
                    overflow > px(0.),
                    "长路径未折行：内容高度未超出清单视口，max_offset.y={overflow:?}"
                );
                cx.update(|_window, cx| {
                    cx.background_executor().forbid_parking();
                    cx.quit();
                });
                cx.run_until_parked();
            }),
        );
    }
}
