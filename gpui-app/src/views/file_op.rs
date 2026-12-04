use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    button::Button, h_flex, v_flex, Disableable as _, Icon, IconName, Sizable as _,
};
use gpui_kit::*;

use crate::app::{AppView, FileOpKind};
use crate::ui::Palette;

/// 属性页文件操作的输入/确认浮层（还原、取消加入、移动、重定位）。
pub fn render(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(dialog) = this.file_op.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let (title, hint, needs_input, confirm_label) = match dialog.kind {
        FileOpKind::Restore => (
            lang.pick("还原为指定版本", "Restore to revision"),
            lang.pick(
                "把所选文件还原到某个历史版本内容；本地未提交的修改会被覆盖。",
                "Restore the selected file to a historical revision; uncommitted local changes are overwritten.",
            ),
            true,
            lang.pick("还原", "Restore"),
        ),
        FileOpKind::CancelAdd => (
            lang.pick("取消加入版本控制", "Cancel add"),
            lang.pick(
                "撤销 svn add 标记，文件回到未纳管状态，磁盘内容保持不变。",
                "Undo the svn add mark; the file stays on disk as unversioned.",
            ),
            false,
            lang.pick("取消加入", "Cancel add"),
        ),
        FileOpKind::Move => (
            lang.pick("移动 / 重命名", "Move / rename"),
            lang.pick(
                "输入目标绝对路径（svn move），路径末尾即新名称。",
                "Enter an absolute destination path (svn move); the last segment is the new name.",
            ),
            true,
            lang.pick("执行移动", "Move"),
        ),
        FileOpKind::Relocate => (
            lang.pick("重定位工作副本", "Relocate working copy"),
            lang.pick(
                "仅更换仓库根 URL，不改动本地内容；其他指向旧 URL 的保存项可能受影响。",
                "Change the repository root URL only; saved items pointing at the old URL may be affected.",
            ),
            true,
            lang.pick("重定位", "Relocate"),
        ),
        FileOpKind::Delete => (
            lang.pick("删除目标", "Delete target"),
            if dialog.versioned {
                lang.pick(
                    "svn delete 会从磁盘移除并标记为已删除，之后可用撤销恢复。",
                    "svn delete removes it from disk and marks it deleted; revert can restore it.",
                )
            } else {
                lang.pick(
                    "该文件未纳入版本控制，删除后无法通过 SVN 恢复。",
                    "This file is unversioned; SVN cannot restore it after deletion.",
                )
            },
            false,
            lang.pick("删除", "Delete"),
        ),
    };

    let mut card = v_flex()
        .w(px(520.))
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
                    Icon::new(
                        if matches!(
                            dialog.kind,
                            FileOpKind::Restore | FileOpKind::CancelAdd | FileOpKind::Delete
                        ) {
                            IconName::TriangleAlert
                        } else {
                            IconName::Info
                        },
                    )
                    .with_size(px(20.))
                    .text_color(
                        if matches!(dialog.kind, FileOpKind::Restore | FileOpKind::Delete) {
                            p.warning
                        } else {
                            p.primary
                        },
                    ),
                )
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
        .child(
            div()
                .text_xs()
                .font_family("Menlo")
                .overflow_hidden()
                .child(SharedString::from(if dialog.kind == FileOpKind::Relocate {
                    this.current_path.clone().unwrap_or_default()
                } else {
                    dialog.file.clone()
                })),
        );

    if needs_input {
        card = card.child(Input::new(&dialog.input).small().w_full());
    }
    if let Some(error) = &dialog.error {
        card = card.child(
            div()
                .text_xs()
                .text_color(p.warning)
                .child(SharedString::from(error.clone())),
        );
    }

    card = card.child(
        h_flex()
            .justify_end()
            .gap_2()
            .child(
                Button::new("file-op-cancel")
                    .ghost()
                    .small()
                    .label(lang.pick("取消", "Cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_file_op(cx))),
            )
            .child(
                Button::new("file-op-submit")
                    .primary()
                    .small()
                    .label(lang.pick(confirm_label, confirm_label))
                    .disabled(this.busy)
                    .on_click(cx.listener(|this, _, window, cx| this.submit_file_op(window, cx))),
            ),
    );

    div()
        .id("file-op-overlay")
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
