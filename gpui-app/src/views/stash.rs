use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, Icon, IconName, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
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
                .child(lang.pick("本地暂存", "Local stashes")),
        )
        .child(badge(
            this.stashes.len().to_string(),
            p.surface_container_high,
            p.on_surface_variant,
        ))
        .child(div().flex_1())
        .child(
            Button::new("stash-current")
                .primary()
                .small()
                .icon(IconName::Inbox)
                .label(lang.pick("暂存选中文件", "Stash selected file"))
                .disabled(this.busy || this.selected_file.is_none())
                .on_click(cx.listener(|this, _, _, cx| this.stash_selected(cx))),
        );

    let has_any = !this.stashes.is_empty() || !this.unversioned_stashes.is_empty();
    let body = if !has_any {
        ui::empty_panel(
            IconName::Inbox,
            lang.pick("暂无暂存", "No stashes yet"),
            lang.pick(
                "在差异页“暂存整文件”，或在未纳管文件上使用“暂存未纳管”。",
                "Use “Stash file” on a diff, or “Stash unversioned” for unversioned paths.",
            ),
            p,
        )
    } else {
        let mut list = v_flex().gap_2().p_3();

        if !this.stashes.is_empty() {
            list = list.child(super::section_title(
                lang.pick("工作区改动暂存", "Working copy stashes"),
                p,
            ));
            for entry in this.stashes.clone() {
                let id = entry.id.clone();
                let mut card = h_flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.outline_variant)
                    .bg(p.surface_lowest);
                card = card
                    .child(Icon::new(IconName::Inbox).small().text_color(p.primary))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .overflow_hidden()
                                    .child(SharedString::from(entry.file.clone())),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(SharedString::from(entry.message.clone()))
                                    .child("·")
                                    .child(SharedString::from(entry.created.clone()))
                                    .child(if entry.applied {
                                        lang.pick("已恢复", "applied")
                                    } else {
                                        ""
                                    }),
                            ),
                    )
                    .child(
                        Button::new(format!("stash-apply-{id}"))
                            .small()
                            .icon(IconName::Undo2)
                            .label(lang.pick("恢复", "Apply"))
                            .disabled(this.busy)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| this.apply_stash(id.clone(), cx)
                            })),
                    )
                    .child(
                        Button::new(format!("stash-delete-{id}"))
                            .ghost()
                            .small()
                            .icon(IconName::Delete)
                            .tooltip(lang.pick("删除暂存", "Delete stash"))
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| this.remove_stash(id.clone(), cx)
                            })),
                    );
                list = list.child(card);
            }
        }

        if !this.unversioned_stashes.is_empty() {
            list = list.child(super::section_title(
                lang.pick("未纳管文件快照", "Unversioned snapshots"),
                p,
            ));
            for entry in this.unversioned_stashes.clone() {
                let id = entry.id.clone();
                let summary = entry.files.join(", ");
                let count = entry.files.len();
                let mut card = h_flex()
                    .items_center()
                    .gap_3()
                    .p_3()
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.outline_variant)
                    .bg(p.surface_lowest);
                card = card
                    .child(
                        Icon::new(IconName::FolderClosed)
                            .small()
                            .text_color(p.warning),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .overflow_hidden()
                                    .child(SharedString::from(format!("{} ({count})", summary))),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(SharedString::from(entry.message.clone()))
                                    .child("·")
                                    .child(SharedString::from(entry.created.clone()))
                                    .child(if entry.applied {
                                        lang.pick("已恢复", "applied")
                                    } else {
                                        ""
                                    }),
                            ),
                    )
                    .child(
                        Button::new(format!("unstash-apply-{id}"))
                            .small()
                            .icon(IconName::Undo2)
                            .label(lang.pick("恢复", "Restore"))
                            .disabled(this.busy)
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| this.apply_unversioned_stash(id.clone(), cx)
                            })),
                    )
                    .child(
                        Button::new(format!("unstash-delete-{id}"))
                            .ghost()
                            .small()
                            .icon(IconName::Delete)
                            .tooltip(lang.pick("删除快照", "Delete snapshot"))
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, _, _, cx| this.remove_unversioned_stash(id.clone(), cx)
                            })),
                    );
                list = list.child(card);
            }
        }

        div()
            .id("stash-scroll")
            .size_full()
            .overflow_y_scroll()
            .child(list)
            .into_any_element()
    };

    v_flex()
        .size_full()
        .child(toolbar)
        .child(div().flex_1().min_h(px(0.)).child(body))
        .into_any_element()
}
