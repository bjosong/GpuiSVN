use gpui_kit::base::InteractiveElementExt as _;
use gpui_kit::component::button::{ButtonVariants as _, DropdownButton};
use gpui_kit::component::diff::Diff;
use gpui_kit::component::input::Input;
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, Icon, IconName, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::component::{h_resizable, resizable_panel};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{AppView, BatchOp, FileAction};
use crate::model::{self, StatusFilter};
use crate::svn_bridge;
use crate::ui::{self, badge, Palette};
use gpui_kit::component::checkbox::Checkbox;

pub fn render(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    if this.current_path.is_none() {
        return super::no_workspace(this, cx, p);
    }

    let query = this.file_search.read(cx).value().to_string();
    // 先落成 owned 列表，避免与后续 &mut AppView 借用冲突。
    let filtered: Vec<svn_core::SvnStatus> =
        model::filter_files(&this.statuses, this.filter, &query)
            .into_iter()
            .cloned()
            .collect();
    let count = filtered.len();

    let badges = status_badges(this, p, cx);
    let list = file_list(this, count, p, cx);
    let diff = diff_panel(this, window, cx, p);

    // 左侧默认占工作区内容宽度的 1/3（工作区宽度 = 窗口宽度 − 侧栏宽度）。
    // 该值只作为首帧的初始 flex_basis，之后由拖拽与窗口缩放按比例维护。
    let workspace_width = window.bounds().size.width - px(this.cfg.sidebar_width);
    let left_default = (workspace_width / 3.).clamp(px(240.), px(1200.));

    let left = v_flex()
        .size_full()
        .bg(p.surface_low)
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .p_2()
                .border_b_1()
                .border_color(p.outline_variant)
                .child(div().flex_1().child(Input::new(&this.file_search).small()))
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("{count}")),
                ),
        )
        .child(if this.selected_files.is_empty() {
            div().into_any_element()
        } else {
            batch_bar(this, &filtered, p, cx)
        })
        .child(div().flex_1().min_h(px(0.)).child(list));

    let split = h_resizable("workspace-split")
        .child(
            resizable_panel()
                .size(left_default)
                .size_range(px(240.)..Pixels::MAX)
                .child(left),
        )
        .child(
            resizable_panel()
                .size_range(px(240.)..Pixels::MAX)
                .child(diff),
        );

    v_flex()
        .size_full()
        .child(badges)
        .child(div().flex_1().min_h(px(0.)).child(split))
        .into_any_element()
}

fn status_badges(this: &mut AppView, p: &Palette, cx: &mut Context<AppView>) -> AnyElement {
    let lang = this.lang();
    let changed = model::changed_count(&this.statuses);
    let added = model::unversioned_count(&this.statuses);
    let conflicted = model::conflicted_count(&this.statuses);
    let missing = model::missing_count(&this.statuses);
    let total = this.statuses.len();

    h_flex()
        .h(px(54.))
        .flex_none()
        .items_center()
        .gap_2()
        .px_3()
        .bg(p.surface_lowest)
        .border_b_1()
        .border_color(p.outline_variant)
        .child(filter_badge(
            StatusFilter::Modified,
            changed,
            lang.pick("已修改", "Changed"),
            p.status_modified_bg,
            p.status_modified_fg,
            this.filter,
            p,
            cx,
        ))
        .child(filter_badge(
            StatusFilter::Added,
            added,
            lang.pick("未纳管", "Unversioned"),
            p.status_added_bg,
            p.status_added_fg,
            this.filter,
            p,
            cx,
        ))
        .child(filter_badge(
            StatusFilter::Conflicted,
            conflicted,
            lang.pick("冲突", "Conflicted"),
            p.status_error_bg,
            p.status_error_fg,
            this.filter,
            p,
            cx,
        ))
        .child(filter_badge(
            StatusFilter::Missing,
            missing,
            lang.pick("缺失", "Missing"),
            p.status_unversioned_bg,
            p.status_unversioned_fg,
            this.filter,
            p,
            cx,
        ))
        .child(filter_badge(
            StatusFilter::All,
            total,
            lang.pick("全部", "All"),
            p.surface_container_high,
            p.on_surface_variant,
            this.filter,
            p,
            cx,
        ))
        .child(div().flex_1())
        .child(div().text_xs().text_color(p.muted).child(if this.loading {
            lang.pick("正在扫描工作副本…", "Scanning working copy…")
                .to_string()
        } else {
            String::new()
        }))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn filter_badge(
    filter: StatusFilter,
    count: usize,
    label: &str,
    bg: Rgba,
    fg: Rgba,
    active: StatusFilter,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let selected = active == filter;
    let mut item = h_flex()
        .id(format!("filter-{}", label))
        .cursor_pointer()
        .items_center()
        .gap_2()
        .h(px(32.))
        .px_2()
        .rounded(px(6.));
    if selected {
        item = item.bg(p.surface_container_high);
    }
    item.child(badge(count.to_string(), bg, fg))
        .child(
            div()
                .text_sm()
                .text_color(if selected {
                    p.on_surface
                } else {
                    p.on_surface_variant
                })
                .child(SharedString::from(label.to_string())),
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.filter = filter;
            cx.notify();
        }))
        .into_any_element()
}

fn file_list(
    this: &mut AppView,
    count: usize,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    if count == 0 {
        return ui::empty_panel(
            IconName::Inbox,
            this.lang().pick("没有匹配的文件", "No matching files"),
            this.lang().pick(
                "切换筛选条件，或刷新工作副本状态。",
                "Change the filter or refresh the working copy status.",
            ),
            p,
        );
    }

    let palette = *p;
    // uniform_list 不自绘滚动条，需显式挂 Scrollbar（与差异面板同一模式）。
    let scroll = this.workspace_scroll.clone();
    div()
        .relative()
        .size_full()
        .overflow_hidden()
        .child(
            uniform_list(
                "workspace-file-list",
                count,
                cx.processor(
                    move |this: &mut AppView,
                          range: std::ops::Range<usize>,
                          _window: &mut Window,
                          cx: &mut Context<AppView>| {
                        let query = this.file_search.read(cx).value().to_string();
                        let statuses = this.statuses.clone();
                        let files = model::filter_files(&statuses, this.filter, &query);
                        let mut rows = Vec::with_capacity(range.len());
                        for index in range {
                            let Some(file) = files.get(index) else {
                                continue;
                            };
                            rows.push(file_row(this, index, file, &palette, cx));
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
        )
        .into_any_element()
}

fn file_row(
    this: &mut AppView,
    index: usize,
    file: &svn_core::SvnStatus,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let lang = this.lang();
    let path = file.path.clone();
    let selected = this.selected_file.as_deref() == Some(path.as_str());
    let conflict = model::is_conflicted(file);
    let code = if conflict {
        "conflicted"
    } else {
        file.status_code.as_str()
    };
    let (bg, fg) = model::status_colors(code, p);
    let is_unversioned = file.status_code == "unversioned";

    let mut row = h_flex()
        .id(format!("file-row-{index}"))
        .cursor_pointer()
        .items_center()
        .gap_2()
        .h(px(32.))
        .px_2()
        .border_b_1()
        .border_color(p.outline_variant);
    if selected {
        row = row.bg(p.primary_container);
    }

    let mut actions = h_flex().items_center().gap_1().flex_none();
    if conflict {
        actions = actions.child(
            Button::new(format!("row-conflict-{index}"))
                .primary()
                .xsmall()
                .icon(IconName::TriangleAlert)
                .label(lang.pick("解决", "Resolve"))
                .tooltip(lang.pick("解决冲突", "Resolve conflict"))
                .on_click(cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| this.select_file(path.clone(), cx)
                })),
        );
    }
    if is_unversioned {
        actions = actions
            .child(
                Button::new(format!("row-add-{index}"))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .tooltip(lang.pick("加入版本控制", "Add to version control"))
                    .on_click(cx.listener({
                        let path = path.clone();
                        move |this, _, _, cx| {
                            this.run_file_action(path.clone(), FileAction::Add, cx)
                        }
                    })),
            )
            .child(
                Button::new(format!("row-delete-{index}"))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Delete)
                    .tooltip(lang.pick("删除未纳管文件", "Delete unversioned file"))
                    .disabled(this.busy)
                    .on_click(cx.listener({
                        let path = path.clone();
                        move |this, _, _, cx| {
                            this.run_file_action(path.clone(), FileAction::Delete, cx)
                        }
                    })),
            );
    } else {
        actions = actions.child(
            Button::new(format!("row-revert-{index}"))
                .ghost()
                .xsmall()
                .icon(IconName::Undo2)
                .tooltip(lang.pick("还原修改", "Revert changes"))
                .disabled(this.busy)
                .on_click(cx.listener({
                    let path = path.clone();
                    move |this, _, _, cx| this.start_revert_review(vec![path.clone()], cx)
                })),
        );
    }
    actions = actions.child(
        Button::new(format!("row-diff-{index}"))
            .ghost()
            .xsmall()
            .icon(IconName::FileText)
            .tooltip(lang.pick("查看差异", "View diff"))
            .on_click(cx.listener({
                let path = path.clone();
                move |this, _, _, cx| this.select_file(path.clone(), cx)
            })),
    );

    // 未纳管/已删除/缺失的文件没有可追溯的工作副本内容。
    if !matches!(
        file.status_code.as_str(),
        "unversioned" | "deleted" | "missing"
    ) {
        actions = actions.child(
            Button::new(format!("row-blame-{index}"))
                .ghost()
                .xsmall()
                .icon(IconName::User)
                .tooltip(lang.pick("逐行追溯", "Blame"))
                .on_click(cx.listener({
                    let path = path.clone();
                    move |this, _, window, cx| this.open_blame(path.clone(), window, cx)
                })),
        );
    }

    let mut path_row = h_flex().flex_1().min_w(px(0.)).items_center().gap_1();
    path_row = path_row.child(
        Icon::new(crate::ui::file_type_icon(&path, file.directory))
            .xsmall()
            .text_color(p.muted),
    );
    path_row = path_row.child(
        div()
            .flex_1()
            .min_w(px(0.))
            .overflow_hidden()
            .text_sm()
            .child(SharedString::from(path.clone())),
    );

    // 右键菜单复用行内按钮的全部操作，避免左栏过窄时按钮被裁掉后无法触发。
    let view = cx.entity().downgrade();
    let menu_path = path.clone();
    let can_blame = !matches!(
        file.status_code.as_str(),
        "unversioned" | "deleted" | "missing"
    );
    let busy = this.busy;
    let m_resolve = lang.pick("解决冲突", "Resolve conflict").to_string();
    let m_add = lang
        .pick("加入版本控制", "Add to version control")
        .to_string();
    let m_delete = lang
        .pick("删除未纳管文件", "Delete unversioned file")
        .to_string();
    let m_revert = lang.pick("还原修改", "Revert changes").to_string();
    let m_diff = lang.pick("查看差异", "View diff").to_string();
    let m_blame = lang.pick("逐行追溯", "Blame").to_string();
    let m_stash = lang.pick("暂存整文件", "Stash whole file").to_string();
    let m_stash_unversioned = lang.pick("暂存未纳管", "Stash unversioned").to_string();
    let m_reveal = lang
        .pick("在文件管理器中显示", "Reveal in file manager")
        .to_string();
    let m_copy = lang.pick("复制路径", "Copy path").to_string();
    let m_copy_abs = lang.pick("复制绝对路径", "Copy absolute path").to_string();
    let m_properties = lang.pick("属性", "Properties").to_string();

    let menu_builder =
        move |menu: PopupMenu, _window: &mut Window, _cx: &mut Context<PopupMenu>| {
            let mut menu = menu.min_w(px(200.));
            let item = |label: &str,
                        icon: IconName,
                        path: String,
                        disabled: bool,
                        f: fn(&WeakEntity<AppView>, String, &mut Window, &mut App)|
             -> PopupMenuItem {
                let view = view.clone();
                PopupMenuItem::new(label)
                    .icon(icon)
                    .disabled(disabled)
                    .on_click(move |_, window, cx| f(&view, path.clone(), window, cx))
            };
            // 通用文件操作置于顶部，对应旧版 WorkspaceView 的右键菜单。
            menu = menu
                .item(item(
                    &m_reveal,
                    IconName::FolderOpen,
                    menu_path.clone(),
                    false,
                    |view, path, _window, cx| {
                        let _ = view.update(cx, |this, cx| this.reveal_file(path, cx));
                    },
                ))
                .item(item(
                    &m_copy,
                    IconName::Copy,
                    menu_path.clone(),
                    false,
                    |view, path, _window, cx| {
                        let _ = view.update(cx, |this, cx| this.copy_file_path(path, false, cx));
                    },
                ))
                .item(item(
                    &m_copy_abs,
                    IconName::Copy,
                    menu_path.clone(),
                    false,
                    |view, path, _window, cx| {
                        let _ = view.update(cx, |this, cx| this.copy_file_path(path, true, cx));
                    },
                ))
                .separator();
            if conflict {
                menu = menu.item(item(
                    &m_resolve,
                    IconName::TriangleAlert,
                    menu_path.clone(),
                    false,
                    |view, path, _window, cx| {
                        let _ = view.update(cx, |this, cx| this.select_file(path, cx));
                    },
                ));
            } else if is_unversioned {
                menu = menu
                    .item(item(
                        &m_add,
                        IconName::Plus,
                        menu_path.clone(),
                        false,
                        |view, path, _window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.run_file_action(path, FileAction::Add, cx)
                            });
                        },
                    ))
                    .item(item(
                        &m_delete,
                        IconName::Delete,
                        menu_path.clone(),
                        busy,
                        |view, path, _window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.run_file_action(path, FileAction::Delete, cx)
                            });
                        },
                    ))
                    .item(item(
                        &m_stash_unversioned,
                        IconName::Inbox,
                        menu_path.clone(),
                        busy,
                        |view, path, _window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.selected_file = Some(path);
                                this.stash_unversioned_selected(cx);
                            });
                        },
                    ));
            } else {
                menu = menu
                    .item(item(
                        &m_revert,
                        IconName::Undo2,
                        menu_path.clone(),
                        busy,
                        |view, path, _window, cx| {
                            let _ = view
                                .update(cx, |this, cx| this.start_revert_review(vec![path], cx));
                        },
                    ))
                    .item(item(
                        &m_diff,
                        IconName::FileText,
                        menu_path.clone(),
                        false,
                        |view, path, _window, cx| {
                            let _ = view.update(cx, |this, cx| this.select_file(path, cx));
                        },
                    ))
                    .item(item(
                        &m_stash,
                        IconName::Inbox,
                        menu_path.clone(),
                        busy,
                        |view, path, _window, cx| {
                            let _ = view.update(cx, |this, cx| {
                                this.selected_file = Some(path);
                                this.stash_selected(cx);
                            });
                        },
                    ));
            }
            if can_blame {
                menu = menu.item(item(
                    &m_blame,
                    IconName::User,
                    menu_path.clone(),
                    false,
                    |view, path, window, cx| {
                        let _ = view.update(cx, |this, cx| this.open_blame(path, window, cx));
                    },
                ));
            }
            menu = menu.item(item(
                &m_properties,
                IconName::Inspector,
                menu_path.clone(),
                false,
                |view, path, window, cx| {
                    let _ = view.update(cx, |this, cx| this.open_properties_for(path, window, cx));
                },
            ));
            menu
        };

    // 批量选择：勾选集合独立于 diff 选中项，跨筛选保留。
    let entity = cx.entity().clone();
    let check_path = path.clone();
    let checkbox = Checkbox::new(format!("row-check-{index}"))
        .checked(this.selected_files.contains(&path))
        .on_click(move |_checked, _window, app| {
            entity.update(app, |this, cx| {
                this.toggle_file_selection(check_path.clone(), cx)
            });
        });

    row.child(badge(model::status_label(code, lang), bg, fg))
        .child(checkbox)
        .child(path_row)
        .child(actions)
        .on_click(cx.listener(move |this, _, _, cx| this.select_file(path.clone(), cx)))
        .context_menu(menu_builder)
        .into_any_element()
}

/// 选中非空时出现的批量操作栏：统一走批量确认流程。
fn batch_bar(
    this: &mut AppView,
    filtered: &[svn_core::SvnStatus],
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let lang = this.lang();
    let selected: Vec<String> = filtered
        .iter()
        .map(|f| f.path.clone())
        .filter(|path| this.selected_files.contains(path))
        .collect();
    let add_paths: Vec<String> = filtered
        .iter()
        .filter(|f| this.selected_files.contains(&f.path) && f.status_code == "unversioned")
        .map(|f| f.path.clone())
        .collect();
    let del_paths = add_paths.clone();
    let conflicted: Vec<String> = filtered
        .iter()
        .filter(|f| this.selected_files.contains(&f.path) && model::is_conflicted(f))
        .map(|f| f.path.clone())
        .collect();
    let revertable: Vec<String> = filtered
        .iter()
        .filter(|f| this.selected_files.contains(&f.path) && f.status_code != "unversioned")
        .map(|f| f.path.clone())
        .collect();
    let all_paths: Vec<String> = filtered.iter().map(|f| f.path.clone()).collect();
    let has_unversioned = !add_paths.is_empty();
    let has_conflicted = !conflicted.is_empty();
    let has_revertable = !revertable.is_empty();
    let busy = this.busy;

    h_flex()
        .min_h(px(40.))
        .flex_none()
        // 列宽不足时按钮换行，且绝不溢出绘制到右栏（GPUI 默认不裁剪）。
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .overflow_hidden()
        .bg(p.surface_container)
        .border_b_1()
        .border_color(p.outline_variant)
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(match lang {
                    crate::i18n::Lang::ZhCn => format!("已选 {} 项", selected.len()),
                    crate::i18n::Lang::EnUs => format!("{} selected", selected.len()),
                })),
        )
        .child(
            Button::new("batch-select-all")
                .ghost()
                .xsmall()
                .label(lang.pick("全选列表", "Select all"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_file_selection(all_paths.clone(), true, cx)
                })),
        )
        .child(
            Button::new("batch-clear")
                .ghost()
                .xsmall()
                .label(lang.pick("清空", "Clear"))
                .on_click(cx.listener(|this, _, _, cx| this.clear_file_selection(cx))),
        )
        .child(div().flex_1())
        .child(batch_button(
            "batch-add",
            IconName::Plus,
            lang.pick("加入版本控制", "Add"),
            has_unversioned,
            busy,
            cx,
            move |this, cx| this.run_batch_op(BatchOp::Add(add_paths.clone()), cx),
        ))
        .child(batch_button(
            "batch-resolve",
            IconName::Check,
            lang.pick("标记已解决", "Mark resolved"),
            has_conflicted,
            busy,
            cx,
            move |this, cx| this.run_batch_op(BatchOp::Resolve(conflicted.clone()), cx),
        ))
        .child(batch_button(
            "batch-revert",
            IconName::Undo2,
            lang.pick("还原", "Revert"),
            has_revertable,
            busy,
            cx,
            move |this, cx| this.start_revert_review(revertable.clone(), cx),
        ))
        .child(batch_button(
            "batch-delete",
            IconName::Delete,
            lang.pick("删除", "Delete"),
            has_unversioned,
            busy,
            cx,
            move |this, cx| this.request_batch_delete(del_paths.clone(), cx),
        ))
        .into_any_element()
}

fn batch_button(
    id: &'static str,
    icon: IconName,
    tooltip: &'static str,
    enabled: bool,
    busy: bool,
    cx: &mut Context<AppView>,
    on: impl Fn(&mut AppView, &mut Context<AppView>) + 'static,
) -> AnyElement {
    // 图标-only：文字标签在窄列表列会把整栏撑破，说明放 tooltip。
    Button::new(id)
        .outline()
        .xsmall()
        .icon(icon)
        .tooltip(tooltip)
        .disabled(!enabled || busy)
        .on_click(cx.listener(move |this, _, _, cx| on(this, cx)))
        .into_any_element()
}

fn diff_panel(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let lang = this.lang();
    let Some(file) = this.selected_file.clone() else {
        return v_flex()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .child(ui::empty_panel(
                IconName::FileText,
                lang.pick("选择一个文件查看差异", "Select a file to view its diff"),
                lang.pick(
                    "左侧列表展示工作副本中变更过的文件。",
                    "The list on the left shows files changed in this working copy.",
                ),
                p,
            ))
            .into_any_element();
    };

    let conflicted = this
        .statuses
        .iter()
        .any(|status| status.path == file && model::is_conflicted(status));
    if conflicted {
        return super::conflict::render(this, window, cx, p);
    }

    let is_unversioned = this
        .statuses
        .iter()
        .any(|status| status.path == file && status.status_code == "unversioned");
    // 目录没有编辑器可言：打开方式直接调用系统文件管理器。
    let is_directory = this.preview_kind == Some("directory")
        || this
            .statuses
            .iter()
            .any(|status| status.path == file && status.directory);
    let mut header = h_flex()
        .min_h(px(42.))
        .flex_none()
        // 与批量栏同理：右栏被拖窄时按钮需要换行而不是溢出到相邻面板。
        .flex_wrap()
        .items_center()
        .gap_2()
        .px_3()
        .py_1()
        .overflow_hidden()
        .bg(p.surface_lowest)
        .border_b_1()
        .border_color(p.outline_variant)
        .child(Icon::new(IconName::FileText).small().text_color(p.muted))
        .child(
            div()
                .flex_1()
                // flex 子项默认 min-width:auto，长路径会把头部撑出右栏；
                // min_w(0) + truncate 让它单行省略而不是溢出遮挡左栏。
                .min_w(px(0.))
                .truncate()
                .text_sm()
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(file.clone())),
        )
        .child(
            Button::new("diff-stash")
                .ghost()
                .xsmall()
                .icon(IconName::Inbox)
                .label(lang.pick("暂存整文件", "Stash file"))
                .tooltip(lang.pick(
                    "将整文件改动保存到本地暂存",
                    "Save the whole file change to a local stash",
                ))
                .disabled(this.busy)
                .on_click(cx.listener(|this, _, _, cx| this.stash_selected(cx))),
        )
        .child({
            let workspace = this.current_path.clone().unwrap_or_default();
            let full = std::path::Path::new(&workspace).join(&file);
            let target = full.to_string_lossy().into_owned();
            let button_target = target.clone();
            if is_directory {
                // 目录没有编辑器可言：打开方式直接调用系统文件管理器。
                Button::new("diff-open")
                    .ghost()
                    .xsmall()
                    .icon(IconName::FolderOpen)
                    .label(lang.pick("打开", "Open"))
                    .tooltip(lang.pick("在文件管理器中打开", "Open in file manager"))
                    .on_click(move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                        svn_bridge::open_in("path", &button_target);
                    })
                    .into_any_element()
            } else {
                let editor_preset = this.cfg.editor_preset.clone();
                let editor_command = this.cfg.editor_command.clone();
                let editor_label = this.editor_tooltip();
                // 下拉首项与工具栏按钮的默认行为保持一致：优先用设置的编辑器；
                // 未配置或未安装时退化为系统默认应用。
                let editor_configured = !editor_preset.is_empty()
                    && editor_preset != "system"
                    && !(editor_preset == "custom" && editor_command.trim().is_empty());
                let editor_missing = editor_configured
                    && !svn_bridge::editor_available(&editor_preset, &editor_command);
                let primary_label: SharedString = if !editor_configured {
                    lang.pick("系统默认", "System default").into()
                } else if editor_missing {
                    SharedString::from(format!(
                        "{editor_label}{}",
                        lang.pick("（未检测到）", " (not found)")
                    ))
                } else {
                    editor_label.clone().into()
                };
                let button_preset = editor_preset.clone();
                let button_command = editor_command.clone();
                DropdownButton::new("diff-open-with")
                    .button(
                        Button::new("diff-open")
                            .ghost()
                            .xsmall()
                            .icon(IconName::ExternalLink)
                            .label(lang.pick("打开方式", "Open with"))
                            .on_click(move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                                svn_bridge::open_editor(
                                    &button_preset,
                                    &button_command,
                                    &button_target,
                                );
                            }),
                    )
                    .dropdown_menu(move |menu, _, _| {
                        let mut menu = menu.item(
                            PopupMenuItem::new(primary_label.clone())
                                .icon(if editor_configured {
                                    IconName::ExternalLink
                                } else {
                                    IconName::FileText
                                })
                                .on_click({
                                    let path = target.clone();
                                    let preset = editor_preset.clone();
                                    let command = editor_command.clone();
                                    move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                                        if editor_configured {
                                            svn_bridge::open_editor(&preset, &command, &path);
                                        } else {
                                            svn_bridge::open_in("default", &path);
                                        }
                                    }
                                }),
                        );
                        if editor_configured {
                            menu = menu.item(
                                PopupMenuItem::new(lang.pick("系统默认", "System default"))
                                    .icon(IconName::FileText)
                                    .on_click({
                                        let path = target.clone();
                                        move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                                            svn_bridge::open_in("default", &path);
                                        }
                                    }),
                            );
                        }
                        let reveal_path = target.clone();
                        let terminal_path = target.clone();
                        menu.separator()
                            .item(
                                PopupMenuItem::new(
                                    lang.pick("在文件管理器中显示", "Reveal in file manager"),
                                )
                                .icon(IconName::FolderClosed)
                                .on_click(
                                    move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                                        svn_bridge::reveal_in_manager(&reveal_path);
                                    },
                                ),
                            )
                            .item(
                                PopupMenuItem::new(lang.pick("在终端中打开", "Open in terminal"))
                                    .icon(IconName::SquareTerminal)
                                    .on_click(
                                        move |_: &ClickEvent, _: &mut Window, _: &mut App| {
                                            svn_bridge::open_in("terminal", &terminal_path);
                                        },
                                    ),
                            )
                    })
                    .into_any_element()
            }
        });
    if !is_unversioned
        && this.cfg.diff_tool_preset != "none"
        && svn_bridge::diff_tool_available(&this.cfg.diff_tool_preset, &this.cfg.diff_tool_path)
    {
        header = header.child(
            Button::new("diff-external")
                .ghost()
                .xsmall()
                .icon(IconName::ArrowRight)
                .label(lang.pick("外部比对", "Compare"))
                .tooltip(SharedString::from(this.diff_tool_tooltip()))
                .on_click(cx.listener(|this, _, _, cx| this.open_external_diff(cx))),
        );
    }
    if this.cfg.experimental_features && this.diff_state.is_some() {
        header = header.child(
            Button::new("diff-split-toggle")
                .ghost()
                .xsmall()
                .label(if this.diff_split {
                    lang.pick("行内", "Unified")
                } else {
                    lang.pick("并排", "Split")
                })
                .tooltip(lang.pick(
                    "切换并排 / 行内差异视图",
                    "Toggle split / unified diff view",
                ))
                .on_click(cx.listener(|this, _, _, cx| {
                    let split = !this.diff_split;
                    this.set_diff_split(split, cx);
                })),
        );
    }
    if is_unversioned {
        header = header.child(
            Button::new("diff-stash-unversioned")
                .ghost()
                .xsmall()
                .icon(IconName::Inbox)
                .label(lang.pick("暂存未纳管", "Stash unversioned"))
                .tooltip(lang.pick(
                    "保存未纳管文件/目录（含二进制与空目录）并从工作副本移除",
                    "Save the unversioned file/directory (binary and empty dirs included) and remove it from the working copy",
                ))
                .disabled(this.busy)
                .on_click(cx.listener(|this, _, _, cx| this.stash_unversioned_selected(cx))),
        );
    }

    if let Some(diff) = &this.diff {
        if diff.old_revision > 0 || diff.new_revision > 0 {
            header = header.child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child(format!("r{} → r{}", diff.old_revision, diff.new_revision)),
            );
        }
    }

    // Fill the definite-height wrapper and clip the list inside it, so the
    // `uniform_list` gets the viewport height instead of its full content
    // height (which leaves no scroll range).
    let mut body = v_flex()
        .id("diff-scroll")
        .size_full()
        .overflow_hidden()
        .font_family("Menlo");

    // 实验性 Diff 组件自带滚动条，外层再叠一条会与各页位置不一致。
    let mut diff_owns_scrollbar = false;
    if this.diff_loading {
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
                    Button::new("diff-cancel")
                        .ghost()
                        .xsmall()
                        .label(lang.pick("取消", "Cancel"))
                        .tooltip(lang.pick("停止正在计算的 svn diff", "Stop the running svn diff"))
                        .on_click(cx.listener(|this, _, _, cx| this.cancel_diff(cx))),
                ),
        );
    } else if matches!(
        this.preview_kind,
        Some("directory") | Some("image") | Some("binary")
    ) {
        // 非文本预览：图片直接渲染，目录/二进制给出说明并提示用「打开方式」查看。
        let kind = this.preview_kind.unwrap_or("text");
        if kind == "image" {
            if let Some(image) = this.preview_image.clone() {
                body = body.child(
                    div().flex_1().min_h(px(0.)).p_3().child(
                        img(ImageSource::Image(image))
                            .size_full()
                            .object_fit(ObjectFit::Contain),
                    ),
                );
            } else {
                body = body.child(div().p_3().text_sm().text_color(p.muted).child(lang.pick(
                    "图片无法解码，可用右上角「打开方式」查看。",
                    "The image could not be decoded; use “Open with” to view it.",
                )));
            }
        } else {
            let message = if kind == "directory" {
                lang.pick(
                    "目录不提供差异预览，点右上角「打开」可在文件管理器中查看。",
                    "Directories have no diff preview; click “Open” to view them in the file manager.",
                )
            } else {
                lang.pick(
                    "二进制文件不提供文本差异，可用右上角「打开方式」查看。",
                    "Binary files have no textual diff; view them via “Open with”.",
                )
            };
            body = body.child(
                div()
                    .p_3()
                    .text_sm()
                    .text_color(p.muted)
                    .child(SharedString::from(message)),
            );
        }
    } else if let Some(diff) = &this.diff {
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
                "没有文本差异（可能是二进制文件或未修改）。",
                "No textual diff (binary or unchanged).",
            )));
        } else if let Some(state) = this.diff_state.clone() {
            diff_owns_scrollbar = true;
            body = body.child(Diff::new(&state).flex_1().min_h(px(0.)));
        } else {
            let count = diff.line_offsets.len();
            let content_width = diff_content_width(&diff.diff, &diff.line_offsets, window);
            body = body.child(virtual_diff_list(
                "workspace-diff-lines",
                count,
                AppView::diff_line,
                &this.diff_scroll,
                &this.diff_h_scroll,
                content_width,
                *p,
                cx,
            ));
        }
    } else {
        // 取消或上一次读取失败后，提示可以重新加载。
        body = body.child(div().p_3().text_sm().text_color(p.muted).child(lang.pick(
            "差异未加载，点左侧同名文件可重新读取。",
            "Diff not loaded. Click the file on the left to retry.",
        )));
    }

    let diff_scroll = this.diff_scroll.clone();
    v_flex()
        .flex_1()
        .h_full()
        .min_w(px(0.))
        .child(header)
        .child(div().relative().flex_1().min_h(px(0.)).child(body).when(
            !diff_owns_scrollbar,
            |this| {
                this.child(
                    div().absolute().inset_0().child(
                        Scrollbar::new(&diff_scroll)
                            .axis(ScrollbarAxis::Vertical)
                            .viewport_from_layout(),
                    ),
                )
            },
        ))
        .into_any_element()
}

/// 回退（非实验性）diff 虚拟列表：纵向靠 uniform_list，横向靠外层滚动容器。
#[allow(clippy::too_many_arguments)]
pub(crate) fn virtual_diff_list(
    id: &'static str,
    count: usize,
    line_of: for<'a> fn(&'a AppView, usize) -> Option<&'a str>,
    scroll: &UniformListScrollHandle,
    h_scroll: &ScrollHandle,
    content_width: Pixels,
    palette: Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let list = uniform_list(
        id,
        count,
        cx.processor(
            move |this: &mut AppView,
                  range: std::ops::Range<usize>,
                  _window: &mut Window,
                  _cx: &mut Context<AppView>| {
                let mut rows = Vec::with_capacity(range.len());
                for index in range {
                    if let Some(line) = line_of(this, index) {
                        rows.push(diff_line(line, &palette));
                    }
                }
                rows
            },
        ),
    );
    div()
        .relative()
        .flex_1()
        .min_h(px(0.))
        .min_w(px(0.))
        .child(
            div()
                .id(format!("diff-hscroll-{id}"))
                .absolute()
                .inset_0()
                .overflow_x_scroll()
                .lock_scroll_axis()
                .track_scroll(h_scroll)
                .child(
                    v_flex()
                        .h_full()
                        .min_w_full()
                        .w(content_width)
                        .child(scrollable_uniform_list(list, scroll)),
                ),
        )
        .child(
            div().absolute().inset_0().child(
                Scrollbar::new(h_scroll)
                    .axis(ScrollbarAxis::Horizontal)
                    .viewport_from_layout(),
            ),
        )
        .into_any_element()
}

/// 旧虚拟列表把每行按不换行渲染，长行只能被面板右缘裁掉。这里给滚动内容一个
/// 确定宽度：从整篇 diff 里挑最长的几行做真实排版测量，只测可见行的话横向滚动条
/// 的长度会随垂直滚动跳动。
pub(crate) fn diff_content_width(text: &str, offsets: &[u32], window: &mut Window) -> Pixels {
    // 同一字体的字宽并不完全一致，所以多测几个候选而不是只取字节最长的一行。
    // candidates 按字节长度降序，最后一个是最短的被保留行，截断时才会丢掉短行。
    const CANDIDATES: usize = 8;
    let mut candidates: Vec<(usize, usize, usize)> = Vec::with_capacity(CANDIDATES + 1);
    for (index, &start_u32) in offsets.iter().enumerate() {
        let start = start_u32 as usize;
        let end = offsets
            .get(index + 1)
            .map(|&next| (next as usize) - 1)
            .unwrap_or(text.len());
        let len = end.saturating_sub(start);
        if candidates.len() == CANDIDATES
            && candidates
                .last()
                .is_some_and(|(shortest, _, _)| *shortest >= len)
        {
            continue;
        }
        let at = candidates.partition_point(|(widest, _, _)| *widest >= len);
        candidates.insert(at, (len, start, end));
        candidates.truncate(CANDIDATES);
    }

    let font_size = window.rem_size() * 0.75;
    let font = Font {
        family: SharedString::from("Menlo"),
        ..Font::default()
    };
    let mut widest = px(0.);
    for (_, start, end) in candidates {
        let Some(line) = text.get(start..end) else {
            continue;
        };
        // 最后一行的切片会带上结尾的换行符，shape_line 不接受换行。
        let line = line.trim_end_matches(['\r', '\n']);
        let shown: SharedString = rendered_line(line).into();
        let width = window
            .text_system()
            .shape_line(
                shown.clone(),
                font_size,
                &[TextRun {
                    len: shown.len(),
                    font: font.clone(),
                    color: Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                }],
                None,
            )
            .width;
        widest = widest.max(width);
    }
    // 加上行内左右内边距，最后一行文字才不会被裁。
    widest + px(16.)
}

/// Wraps a `uniform_list` in the scroll viewport used by both diff panes.
///
/// The wrapper must clip and must give the list a definite height. `div()` is
/// `display: block`, so without an explicit size the list falls back to its
/// measured content height (rows * 20px, millions of pixels), its own `max_offset`
/// stays zero and neither the wheel nor the scrollbar can move. This mirrors
/// gpui-component's table (`flex_grow_1().size_full()` + `Auto`).
fn scrollable_uniform_list(list: UniformList, scroll: &UniformListScrollHandle) -> AnyElement {
    div()
        .flex_1()
        .min_h(px(0.))
        .overflow_hidden()
        .child(
            list.flex_grow_1()
                .size_full()
                .with_sizing_behavior(ListSizingBehavior::Auto)
                .track_scroll(scroll),
        )
        .into_any_element()
}

/// Fixed height shared by every diff row; the virtual list measures the first
/// row and lays out the rest with this height.
pub const DIFF_ROW_HEIGHT: f32 = 20.;

/// Very long lines are truncated before shaping. The row is clipped to one line
/// anyway, and shaping a multi-megabyte minified line is what made scrolling
/// large files stall.
const DIFF_LINE_RENDER_CHARS: usize = 4000;

fn rendered_line(line: &str) -> String {
    if line.len() <= DIFF_LINE_RENDER_CHARS {
        return line.to_string();
    }
    let end = line
        .char_indices()
        .nth(DIFF_LINE_RENDER_CHARS)
        .map(|(index, _)| index)
        .unwrap_or(line.len());
    let mut truncated = line[..end].to_string();
    truncated.push('…');
    truncated
}

pub(crate) fn diff_line(line: &str, p: &Palette) -> AnyElement {
    let (bg, color) = if line.starts_with("+++") || line.starts_with("---") {
        (p.surface_container, p.muted)
    } else if line.starts_with('+') {
        (p.diff_add_bg, p.success)
    } else if line.starts_with('-') {
        (p.diff_del_bg, p.error)
    } else if line.starts_with("@@") {
        (p.diff_hunk, p.primary)
    } else if line.starts_with("Index:") || line.starts_with("===") {
        (p.surface_container, p.muted)
    } else {
        (rgba(0x00000000), p.on_surface_variant)
    };

    div()
        .w_full()
        .h(px(DIFF_ROW_HEIGHT))
        .px_2()
        .py(px(1.))
        .overflow_hidden()
        .whitespace_nowrap()
        .bg(bg)
        .text_xs()
        .text_color(color)
        .child(SharedString::from(rendered_line(line)))
        .into_any_element()
}

#[cfg(test)]
mod diff_scroll_tests {
    use gpui_kit::component::v_flex;
    use gpui_kit::prelude::*;
    use gpui_kit::{
        div, point, px, run_test_once, uniform_list, Context, IntoElement, Render, ScrollDelta,
        ScrollEvent, TestAppContext, TouchPhase, UniformListScrollHandle, Window,
    };

    use super::{scrollable_uniform_list, DIFF_ROW_HEIGHT};

    /// A 150k-row diff used to stand in for a multi-megabyte file.
    const LARGE_DIFF_ROWS: usize = 150_007;

    struct ScrollHarness {
        scroll: UniformListScrollHandle,
    }

    impl Render for ScrollHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let list = uniform_list("test-diff-lines", LARGE_DIFF_ROWS, |range, _window, _cx| {
                range
                    .map(|_| div().h(px(DIFF_ROW_HEIGHT)).w_full().into_any_element())
                    .collect::<Vec<_>>()
            });
            v_flex()
                .id("test-diff-scroll")
                .size_full()
                .overflow_hidden()
                .child(scrollable_uniform_list(list, &self.scroll))
        }
    }

    /// Regression: the uniform list used to size itself to the full content
    /// height (rows * 20px), leaving `max_offset` at zero so neither the wheel
    /// nor the scrollbar could move.
    #[test]
    fn large_diff_list_has_scroll_range_and_responds_to_wheel() {
        run_large_diff_scroll_check();
    }

    fn run_large_diff_scroll_check() {
        run_test_once(
            0,
            Box::new(|dispatcher| {
                let mut cx = TestAppContext::build(dispatcher.clone(), Some("large diff list"));
                let scroll = UniformListScrollHandle::new();
                let view_scroll = scroll.clone();
                let (_view, cx) = cx.add_window_view(move |_window, _cx| ScrollHarness {
                    scroll: view_scroll,
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));

                let max = scroll.0.borrow().base_handle.max_offset();
                assert!(
                    max.y > px(0.),
                    "large diff list must have a scroll range, got {max:?}"
                );
                // The scrollbar derives its thumb/track ratio from these sizes;
                // contents must exceed the viewport for the thumb to be draggable.
                let item_size = scroll.0.borrow().last_item_size.expect("list laid out");
                assert!(
                    item_size.contents.height > item_size.item.height,
                    "content height {:?} must exceed viewport {:?}",
                    item_size.contents.height,
                    item_size.item.height
                );

                cx.simulate_event(ScrollEvent {
                    position: point(px(100.), px(100.)),
                    delta: ScrollDelta::Pixels(point(px(0.), px(-120.))),
                    touch_phase: TouchPhase::Moved,
                    ..Default::default()
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));

                let offset = scroll.0.borrow().base_handle.offset();
                assert!(
                    offset.y < px(0.),
                    "wheel event must move the list, got {offset:?}"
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

#[cfg(test)]
mod experimental_diff_tests {
    use gpui_kit::component::diff::{
        Diff, DiffConflictResolution, DiffFile, DiffMode, DiffParseOptions, DiffState,
    };
    use gpui_kit::component::v_flex;
    use gpui_kit::prelude::*;
    use gpui_kit::{
        px, run_test_once, Context, Entity, IntoElement, Render, TestAppContext, Window,
    };

    struct DiffHarness {
        state: Entity<DiffState>,
    }

    impl Render for DiffHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            v_flex()
                .size_full()
                .child(Diff::new(&self.state).flex_1().min_h(px(0.)))
        }
    }

    fn svn_patch_files() -> Vec<DiffFile> {
        let patch = "Index: src/main.rs\n\
            ===================================================================\n\
            --- src/main.rs\t(revision 42)\n\
            +++ src/main.rs\t(working copy)\n\
            @@ -1,3 +1,4 @@\n keep\n-old\n+new\n+added\n tail\n";
        DiffFile::parse_with(patch, DiffParseOptions::new().truncated_hunks(true))
            .expect("svn unified diff should parse")
    }

    /// 实验开关背后的组件路径：svn 风格补丁在行内与并排模式下都能完成布局。
    #[test]
    fn experimental_diff_renders_svn_patch_in_both_modes() {
        run_test_once(
            0,
            Box::new(|dispatcher| {
                let mut cx = TestAppContext::build(dispatcher.clone(), Some("experimental diff"));
                cx.update(gpui_kit::component::init);
                let state =
                    cx.new(|cx| DiffState::new(svn_patch_files(), cx).with_mode(DiffMode::Unified));
                let view_state = state.clone();
                let (_view, cx) =
                    cx.add_window_view(move |_window, _cx| DiffHarness { state: view_state });
                cx.update(|window, cx| window.draw(cx).clear(cx));

                state.update(cx, |state, cx| {
                    state.set_mode(DiffMode::Split, cx);
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));
                state.update(cx, |state, _cx| {
                    assert_eq!(state.mode(), DiffMode::Split);
                });

                cx.update(|_window, cx| {
                    cx.background_executor().forbid_parking();
                    cx.quit();
                });
                cx.run_until_parked();
            }),
        );
    }

    /// 冲突页组件路径：svn 工作文件的 diff3 冲突标记可解析、可逐块解决，
    /// `resolved_text` 与 `merge_conflict_choices(Both)` 语义一致。
    #[test]
    fn conflicted_working_file_resolves_in_component() {
        let text = "before\n<<<<<<< .mine\nlocal\n||||||| .r1\nbase\n=======\nincoming\n>>>>>>> .r2\nafter\n";
        run_test_once(
            0,
            Box::new(|dispatcher| {
                let mut cx = TestAppContext::build(dispatcher.clone(), Some("conflict diff"));
                cx.update(gpui_kit::component::init);
                let file = DiffFile::parse_conflicts("src/main.rs", text)
                    .expect("svn diff3 markers should parse");
                assert_eq!(file.conflicts().len(), 1);
                let state = cx.new(|cx| DiffState::new([file], cx));
                let view_state = state.clone();
                let (_view, cx) =
                    cx.add_window_view(move |_window, _cx| DiffHarness { state: view_state });
                cx.update(|window, cx| window.draw(cx).clear(cx));

                state.update(cx, |state, cx| {
                    state.resolve_conflict(
                        "src/main.rs",
                        0,
                        Some(DiffConflictResolution::Both),
                        cx,
                    );
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));
                state.update(cx, |state, _cx| {
                    assert_eq!(
                        state.resolved_text("src/main.rs").as_deref(),
                        Some("before\nlocal\nincoming\nafter\n")
                    );
                });

                cx.update(|_window, cx| {
                    cx.background_executor().forbid_parking();
                    cx.quit();
                });
                cx.run_until_parked();
            }),
        );
    }
}

#[cfg(test)]
mod diff_h_scroll_tests {
    use gpui_kit::base::InteractiveElementExt as _;
    use gpui_kit::component::v_flex;
    use gpui_kit::prelude::*;
    use gpui_kit::{
        div, point, px, run_test_once, Context, IntoElement, Render, ScrollHandle, SharedString,
        TestAppContext, Window,
    };

    use super::{diff_content_width, DIFF_ROW_HEIGHT};

    /// 视口宽度，一行 400 个等宽字符远超它。
    const VIEWPORT_WIDTH: f32 = 800.;

    struct DiffHScrollHarness {
        h_scroll: ScrollHandle,
        text: SharedString,
        offsets: Vec<u32>,
        row: SharedString,
    }

    impl Render for DiffHScrollHarness {
        fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let content_width = diff_content_width(&self.text, &self.offsets, window);
            div().w(px(VIEWPORT_WIDTH)).h(px(400.)).child(
                v_flex().size_full().child(
                    div().relative().flex_1().min_h(px(0.)).min_w(px(0.)).child(
                        div()
                            .id("harness-diff-hscroll")
                            .absolute()
                            .inset_0()
                            .overflow_x_scroll()
                            .lock_scroll_axis()
                            .track_scroll(&self.h_scroll)
                            .child(
                                v_flex().h_full().min_w_full().w(content_width).child(
                                    div()
                                        .id("harness-diff-row")
                                        .debug_selector(|| "diff-row".into())
                                        .w_full()
                                        .h(px(DIFF_ROW_HEIGHT))
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .child(self.row.clone()),
                                ),
                            ),
                    ),
                ),
            )
        }
    }

    /// 一条远超视口的长行，夹在大量短行之间。
    const LONG_LINE: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    /// 长行之前先铺 200 行短文本，模拟真实 diff：长行既不在开头也不在结尾。
    fn mixed_diff_text() -> String {
        let mut text = String::new();
        for index in 0..200 {
            text.push_str(&format!("@@ -{index} +{index} @@\n"));
        }
        text.push_str(&format!("+{LONG_LINE}\n"));
        for index in 0..200 {
            text.push_str(&format!(" context {index}\n"));
        }
        text
    }

    /// 只为拿到一个 Window 做文本测量。
    struct MeasureHarness;

    impl Render for MeasureHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    /// 回归：候选行必须按长度降序保留，写反成升序时取到的是最短的几行，
    /// 内容宽度小于视口，横向滚动条被 `scroll_area <= viewport` 判为不需要而隐藏。
    #[test]
    fn content_width_follows_the_longest_line_not_the_shortest() {
        let mixed = mixed_diff_text();
        let mixed_offsets = svn_core::diff_document::line_offsets(&mixed);
        let short_only = "@@ -1 +1 @@\n-a\n+b\n context\n".to_string();
        let short_offsets = svn_core::diff_document::line_offsets(&short_only);
        run_test_once(
            0,
            Box::new(move |dispatcher| {
                let mut cx = TestAppContext::build(dispatcher.clone(), Some("diff content width"));
                cx.update(|cx| gpui_kit::init(cx));
                let (_view, cx) = cx.add_window_view(|_window, _cx| MeasureHarness);
                let (mixed_width, short_width) = cx.update(|window, _cx| {
                    (
                        diff_content_width(&mixed, &mixed_offsets, window),
                        diff_content_width(&short_only, &short_offsets, window),
                    )
                });
                assert!(
                    mixed_width > px(VIEWPORT_WIDTH),
                    "含 400 字符长行的内容宽度应超出 {VIEWPORT_WIDTH}px，实际 {mixed_width:?}"
                );
                assert!(
                    short_width < px(VIEWPORT_WIDTH),
                    "全是短行时不该产生横向溢出，实际 {short_width:?}"
                );

                cx.update(|_window, cx| {
                    cx.background_executor().forbid_parking();
                    cx.quit();
                });
                cx.run_until_parked();
            }),
        );
    }

    /// 回归：回退虚拟列表的行不换行也不裁切，长行必须靠横向滚动看完。
    #[test]
    fn long_diff_line_can_scroll_horizontally() {
        let text = mixed_diff_text();
        let long_line = format!("+{LONG_LINE}");
        run_test_once(
            0,
            Box::new(move |dispatcher| {
                let mut cx =
                    TestAppContext::build(dispatcher.clone(), Some("diff horizontal scroll"));
                cx.update(|cx| {
                    gpui_kit::init(cx);
                    gpui_kit::component::Theme::change(
                        gpui_kit::component::ThemeMode::Light,
                        None,
                        cx,
                    );
                });
                let h_scroll = ScrollHandle::new();
                let view_scroll = h_scroll.clone();
                let view_text = SharedString::from(text.clone());
                let view_row = SharedString::from(long_line.clone());
                let offsets = svn_core::diff_document::line_offsets(&text);
                let (_view, cx) = cx.add_window_view(move |_window, _cx| DiffHScrollHarness {
                    h_scroll: view_scroll.clone(),
                    text: view_text.clone(),
                    offsets: offsets.clone(),
                    row: view_row.clone(),
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));

                let max = h_scroll.max_offset();
                assert!(
                    max.x > px(0.),
                    "长行必须有横向滚动范围，实际 scroll 上限 {max:?}"
                );
                let row = cx
                    .debug_bounds("diff-row")
                    .expect("the diff row must be laid out");
                assert!(
                    row.size.width > px(VIEWPORT_WIDTH),
                    "内容宽度应超出 {VIEWPORT_WIDTH}px 视口，实际 {:?}",
                    row.size.width
                );

                cx.update(|window, _cx| {
                    h_scroll.set_offset(point(px(-400.), px(0.)));
                    window.refresh();
                });
                cx.update(|window, cx| window.draw(cx).clear(cx));
                let row = cx
                    .debug_bounds("diff-row")
                    .expect("the diff row must stay laid out");
                assert!(
                    row.origin.x <= px(-300.),
                    "横向滚动后整行应左移，实际起点 {:?}",
                    row.origin.x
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
