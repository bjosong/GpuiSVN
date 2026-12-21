use gpui_kit::assets::IconName as Asset;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    button::Button, h_flex, v_flex, Disableable as _, Icon, IconName, Sizable as _,
};
use gpui_kit::*;

use crate::app::{AppView, BranchKind, BranchPickerTarget, MergeMode};
use crate::ui::Palette;

/// 模式/类型切换按钮的选中态。
fn toggle(active: bool, button: Button) -> Button {
    if active {
        button.primary()
    } else {
        button
    }
}

fn card_shell(p: &Palette, icon: Asset, title: &str, hint: &str) -> Div {
    v_flex()
        .w(px(560.))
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
                .child(Icon::new(icon).with_size(px(20.)).text_color(p.primary))
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(title.to_string())),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(SharedString::from(hint.to_string())),
        )
}

fn overlay(card: Div, id: &'static str) -> AnyElement {
    div()
        .id(id)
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

fn mono_line(text: String, p: &Palette) -> AnyElement {
    div()
        .text_xs()
        .font_family("Menlo")
        .text_color(p.on_surface_variant)
        .overflow_hidden()
        .child(SharedString::from(text))
        .into_any_element()
}

fn dialog_error(error: &Option<String>, p: &Palette) -> Option<AnyElement> {
    error.as_ref().map(|message| {
        div()
            .text_xs()
            .text_color(p.warning)
            .child(SharedString::from(message.clone()))
            .into_any_element()
    })
}

/// 分支/标签创建浮层（对应 IDEA 的 Branches 对话框）。
pub fn render_branch(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(dialog) = this.branch_dialog.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let info_url = this
        .info
        .as_ref()
        .map(|info| info.url.clone())
        .unwrap_or_default();
    let root = this
        .info
        .as_ref()
        .map(|info| info.repository_root.clone())
        .unwrap_or_default();
    let name = dialog.name.read(cx).value().trim().to_string();
    let target = crate::app::branch_target_url(&root, dialog.kind, &name)
        .unwrap_or_else(|| format!("{root}/…"));

    let kind_toggle = h_flex()
        .items_center()
        .gap_2()
        .child(toggle(
            dialog.kind == BranchKind::Branch,
            Button::new("branch-kind-branch")
                .small()
                .icon(Asset::GitBranch)
                .label(lang.pick("分支", "Branch"))
                .on_click(
                    cx.listener(|this, _, _, cx| this.set_branch_kind(BranchKind::Branch, cx)),
                ),
        ))
        .child(toggle(
            dialog.kind == BranchKind::Tag,
            Button::new("branch-kind-tag")
                .small()
                .icon(Asset::Tag)
                .label(lang.pick("标签", "Tag"))
                .on_click(cx.listener(|this, _, _, cx| this.set_branch_kind(BranchKind::Tag, cx))),
        ));

    let mut card = card_shell(
        p,
        Asset::GitBranch,
        lang.pick("创建分支 / 标签", "Create branch / tag"),
        lang.pick(
            "在仓库中把当前分支复制为新分支或标签（svn copy），不影响本地内容；可选择创建后把工作副本切换到新分支。",
            "Copy the current branch to a new branch or tag in the repository (svn copy); optionally switch the working copy to it.",
        ),
    )
    .child(mono_line(format!("{} → {}", info_url, target), p))
    .child(kind_toggle)
    .child(Input::new(&dialog.name).small().w_full())
    .child(Input::new(&dialog.revision).small().w_full())
    .child(Input::new(&dialog.message).small().w_full());

    if dialog.kind == BranchKind::Branch {
        card = card.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    Checkbox::new("branch-switch-after")
                        .checked(dialog.switch_after)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_branch_switch(cx))),
                )
                .child(div().text_xs().child(lang.pick(
                    "创建后切换到新分支",
                    "Switch working copy to the new branch",
                ))),
        );
    }
    if let Some(error) = dialog_error(&dialog.error, p) {
        card = card.child(error);
    }
    card = card.child(
        h_flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("branch-cancel")
                    .ghost()
                    .small()
                    .label(lang.pick("取消", "Cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_branch_dialog(cx))),
            )
            .child(
                Button::new("branch-submit")
                    .primary()
                    .small()
                    .icon(Asset::GitBranch)
                    .label(lang.pick("创建", "Create"))
                    .disabled(this.busy)
                    .on_click(
                        cx.listener(|this, _, window, cx| this.submit_branch_dialog(window, cx)),
                    ),
            ),
    );
    overlay(card, "branch-dialog-overlay")
}

/// 切换分支浮层（对应 IDEA 的 Update… → Checkout Working Copy to Branch）。
pub fn render_switch(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(dialog) = this.switch_dialog.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let current = this
        .info
        .as_ref()
        .map(|info| info.url.clone())
        .unwrap_or_default();
    let mut card = card_shell(
        p,
        Asset::Repeat,
        lang.pick("切换到分支", "Switch to branch"),
        lang.pick(
            "把工作副本原地切换到目标分支 URL（svn switch），本地未提交修改会保留；有冲突时先在工作区解决。",
            "Switch the working copy to the target branch URL in place (svn switch); uncommitted changes are kept.",
        ),
    )
    .child(mono_line(current, p))
    .child(Input::new(&dialog.url).small().w_full())
    .child(
        h_flex().gap_2().child(
            Button::new("switch-pick-branch")
                .outline()
                .small()
                .icon(Asset::GitBranch)
                .label(lang.pick("选择分支…", "Pick branch…"))
                .on_click(cx.listener(|this, _, _, cx| {
                    this.open_branch_picker(BranchPickerTarget::Switch, cx)
                })),
        ).child(
            Button::new("switch-browse-repo")
                .outline()
                .small()
                .icon(IconName::Network)
                .label(lang.pick("浏览…", "Browse…"))
                .on_click(cx.listener(|this, _, _, cx| this.browse_switch_remote(cx))),
        ),
    );
    if let Some(error) = dialog_error(&dialog.error, p) {
        card = card.child(error);
    }
    card = card.child(
        h_flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("switch-cancel")
                    .ghost()
                    .small()
                    .label(lang.pick("取消", "Cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_switch_dialog(cx))),
            )
            .child(
                Button::new("switch-submit")
                    .primary()
                    .small()
                    .icon(Asset::Repeat)
                    .label(lang.pick("切换", "Switch"))
                    .disabled(this.busy)
                    .on_click(cx.listener(|this, _, _, cx| this.submit_switch_dialog(cx))),
            ),
    );
    overlay(card, "switch-dialog-overlay")
}

fn format_ranges(ranges: &[svn_core::svn::RevisionRange]) -> String {
    ranges
        .iter()
        .map(|range| {
            let mut text = range.as_merge_arg();
            if range.partial {
                text.push('*');
            }
            text
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// 合并浮层：源/模式/区间 → dry-run 预览 → 应用到工作副本。
pub fn render_merge(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(dialog) = this.merge_dialog.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let mode_toggle = h_flex()
        .items_center()
        .gap_2()
        .child(toggle(
            dialog.mode == MergeMode::Branch,
            Button::new("merge-mode-branch")
                .small()
                .icon(Asset::GitMerge)
                .label(lang.pick("分支全部可合并版本", "All eligible from branch"))
                .on_click(cx.listener(|this, _, _, cx| this.set_merge_mode(MergeMode::Branch, cx))),
        ))
        .child(toggle(
            dialog.mode == MergeMode::Range,
            Button::new("merge-mode-range")
                .small()
                .icon(Asset::ArrowRightLeft)
                .label(lang.pick("版本区间", "Range of revisions"))
                .on_click(cx.listener(|this, _, _, cx| this.set_merge_mode(MergeMode::Range, cx))),
        ));

    let mut card = card_shell(
        p,
        Asset::GitMerge,
        lang.pick("合并分支", "Merge"),
        lang.pick(
            "把源分支的修改合并到当前工作副本（svn merge），先预览再应用；合并结果留在工作副本中，审阅后再提交。",
            "Merge a source branch into the working copy (svn merge); preview first, then apply. Results stay uncommitted until you commit.",
        ),
    )
    .child(mode_toggle)
    .child(
        h_flex()
            .items_center()
            .gap_2()
            .child(div().flex_1().child(Input::new(&dialog.source).small().w_full()))
            .child(
                Button::new("merge-pick-branch")
                    .outline()
                    .small()
                    .icon(Asset::GitBranch)
                    .label(lang.pick("选择分支…", "Pick branch…"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.open_branch_picker(BranchPickerTarget::MergeSource, cx)
                    })),
            )
            .child(
                Button::new("merge-eligible")
                    .outline()
                    .small()
                    .icon(Asset::Search)
                    .label(lang.pick("未合并版本", "Eligible"))
                    .disabled(dialog.loading || dialog.mode != MergeMode::Branch)
                    .on_click(cx.listener(|this, _, _, cx| this.load_merge_eligible(cx))),
            ),
    );

    if dialog.mode == MergeMode::Branch {
        let eligible = match &dialog.eligible {
            Some(ranges) if ranges.is_empty() => lang
                .pick("（无未合并版本）", "(nothing eligible)")
                .to_string(),
            Some(ranges) => format_ranges(ranges),
            None => lang.pick("尚未查询", "not queried yet").to_string(),
        };
        card = card.child(mono_line(format!("eligible: {eligible}"), p));
    } else {
        card = card.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&dialog.from_rev).small().w_full()),
                )
                .child(div().text_xs().child("→"))
                .child(
                    div()
                        .flex_1()
                        .child(Input::new(&dialog.to_rev).small().w_full()),
                ),
        );
    }
    card = card.child(Input::new(&dialog.target).small().w_full());

    if let Some(preview) = dialog.preview.clone() {
        let mut rows = v_flex().gap_1().max_h(px(220.)).overflow_hidden();
        for change in preview.changes.iter().take(200) {
            rows = rows.child(
                h_flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_family("Menlo")
                            .w(px(18.))
                            .text_color(if change.action == "C" {
                                p.warning
                            } else {
                                p.primary
                            })
                            .child(SharedString::from(change.action.clone())),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family("Menlo")
                            .flex_1()
                            .overflow_hidden()
                            .child(SharedString::from(change.path.clone())),
                    ),
            );
        }
        if preview.changes.is_empty() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child(lang.pick("预演结果：没有需要合并的变更", "Preview: nothing to merge")),
            );
        }
        let summary = if preview.has_conflicts {
            lang.pick(
                "预演检测到冲突，应用后需在工作区解决",
                "Preview reports conflicts; resolve them after applying",
            )
            .to_string()
        } else {
            format!(
                "{}: {}",
                lang.pick("预演通过", "Preview ok"),
                preview.changes.len()
            )
        };
        let summary_color = if preview.has_conflicts {
            p.warning
        } else {
            p.muted
        };
        card = card
            .child(rows)
            .child(div().text_xs().text_color(summary_color).child(summary));
    }
    if let Some(error) = dialog_error(&dialog.error, p) {
        card = card.child(error);
    }

    let mut actions = h_flex().justify_end().gap_2().child(
        Button::new("merge-cancel")
            .ghost()
            .small()
            .label(lang.pick("取消", "Cancel"))
            .on_click(cx.listener(|this, _, _, cx| this.close_merge_dialog(cx))),
    );
    if dialog.loading {
        actions = actions.child(
            Button::new("merge-busy")
                .primary()
                .small()
                .icon(Asset::Loader)
                .label(lang.pick("预演中…", "Previewing…")),
        );
    } else {
        actions = actions.child(
            Button::new("merge-preview")
                .outline()
                .small()
                .icon(Asset::Eye)
                .label(lang.pick("预览合并", "Preview"))
                .disabled(this.busy)
                .on_click(cx.listener(|this, _, _, cx| this.preview_merge(cx))),
        );
        actions = actions.child(
            Button::new("merge-apply")
                .primary()
                .small()
                .icon(Asset::GitMerge)
                .label(lang.pick("应用合并", "Apply"))
                .disabled(this.busy || dialog.preview.is_none())
                .on_click(cx.listener(|this, _, _, cx| this.apply_merge(cx))),
        );
    }
    card = card.child(actions);
    overlay(card, "merge-dialog-overlay")
}

/// 仓库标准布局的分支/标签选择浮层，点击条目回填到打开它的对话框。
pub fn render_branch_picker(
    this: &mut AppView,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let Some(picker) = this.branch_picker.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let mut card = card_shell(
        p,
        Asset::GitBranch,
        lang.pick("选择分支 / 标签", "Pick branch / tag"),
        lang.pick(
            "列出仓库 trunk/branches/tags 标准布局，点击条目填入 URL；布局不同的仓库请手动填写。",
            "Lists the repository trunk/branches/tags layout; click an entry to fill the URL.",
        ),
    );
    if picker.loading {
        card = card.child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    Icon::new(Asset::Loader)
                        .with_size(px(16.))
                        .text_color(p.muted),
                )
                .child(
                    div()
                        .text_xs()
                        .child(lang.pick("读取仓库布局中…", "Loading repository layout…")),
                ),
        );
    } else {
        let mut rows = v_flex().gap_1().max_h(px(320.)).overflow_hidden();
        for entry in picker.entries.clone() {
            let url = entry.url.clone();
            rows = rows.child(
                div()
                    .id(SharedString::from(format!("branch-pick-{}", entry.url)))
                    .cursor_pointer()
                    .rounded(px(6.))
                    .px_2()
                    .py_1()
                    .hover(|style| style.bg(p.surface_container))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.pick_branch(url.clone(), window, cx)
                    }))
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .text_sm()
                                    .w(px(180.))
                                    .flex_none()
                                    .overflow_hidden()
                                    .child(SharedString::from(entry.label.clone())),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_family("Menlo")
                                    .flex_1()
                                    .overflow_hidden()
                                    .text_color(p.muted)
                                    .child(SharedString::from(entry.url.clone())),
                            ),
                    ),
            );
        }
        if picker.entries.is_empty() && picker.error.is_none() {
            rows = rows.child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child(lang.pick("未找到分支条目", "No branches found")),
            );
        }
        card = card.child(rows);
    }
    if let Some(error) = dialog_error(&picker.error, p) {
        card = card.child(error);
    }
    card = card.child(
        h_flex().justify_end().child(
            Button::new("branch-picker-cancel")
                .ghost()
                .small()
                .label(lang.pick("关闭", "Close"))
                .on_click(cx.listener(|this, _, _, cx| this.close_branch_picker(cx))),
        ),
    );
    overlay(card, "branch-picker-overlay")
}
