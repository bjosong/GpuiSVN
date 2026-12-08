use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::{
    button::Button, h_flex, v_flex, Disableable as _, Icon, IconName, Sizable as _,
};
use gpui_kit::*;

use crate::app::{AppView, BatchOp};
use crate::ui::Palette;

/// 破坏性批量操作的统一确认浮层（当前用于删除未纳管文件）。
pub fn render(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(pending) = this.confirm.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let (files, title, body) = match &pending.op {
        BatchOp::Delete(files) => (
            files,
            lang.pick("确认删除未纳管文件", "Confirm deleting unversioned files"),
            lang.pick(
                "这些文件未纳入版本控制，删除后无法通过 SVN 恢复。",
                "These files are not under version control; SVN cannot restore them after deletion.",
            ),
        ),
        BatchOp::Add(files) => (
            files,
            lang.pick("确认加入版本控制", "Confirm adding to version control"),
            lang.pick("选中的文件将被 svn add 标记。", "The selected files will be marked by svn add."),
        ),
        BatchOp::Resolve(files) => (
            files,
            lang.pick("确认标记冲突已解决", "Confirm marking conflicts resolved"),
            lang.pick(
                "冲突将按本地版本标记为已解决，冲突文件内容保持不变。",
                "Conflicts will be marked resolved keeping the working copy; file contents stay unchanged.",
            ),
        ),
    };

    let preview_limit = 8;
    let mut list = v_flex().gap_1();
    for file in files.iter().take(preview_limit) {
        list = list.child(
            div()
                .text_xs()
                .font_family("Menlo")
                .overflow_hidden()
                .child(SharedString::from(file.clone())),
        );
    }
    if files.len() > preview_limit {
        list = list.child(
            div()
                .text_xs()
                .text_color(p.muted)
                .child(SharedString::from(match lang {
                    crate::i18n::Lang::ZhCn => format!("… 共 {} 项", files.len()),
                    crate::i18n::Lang::EnUs => format!("… {} items in total", files.len()),
                })),
        );
    }

    let card = v_flex()
        .w(px(480.))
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
                        .child(SharedString::from(title.to_string())),
                ),
        )
        .child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(SharedString::from(body.to_string())),
        )
        .child(
            div()
                .id("confirm-file-list")
                .max_h(px(220.))
                .overflow_y_scroll()
                .rounded(px(6.))
                .border_1()
                .border_color(p.outline_variant)
                .p_2()
                .child(list),
        )
        .child(
            h_flex()
                .justify_end()
                .gap_2()
                .child(
                    Button::new("confirm-cancel")
                        .ghost()
                        .small()
                        .label(lang.pick("取消", "Cancel"))
                        .on_click(cx.listener(|this, _, _, cx| this.dismiss_confirm(cx))),
                )
                .child(
                    Button::new("confirm-ok")
                        .primary()
                        .small()
                        .icon(IconName::Check)
                        .label(lang.pick("确认执行", "Confirm"))
                        .disabled(this.busy)
                        .on_click(cx.listener(|this, _, _, cx| this.accept_confirm(cx))),
                ),
        );

    div()
        .id("batch-confirm-overlay")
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
