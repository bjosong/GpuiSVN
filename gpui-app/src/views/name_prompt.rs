use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::{button::Button, h_flex, v_flex, Icon, IconName, Sizable as _};
use gpui_kit::*;

use crate::app::{AppView, NamePromptTarget};
use crate::ui::Palette;

/// 侧边栏分组名与工作副本显示名的输入浮层。
pub fn render(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(prompt) = this.name_prompt.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let (title, hint, confirm_label) = match &prompt.target {
        NamePromptTarget::NewGroup => (
            lang.pick("新建分组", "New group"),
            lang.pick(
                "分组只影响侧边栏的归类和显示，SVN 路径与磁盘目录不变。",
                "Groups only organise the sidebar; SVN paths and folders stay the same.",
            ),
            lang.pick("创建", "Create"),
        ),
        NamePromptTarget::RenameGroup { .. } => (
            lang.pick("重命名分组", "Rename group"),
            lang.pick(
                "组内工作副本会跟着改到新名称，不会删除本地文件。",
                "Members follow the new name; local files are never deleted.",
            ),
            lang.pick("保存", "Save"),
        ),
        NamePromptTarget::DisplayName { .. } => (
            lang.pick("设置显示名", "Set display name"),
            lang.pick(
                "用于区分同名目录（例如多个 03-Build）。留空恢复目录名。",
                "Distinguish identically named folders (e.g. several 03-Build). Leave empty to restore the folder name.",
            ),
            lang.pick("保存", "Save"),
        ),
    };
    let target_label = match &prompt.target {
        NamePromptTarget::NewGroup => String::new(),
        NamePromptTarget::RenameGroup { name } => name.clone(),
        NamePromptTarget::DisplayName { path } => path.clone(),
    };

    let mut card = v_flex()
        .w(px(460.))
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
                    Icon::new(IconName::Replace)
                        .with_size(px(20.))
                        .text_color(p.primary),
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
        );

    if !target_label.is_empty() {
        card = card.child(
            div()
                .text_xs()
                .font_family("Menlo")
                .overflow_hidden()
                .child(SharedString::from(target_label)),
        );
    }
    card = card.child(Input::new(&prompt.input).small().w_full());
    if let Some(error) = &prompt.error {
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
                Button::new("name-prompt-cancel")
                    .ghost()
                    .small()
                    .label(lang.pick("取消", "Cancel"))
                    .on_click(cx.listener(|this, _, _, cx| this.close_name_prompt(cx))),
            )
            .child(
                Button::new("name-prompt-submit")
                    .primary()
                    .small()
                    .label(lang.pick(confirm_label, confirm_label))
                    .on_click(cx.listener(|this, _, _, cx| this.submit_name_prompt(cx))),
            ),
    );

    div()
        .id("name-prompt-overlay")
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
