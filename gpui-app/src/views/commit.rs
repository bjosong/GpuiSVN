use std::collections::{BTreeMap, HashSet};

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, Icon, IconName, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
use crate::i18n::Lang;
use crate::model::{self, StatusFilter};
use crate::ui::{self, badge, Palette};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CheckState {
    None,
    Partial,
    Full,
}

#[derive(Clone)]
pub enum RowItem {
    Dir {
        path: String,
        name: String,
        depth: usize,
        state: CheckState,
        file_count: usize,
        expanded: bool,
    },
    File {
        path: String,
        name: String,
        depth: usize,
        code: String,
    },
}

#[derive(Default)]
struct Node {
    dirs: BTreeMap<String, Node>,
    /// (name, full path, status_code)
    files: Vec<(String, String, String)>,
}

fn node_file_count(node: &Node) -> usize {
    node.files.len() + node.dirs.values().map(node_file_count).sum::<usize>()
}

fn node_selected_count(node: &Node, selected: &HashSet<String>) -> usize {
    let own = node
        .files
        .iter()
        .filter(|(_, path, _)| selected.contains(path))
        .count();
    own + node
        .dirs
        .values()
        .map(|child| node_selected_count(child, selected))
        .sum::<usize>()
}

fn emit_rows(
    node: &Node,
    base: &str,
    depth: usize,
    selected: &HashSet<String>,
    expanded: &HashSet<String>,
    force_expand: bool,
    rows: &mut Vec<RowItem>,
) {
    for (name, child) in &node.dirs {
        let path = if base.is_empty() {
            name.clone()
        } else {
            format!("{base}/{name}")
        };
        let total = node_file_count(child);
        let chosen = node_selected_count(child, selected);
        let state = if chosen == 0 {
            CheckState::None
        } else if chosen == total {
            CheckState::Full
        } else {
            CheckState::Partial
        };
        let is_open = force_expand || expanded.contains(&path);
        rows.push(RowItem::Dir {
            path: path.clone(),
            name: name.clone(),
            depth,
            state,
            file_count: total,
            expanded: is_open,
        });
        if is_open {
            emit_rows(
                child,
                &path,
                depth + 1,
                selected,
                expanded,
                force_expand,
                rows,
            );
        }
    }
    for (name, path, code) in &node.files {
        rows.push(RowItem::File {
            path: path.clone(),
            name: name.clone(),
            depth,
            code: code.clone(),
        });
    }
}

/// 以可提交文件全集构建目录树；搜索时（force_expand）临时展开全部以露出匹配项。
pub fn build_rows(
    files: &[svn_core::SvnStatus],
    selected: &HashSet<String>,
    expanded: &HashSet<String>,
    force_expand: bool,
) -> Vec<RowItem> {
    let mut root = Node::default();
    for file in files {
        let mut node = &mut root;
        let segments: Vec<&str> = file.path.split('/').collect();
        for (i, seg) in segments.iter().enumerate() {
            if i + 1 == segments.len() {
                node.files
                    .push((seg.to_string(), file.path.clone(), file.status_code.clone()));
            } else {
                node = node.dirs.entry(seg.to_string()).or_default();
            }
        }
    }
    let mut rows = Vec::new();
    emit_rows(&root, "", 0, selected, expanded, force_expand, &mut rows);
    rows
}

pub fn render(
    this: &mut AppView,
    _window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    if this.current_path.is_none() {
        return super::no_workspace(this, cx, p);
    }

    let query = this.commit_search.read(cx).value().to_string();
    let candidates: Vec<svn_core::SvnStatus> =
        model::filter_files(&this.statuses, StatusFilter::All, &query)
            .into_iter()
            .filter(|file| model::is_committable(file))
            .cloned()
            .collect();
    // 全选/计数基于全集，搜索仅影响展示；树按候选路径分组。
    let rows = build_rows(
        &candidates,
        &this.commit_selected,
        &this.commit_expanded,
        !query.is_empty(),
    );
    let total = model::filter_files(&this.statuses, StatusFilter::All, "")
        .into_iter()
        .filter(|file| model::is_committable(file))
        .count();
    let selected = this.commit_selected.len();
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
                .child(lang.pick("提交变更", "Commit changes")),
        )
        .child(badge(
            format!("{selected} / {total}"),
            p.primary_container,
            p.on_primary_container,
        ))
        .child(div().flex_1())
        .child(Input::new(&this.commit_search).small().w(px(220.)))
        .child(
            Button::new("commit-select-all")
                .ghost()
                .small()
                .icon(IconName::Check)
                .label(lang.pick("全选", "Select all"))
                .on_click(cx.listener(|this, _, _, cx| this.select_all_committable(true, cx))),
        )
        .child(
            Button::new("commit-clear-selection")
                .ghost()
                .small()
                .label(lang.pick("清空", "Clear"))
                .on_click(cx.listener(|this, _, _, cx| this.select_all_committable(false, cx))),
        )
        .child(
            Button::new("commit-submit")
                .primary()
                .small()
                .icon(IconName::ArrowUp)
                .label(lang.pick("提交", "Commit"))
                .disabled(this.busy || selected == 0)
                .on_click(cx.listener(|this, _, window, cx| this.submit_commit(window, cx))),
        );

    let palette = *p;
    let scroll = this.commit_scroll.clone();
    let count = rows.len();
    let file_list = if count == 0 {
        ui::empty_panel(
            IconName::Check,
            lang.pick("没有可提交的变更", "Nothing to commit"),
            lang.pick(
                "工作副本是干净的，或筛选条件没有匹配项。",
                "The working copy is clean, or the filter matched nothing.",
            ),
            p,
        )
    } else {
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .child(
                uniform_list(
                    "commit-file-list",
                    count,
                    cx.processor(
                        move |this: &mut AppView,
                              range: std::ops::Range<usize>,
                              _window: &mut Window,
                              cx: &mut Context<AppView>| {
                            let query = this.commit_search.read(cx).value().to_string();
                            let statuses = this.statuses.clone();
                            let candidates: Vec<svn_core::SvnStatus> =
                                model::filter_files(&statuses, StatusFilter::All, &query)
                                    .into_iter()
                                    .filter(|file| model::is_committable(file))
                                    .cloned()
                                    .collect();
                            let rows = build_rows(
                                &candidates,
                                &this.commit_selected,
                                &this.commit_expanded,
                                !query.is_empty(),
                            );
                            let mut rows_out = Vec::with_capacity(range.len());
                            for index in range {
                                let Some(item) = rows.get(index).cloned() else {
                                    continue;
                                };
                                rows_out.push(commit_row(this, index, &item, &palette, cx));
                            }
                            rows_out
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
    };

    v_flex()
        .size_full()
        .child(header)
        .child(
            v_flex()
                .flex_1()
                .min_h(px(0.))
                .p_3()
                .gap_2()
                .child(
                    v_flex()
                        .gap_1()
                        .flex_none()
                        .child(
                            h_flex()
                                .items_center()
                                .justify_between()
                                .pr_1()
                                .child(super::section_title(
                                    lang.pick("提交说明", "Commit message"),
                                    p,
                                ))
                                .child(recent_message_menu(&this.recent_messages, lang, cx)),
                        )
                        .child(
                            div()
                                .h(px(104.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(p.outline_variant)
                                .bg(p.surface_lowest)
                                .child(Textarea::new(&this.commit_message).h_full()),
                        ),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_h(px(0.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(p.outline_variant)
                        .overflow_hidden()
                        .child(
                            h_flex()
                                .h(px(34.))
                                .flex_none()
                                .items_center()
                                .gap_2()
                                .px_3()
                                .bg(p.surface_container)
                                .text_xs()
                                .text_color(p.muted)
                                .child(lang.pick("待提交文件", "Files to commit"))
                                .child(div().flex_1())
                                .child(format!("{selected}")),
                        )
                        .child(div().flex_1().min_h(px(0.)).child(file_list)),
                ),
        )
        .into_any_element()
}

/// 提交说明标题旁的历史说明菜单：条目来自日志各批次，点一条填进提交框。
fn recent_message_menu(messages: &[String], lang: Lang, cx: &mut Context<AppView>) -> AnyElement {
    if messages.is_empty() {
        return div().into_any_element();
    }
    let view = cx.entity().downgrade();
    let items = messages.to_vec();
    Button::new("commit-recent-messages")
        .ghost()
        .xsmall()
        .icon(IconName::Ellipsis)
        .tooltip(lang.pick("插入最近的提交说明", "Insert a recent message"))
        .context_menu(move |menu, _window, _menu_cx| {
            let mut menu = menu;
            for message in items.clone() {
                let shown: SharedString = shorten(&message, 48).into();
                let picker = view.clone();
                menu = menu.item(PopupMenuItem::new(shown).on_click(move |_, window, cx| {
                    let text = message.clone();
                    let _ = picker.update(cx, |this, cx| {
                        this.use_recent_message(text, window, cx);
                    });
                }));
            }
            menu
        })
        .into_any_element()
}

/// 菜单条目只展示首行并截断，避免长说明撑爆弹层。
fn shorten(text: &str, limit: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    if chars.len() <= limit {
        return text.to_string();
    }
    let mut head: String = chars.iter().take(limit).collect();
    head.push('…');
    head
}

fn commit_row(
    this: &mut AppView,
    index: usize,
    item: &RowItem,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let lang = this.lang();
    let indent = px(8. + item_depth(item) as f32 * 14.);
    let mut row = h_flex()
        .id(format!("commit-row-{index}"))
        .cursor_pointer()
        .items_center()
        .gap_2()
        .h(px(32.))
        .pl(indent)
        .pr_2()
        .border_b_1()
        .border_color(p.outline_variant);

    match item {
        RowItem::Dir {
            path,
            name,
            state,
            file_count,
            expanded,
            ..
        } => {
            let entity = cx.entity().clone();
            let check_path = path.clone();
            let checkbox = Checkbox::new(format!("commit-dir-check-{index}"))
                .checked(*state == CheckState::Full)
                .indeterminate(*state == CheckState::Partial)
                .on_click(move |_checked, _window, app| {
                    // 行本身也绑了折叠点击，不拦截冒泡会让目录状态翻两次回到原样。
                    app.stop_propagation();
                    let path = check_path.clone();
                    entity.update(app, move |this, cx| {
                        this.toggle_commit_dir_selection(path, cx)
                    });
                });
            let toggle_path = path.clone();
            let row_path = path.clone();
            row = row
                .child(
                    Button::new(format!("commit-dir-toggle-{index}"))
                        .ghost()
                        .xsmall()
                        .icon(if *expanded {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })
                        .on_click({
                            let entity = cx.entity().downgrade();
                            move |_: &ClickEvent, _: &mut Window, app: &mut App| {
                                app.stop_propagation();
                                let path = toggle_path.clone();
                                let _ = entity
                                    .update(app, move |this, cx| this.toggle_commit_dir(path, cx));
                            }
                        }),
                )
                .child(checkbox)
                .child(
                    Icon::new(if *expanded {
                        IconName::FolderOpen
                    } else {
                        IconName::Folder
                    })
                    .xsmall()
                    .text_color(p.muted),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_sm()
                        .child(SharedString::from(name.clone())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(format!("{file_count}")),
                )
                .on_click(
                    cx.listener(move |this, _, _, cx| this.toggle_commit_dir(row_path.clone(), cx)),
                );
        }
        RowItem::File {
            path, name, code, ..
        } => {
            let checked = this.commit_selected.contains(path);
            if checked {
                row = row.bg(p.primary_container);
            }
            let (bg, fg) = model::status_colors(code.as_str(), p);
            let entity = cx.entity().clone();
            let check_path = path.clone();
            let row_path = path.clone();
            let checkbox = Checkbox::new(format!("commit-file-check-{index}"))
                .checked(checked)
                .on_click(move |_checked, _window, app| {
                    // 同上：拦截冒泡，避免行点击把勾选再翻回去。
                    app.stop_propagation();
                    let path = check_path.clone();
                    entity.update(app, move |this, cx| this.toggle_commit_file(path, cx));
                });
            row =
                row.child(div().w(px(22.)).flex_none())
                    .child(checkbox)
                    .child(badge(model::status_label(code.as_str(), lang), bg, fg))
                    .child(
                        Icon::new(crate::ui::file_type_icon(path, false))
                            .xsmall()
                            .text_color(p.muted),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.))
                            .overflow_hidden()
                            .text_sm()
                            .child(SharedString::from(name.clone())),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_commit_file(row_path.clone(), cx)
                    }));
        }
    }
    row.into_any_element()
}

fn item_depth(item: &RowItem) -> usize {
    match item {
        RowItem::Dir { depth, .. } | RowItem::File { depth, .. } => *depth,
    }
}

#[cfg(test)]
mod tests {
    // 不能 `use super::*`：gpui-kit test-support 的 `test` 宏会遮蔽内置 `#[test]`。
    use super::{build_rows, CheckState, RowItem};
    use std::collections::HashSet;

    fn entry(path: &str, status_code: &str) -> svn_core::SvnStatus {
        svn_core::SvnStatus {
            path: path.into(),
            directory: false,
            status: status_code.into(),
            status_code: status_code.into(),
            prop_status: "none".into(),
            tree_conflicted: false,
            text_conflicted: false,
            locked: false,
            history: false,
            switched: false,
        }
    }

    fn files() -> Vec<svn_core::SvnStatus> {
        vec![
            entry("src/a.rs", "modified"),
            entry("src/lib/b.rs", "added"),
            entry("src/lib/c.rs", "modified"),
            entry("docs/d.md", "modified"),
        ]
    }

    #[test]
    fn collapsed_dirs_hide_children_but_keep_selection_count() {
        let selected: HashSet<String> = ["src/a.rs", "src/lib/b.rs", "src/lib/c.rs"]
            .map(String::from)
            .into();
        let expanded = HashSet::new();
        let rows = build_rows(&files(), &selected, &expanded, false);
        // 顶层：docs、src 两个目录，未展开时只有目录行。
        assert_eq!(rows.len(), 2);
        let src = rows
            .iter()
            .find(|r| matches!(r, RowItem::Dir { name, .. } if name == "src"))
            .unwrap();
        match src {
            RowItem::Dir {
                state, file_count, ..
            } => {
                assert_eq!(*file_count, 3);
                // 全选子树（含折叠的 lib）应派生为 Full。
                assert_eq!(*state, CheckState::Full);
            }
            _ => unreachable!(),
        }
        assert_eq!(selected.len(), 3);
    }

    #[test]
    fn expanded_dirs_show_partial_state() {
        let selected: HashSet<String> = ["src/a.rs"].map(String::from).into();
        let expanded: HashSet<String> = ["src".to_string()].into();
        let rows = build_rows(&files(), &selected, &expanded, false);
        let lib = rows
            .iter()
            .find(|r| matches!(r, RowItem::Dir { name, .. } if name == "lib"))
            .unwrap();
        match lib {
            RowItem::Dir { state, .. } => assert_eq!(*state, CheckState::None),
            _ => unreachable!(),
        }
        // src 是 Partial（a 选中，lib 未选）。
        let src = rows
            .iter()
            .find(|r| matches!(r, RowItem::Dir { name, .. } if name == "src"))
            .unwrap();
        match src {
            RowItem::Dir { state, .. } => assert_eq!(*state, CheckState::Partial),
            _ => unreachable!(),
        }
    }

    #[test]
    fn search_forces_expansion_of_matching_ancestors() {
        let rows = build_rows(&files(), &HashSet::new(), &HashSet::new(), true);
        let has_file_row = rows
            .iter()
            .any(|r| matches!(r, RowItem::File { name, .. } if name == "b.rs"));
        assert!(has_file_row);
        // 展开顺序：目录在前（docs, src），src 展开后 lib 目录 + a.rs。
        let paths: Vec<&str> = rows
            .iter()
            .map(|r| match r {
                RowItem::Dir { name, .. } | RowItem::File { name, .. } => name.as_str(),
            })
            .collect();
        assert_eq!(
            paths,
            vec!["docs", "d.md", "src", "lib", "b.rs", "c.rs", "a.rs"]
        );
    }
}
