use std::collections::{BTreeMap, BTreeSet};

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{
    button::Button, h_flex, v_flex, Disableable as _, Icon, IconName, Sizable as _,
};
use gpui_kit::*;

use crate::app::AppView;
use crate::i18n::Lang;
use crate::model;
use crate::ui::Palette;

/// 单行影响条目：折叠展开后按深度缩进显示。
struct ImpactRow {
    path: String,
    depth: usize,
    name: String,
    dir: bool,
    has_children: bool,
    status_code: String,
}

#[derive(Default)]
struct TreeNode {
    children: BTreeMap<String, TreeNode>,
    status_code: Option<String>,
    dir: bool,
}

/// 把 revert_preview 返回的扁平路径列表组装成以 target 为根的树，再按折叠状态展平。
fn build_rows(
    entries: &[svn_core::SvnStatus],
    root: &str,
    collapsed: &BTreeSet<String>,
) -> Vec<ImpactRow> {
    let root = root.trim_matches('/');
    let prefix = if root.is_empty() {
        String::new()
    } else {
        format!("{root}/")
    };
    let mut tree = TreeNode::default();
    for entry in entries {
        let path = entry.path.trim_matches('/');
        let rel = if let Some(rest) = path.strip_prefix(prefix.as_str()) {
            rest
        } else if path == root {
            ""
        } else {
            continue;
        };
        let node = if rel.is_empty() {
            &mut tree
        } else {
            let mut node = &mut tree;
            for seg in rel.split('/') {
                node = node.children.entry(seg.to_string()).or_default()
            }
            node
        };
        node.dir = entry.directory || has_child(entries, path);
        if !matches!(entry.status_code.as_str(), "normal" | "none" | "") || entry.history {
            node.status_code = Some(display_status(entry).to_string());
        } else if matches!(
            entry.status_code.as_str(),
            "unversioned" | "ignored" | "external"
        ) {
            node.status_code = Some(entry.status_code.clone());
        }
    }
    let mut rows = Vec::new();
    collect_rows(&tree, root, 0, collapsed, &mut rows);
    rows
}

fn has_child(entries: &[svn_core::SvnStatus], parent: &str) -> bool {
    let child_prefix = format!("{parent}/");
    entries.iter().any(|e| e.path.starts_with(&child_prefix))
}

/// 与旧版 displayStatus 对齐：正常文本状态但带属性/历史变化时按修改类显示。
fn display_status(entry: &svn_core::SvnStatus) -> &'static str {
    match entry.status_code.as_str() {
        "modified" => "modified",
        "added" => "added",
        "deleted" => "deleted",
        "replaced" => "replaced",
        "missing" => "missing",
        "conflicted" => "conflicted",
        "unversioned" => "unversioned",
        "ignored" => "ignored",
        "external" => "external",
        _ => {
            if entry.text_conflicted || entry.tree_conflicted || entry.prop_status == "conflicted" {
                "conflicted"
            } else if entry.history {
                "added"
            } else if entry.prop_status == "modified" {
                "modified"
            } else {
                "normal"
            }
        }
    }
}

fn collect_rows(
    node: &TreeNode,
    path: &str,
    depth: usize,
    collapsed: &BTreeSet<String>,
    rows: &mut Vec<ImpactRow>,
) {
    let mut dirs: Vec<(&String, &TreeNode)> = node
        .children
        .iter()
        .filter(|(_, child)| child.dir || !child.children.is_empty())
        .collect();
    let mut files: Vec<(&String, &TreeNode)> = node
        .children
        .iter()
        .filter(|(_, child)| !child.dir && child.children.is_empty())
        .collect();
    dirs.sort_unstable_by(|a, b| a.0.cmp(b.0));
    files.sort_unstable_by(|a, b| a.0.cmp(b.0));
    for (name, child) in dirs.into_iter().chain(files) {
        let child_path = if path.is_empty() {
            name.clone()
        } else {
            format!("{path}/{name}")
        };
        let has_children = !child.children.is_empty();
        let is_collapsed = collapsed.contains(&child_path);
        let dir = child.dir || has_children;
        rows.push(ImpactRow {
            path: child_path.clone(),
            depth,
            name: name.clone(),
            dir,
            has_children,
            status_code: child.status_code.clone().unwrap_or_else(|| "normal".into()),
        });
        if has_children && !is_collapsed {
            collect_rows(child, &child_path, depth + 1, collapsed, rows);
        }
    }
}

const MAX_ROWS: usize = 400;

pub fn render(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(review) = this.revert_review.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let scopes: Vec<(&String, &Vec<svn_core::SvnStatus>)> =
        review.paths.iter().zip(review.groups.iter()).collect();
    let mut remaining = MAX_ROWS;
    let mut hidden = 0usize;
    let mut destructive = 0usize;

    let mut list = div()
        .id("revert-impact-list")
        .max_h(px(320.))
        .overflow_y_scroll()
        .rounded(px(6.))
        .border_1()
        .border_color(p.outline_variant)
        .py_1();

    for (root, entries) in &scopes {
        let rows = build_rows(entries, root, &review.collapsed);
        destructive += rows
            .iter()
            .filter(|r| {
                matches!(
                    r.status_code.as_str(),
                    "unversioned" | "ignored" | "external"
                )
            })
            .count();
        hidden += rows.len().saturating_sub(remaining);
        let shown = rows.len().min(remaining);
        remaining = remaining.saturating_sub(rows.len());

        // 每个撤销目标一个小节标题，带上目标自身状态徽章。
        let root_entry = entries
            .iter()
            .find(|e| e.path.trim_matches('/') == root.trim_matches('/'));
        let mut header = h_flex().items_center().gap_2().px_2().py_1();
        header = header.child(
            div()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .text_xs()
                .font_family("Menlo")
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(root.to_string())),
        );
        if let Some(entry) = root_entry {
            header = header.child(status_badge(
                &entry.status_code,
                entry.history,
                entry.prop_status == "conflicted" || entry.tree_conflicted,
                lang,
                p,
            ));
        }
        list = list.child(header);

        for row in rows.iter().take(shown) {
            let collapsed = review.collapsed.contains(&row.path);
            let mut line = h_flex()
                .id(SharedString::from(format!("revert-impact-{}", row.path)))
                .items_center()
                .gap_1()
                .h(px(26.))
                .pl(px(6. + row.depth as f32 * 14.))
                .pr_2();
            let icon = if row.dir {
                IconName::FolderOpen
            } else {
                IconName::File
            };
            let toggle_path = row.path.clone();
            let indent = if row.has_children {
                Button::new(SharedString::from(format!("revert-toggle-{}", row.path)))
                    .ghost()
                    .xsmall()
                    .icon(if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.toggle_revert_collapse(&toggle_path, cx)
                    }))
                    .into_any_element()
            } else {
                div().w(px(22.)).into_any_element()
            };
            line = line
                .child(indent)
                .child(Icon::new(icon).with_size(px(14.)).text_color(p.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_xs()
                        .child(SharedString::from(row.name.clone())),
                );
            if !matches!(row.status_code.as_str(), "normal" | "") {
                line = line.child(row_status_label(&row.status_code, lang, p));
            }
            list = list.child(line);
        }
    }

    let mut body = v_flex().gap_3();
    let scope_hint = if scopes.len() > 1 {
        match lang {
            Lang::ZhCn => format!("共 {} 个撤销目标，以下文件将受影响：", scopes.len()),
            Lang::EnUs => format!("{} revert targets with these affected files:", scopes.len()),
        }
    } else {
        String::from("")
    };
    body = body.child(
        div()
            .text_xs()
            .text_color(p.on_surface_variant)
            .child(lang.pick(
                "撤销后本地修改不可恢复。以下文件将在本次撤销范围内：",
                "Reverting discards local changes permanently. These files are in scope:",
            )),
    );
    if !scope_hint.is_empty() {
        body = body.child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .child(SharedString::from(scope_hint)),
        );
    }

    if review.loading {
        body = body.child(
            div()
                .h(px(120.))
                .flex()
                .items_center()
                .justify_center()
                .text_sm()
                .text_color(p.muted)
                .child(lang.pick("正在计算影响范围…", "Computing the affected files…")),
        );
    } else {
        if hidden > 0 {
            list = list.child(div().px_3().py_2().text_xs().text_color(p.muted).child(
                SharedString::from(match lang {
                    Lang::ZhCn => format!("还有 {hidden} 个条目未显示"),
                    Lang::EnUs => format!("{hidden} more entries not shown"),
                }),
            ));
        }
        body = body.child(list);
        if destructive > 0 {
            body = body.child(
                div()
                    .text_xs()
                    .text_color(p.warning)
                    .child(SharedString::from(match lang {
                        Lang::ZhCn => format!("其中 {destructive} 个未纳管/忽略/外部条目会随复制来源一并删除"),
                        Lang::EnUs => format!("{destructive} unversioned/ignored/external items will be removed with the copied tree"),
                    })),
            );
        }
    }

    if let Some(error) = &review.error {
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

    let all_empty = review.groups.iter().all(|g| g.is_empty());
    let mut actions = h_flex().justify_end().gap_2();
    if review.error.is_some() && !review.loading {
        actions = actions.child(
            Button::new("revert-review-reload")
                .ghost()
                .small()
                .icon(IconName::RefreshCw)
                .label(lang.pick("重新检查", "Check again"))
                .on_click(cx.listener(|this, _, _, cx| this.reload_revert_review(cx))),
        );
    }
    actions = actions.child(
        Button::new("revert-review-cancel")
            .ghost()
            .small()
            .label(lang.pick("取消", "Cancel"))
            .on_click(cx.listener(|this, _, _, cx| this.dismiss_revert_review(cx))),
    );
    actions = actions.child(
        Button::new("revert-review-confirm")
            .primary()
            .small()
            .icon(IconName::Undo2)
            .label(lang.pick("确认撤销", "Revert"))
            .disabled(review.loading || this.busy || all_empty)
            .on_click(cx.listener(|this, _, _, cx| this.confirm_revert_review(cx))),
    );

    let card = v_flex()
        .w(px(560.))
        .max_w(px(720.))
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
                        .child(lang.pick("撤销前确认", "Confirm revert")),
                ),
        )
        .child(body)
        .child(actions);

    div()
        .id("revert-review-overlay")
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

fn row_status_label(code: &str, lang: Lang, p: &Palette) -> AnyElement {
    let (bg, fg) = model::status_colors(code, p);
    let text = if matches!(code, "unversioned" | "ignored" | "external") {
        lang.pick(
            if code == "ignored" {
                "将删除(忽略)"
            } else {
                "将删除(未纳管)"
            },
            "remove with tree",
        )
    } else {
        model::status_label(code, lang)
    };
    div()
        .flex_none()
        .px_1p5()
        .rounded(px(4.))
        .bg(bg)
        .text_color(fg)
        .text_xs()
        .child(SharedString::from(text.to_string()))
        .into_any_element()
}

fn status_badge(
    code: &str,
    history: bool,
    conflicted: bool,
    lang: Lang,
    p: &Palette,
) -> AnyElement {
    let shown = match code {
        "normal" | "none" | "" if history => "added",
        "normal" | "none" | "" if conflicted => "conflicted",
        "normal" | "none" | "" => "modified",
        other => other,
    };
    row_status_label(shown, lang, p)
}

#[cfg(test)]
mod tests {
    // 注意：不能 `use super::*`，否则会引入 gpui-kit test-support 的 `test` 宏并遮蔽内置 `#[test]`。
    use super::build_rows;
    use crate::app::RevertReview;
    use std::collections::BTreeSet;

    fn entry(path: &str, status_code: &str, dir: bool) -> svn_core::SvnStatus {
        svn_core::SvnStatus {
            path: path.into(),
            directory: dir,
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

    #[test]
    fn rows_build_tree_and_honor_collapse() {
        let entries = vec![
            entry("src", "modified", true),
            entry("src/a.rs", "modified", false),
            entry("src/lib", "normal", true),
            entry("src/lib/b.rs", "added", false),
        ];
        let collapsed = BTreeSet::new();
        let rows = build_rows(&entries, "src", &collapsed);
        let paths: Vec<&str> = rows.iter().map(|r| r.path.as_str()).collect();
        // 目录排在文件之前，子行跟随父目录。
        assert_eq!(paths, vec!["src/lib", "src/lib/b.rs", "src/a.rs"]);
        assert_eq!(rows[0].depth, 0);
        assert_eq!(rows[1].depth, 1);
        assert_eq!(rows[0].name, "lib");
        assert_eq!(rows[2].status_code, "modified");

        let mut collapsed = BTreeSet::new();
        collapsed.insert("src/lib".to_string());
        let rows = build_rows(&entries, "src", &collapsed);
        let paths: Vec<&str> = rows.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths, vec!["src/lib", "src/a.rs"]);
    }

    #[test]
    fn unversioned_entries_under_copied_tree_are_kept() {
        let entries = vec![
            entry("copy", "added", true),
            entry("copy/keep.txt", "unversioned", false),
        ];
        let rows = build_rows(&entries, "copy", &BTreeSet::new());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status_code, "unversioned");
    }

    #[test]
    fn review_struct_supports_multiple_scopes() {
        let review = RevertReview {
            paths: vec!["a".into(), "b".into()],
            groups: vec![
                vec![entry("a", "modified", false)],
                vec![entry("b", "added", false)],
            ],
            collapsed: Default::default(),
            loading: false,
            error: None,
        };
        assert_eq!(review.groups.len(), 2);
        let first = build_rows(&review.groups[0], &review.paths[0], &review.collapsed);
        let second = build_rows(&review.groups[1], &review.paths[1], &review.collapsed);
        assert_eq!(first.len(), 0); // 单文件目标没有子条目
        assert_eq!(second.len(), 0);
    }
}
