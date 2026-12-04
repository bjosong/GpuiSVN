use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::diff::Diff;
use gpui_kit::component::input::Textarea;
use gpui_kit::component::{
    button::Button, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
use crate::conflict::{has_conflict_markers, ConflictMode, ConflictSide, TextStrategy, TreeChoice};
use crate::i18n::Lang;
use crate::model;
use crate::ui::{badge, Palette};

pub fn render(
    this: &mut AppView,
    window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let lang = this.lang();
    let open_editor_tooltip = this.editor_tooltip();
    let Some(details) = this.conflict.details.clone() else {
        return empty_state(this, cx, p);
    };
    let file = this.conflict.owner_file.clone().unwrap_or_default();

    let mut header = h_flex()
        .h(px(44.))
        .flex_none()
        .items_center()
        .gap_2()
        .px_3()
        .bg(p.surface_lowest)
        .border_b_1()
        .border_color(p.outline_variant)
        .child(
            Icon::new(IconName::TriangleAlert)
                .small()
                .text_color(p.warning),
        )
        .child(
            div()
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_sm()
                .font_family("Menlo")
                .child(SharedString::from(file.clone())),
        );
    if details.text {
        header = header.child(badge(
            lang.pick("文本", "text"),
            p.status_modified_bg,
            p.status_modified_fg,
        ));
    }
    if details.property {
        header = header.child(badge(
            lang.pick("属性", "property"),
            p.status_unversioned_bg,
            p.status_unversioned_fg,
        ));
    }
    if details.tree {
        header = header.child(badge(
            lang.pick("树", "tree"),
            p.status_error_bg,
            p.status_error_fg,
        ));
    }
    header = header
        .child(
            Button::new("conflict-open-file")
                .ghost()
                .xsmall()
                .icon(IconName::FileText)
                .tooltip(lang.pick("在系统中打开文件", "Open file"))
                .on_click(cx.listener(|this, _, _, _| {
                    if let (Some(workspace), Some(file)) =
                        (this.current_path.clone(), this.conflict.owner_file.clone())
                    {
                        let path = std::path::Path::new(&workspace).join(file);
                        crate::svn_bridge::open_in("default", &path.to_string_lossy());
                    }
                })),
        )
        .child(
            Button::new("conflict-open-vscode")
                .ghost()
                .xsmall()
                .icon(IconName::ExternalLink)
                .tooltip(SharedString::from(open_editor_tooltip))
                .on_click(cx.listener(|this, _, _, cx| {
                    if let (Some(workspace), Some(file)) =
                        (this.current_path.clone(), this.conflict.owner_file.clone())
                    {
                        let path = std::path::Path::new(&workspace).join(file);
                        this.open_in_editor(&path.to_string_lossy(), cx);
                    }
                })),
        )
        .child(
            Button::new("conflict-reload")
                .ghost()
                .xsmall()
                .icon(IconName::RefreshCw)
                .tooltip(lang.pick("重新读取冲突", "Reload conflict"))
                .disabled(this.conflict.loading || this.busy)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(file) = this.conflict.owner_file.clone() {
                        this.load_conflict(file, cx);
                    }
                })),
        );
    if details.text
        && this.cfg.diff_tool_preset != "none"
        && crate::svn_bridge::diff_tool_available(
            &this.cfg.diff_tool_preset,
            &this.cfg.diff_tool_path,
        )
    {
        header = header.child(
            Button::new("conflict-external")
                .ghost()
                .xsmall()
                .icon(IconName::ArrowRight)
                .label(lang.pick("外部比对", "Compare"))
                .tooltip(SharedString::from(this.diff_tool_tooltip()))
                .on_click(cx.listener(|this, _, _, cx| this.open_external_conflict_diff(cx))),
        );
    }

    let mut tabs = h_flex()
        .h(px(38.))
        .flex_none()
        .items_center()
        .gap_1()
        .px_3()
        .bg(p.surface_low)
        .border_b_1()
        .border_color(p.outline_variant);
    if details.text {
        tabs = tabs.child(tab(
            "conflict-tab-text",
            format!("{}", lang.pick("文本冲突", "Text")),
            this.conflict.mode == ConflictMode::Text,
            p,
            cx,
            ConflictMode::Text,
        ));
    }
    if details.property {
        tabs = tabs.child(tab(
            "conflict-tab-property",
            format!(
                "{} · {}",
                lang.pick("属性冲突", "Property"),
                details.properties.len()
            ),
            this.conflict.mode == ConflictMode::Property,
            p,
            cx,
            ConflictMode::Property,
        ));
    }
    if details.tree {
        tabs = tabs.child(tab(
            "conflict-tab-tree",
            lang.pick("树冲突", "Tree").to_string(),
            this.conflict.mode == ConflictMode::Tree,
            p,
            cx,
            ConflictMode::Tree,
        ));
    }
    tabs = tabs.child(tab(
        "conflict-tab-raw",
        lang.pick("原始内容", "Raw").to_string(),
        this.conflict.mode == ConflictMode::Raw,
        p,
        cx,
        ConflictMode::Raw,
    ));
    tabs = tabs.child(div().flex_1());
    if !details.unavailable.is_empty() {
        tabs = tabs.child(
            h_flex()
                .gap_1()
                .items_center()
                .text_xs()
                .text_color(p.warning)
                .child(Icon::new(IconName::TriangleAlert).xsmall())
                .child(lang.pick("部分内容不可预览", "Some content is not previewable")),
        );
    }

    let body = match this.conflict.mode {
        ConflictMode::Text => text_body(this, window, &details, p, cx),
        ConflictMode::Property => property_body(this, &details, p, cx),
        ConflictMode::Tree => tree_body(this, &details, p, cx),
        ConflictMode::Raw => raw_body(&details, p),
    };

    v_flex()
        .size_full()
        .min_w(px(0.))
        .bg(p.surface_lowest)
        .child(header)
        .child(tabs)
        .child(body)
        .child(footer(this, cx, p))
        .into_any_element()
}

fn empty_state(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let lang = this.lang();
    let mut panel = v_flex().size_full().items_center().justify_center().gap_3();
    if this.conflict.loading {
        panel = panel
            .child(
                Icon::new(IconName::Loader)
                    .with_size(px(24.))
                    .text_color(p.muted),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(p.on_surface_variant)
                    .child(lang.pick("正在读取冲突信息…", "Loading conflict details…")),
            );
    } else {
        panel = panel
            .child(
                Icon::new(IconName::TriangleAlert)
                    .with_size(px(24.))
                    .text_color(p.warning),
            )
            .child(
                div()
                    .max_w(px(420.))
                    .text_sm()
                    .text_color(p.on_surface_variant)
                    .child(this.conflict.error.clone().unwrap_or_else(|| {
                        lang.pick("没有可显示的冲突内容", "No conflict details")
                            .to_string()
                    })),
            );
        if let Some(file) = this.conflict.owner_file.clone() {
            panel = panel.child(
                Button::new("conflict-retry")
                    .small()
                    .icon(IconName::RefreshCw)
                    .label(lang.pick("重试", "Retry"))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.load_conflict(file.clone(), cx)),
                    ),
            );
        }
    }
    panel.into_any_element()
}

fn tab(
    id: &'static str,
    label: String,
    active: bool,
    p: &Palette,
    cx: &mut Context<AppView>,
    mode: ConflictMode,
) -> AnyElement {
    let mut button = h_flex()
        .id(id)
        .cursor_pointer()
        .items_center()
        .h(px(28.))
        .px_2()
        .rounded(px(6.))
        .text_xs();
    if active {
        button = button
            .bg(p.primary_container)
            .text_color(p.on_primary_container)
            .font_weight(FontWeight::MEDIUM);
    } else {
        button = button.text_color(p.on_surface_variant);
    }
    button
        .child(SharedString::from(label))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.conflict.mode = mode;
            cx.notify();
        }))
        .into_any_element()
}

fn text_body(
    this: &mut AppView,
    window: &mut Window,
    details: &svn_core::svn::ConflictDetails,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let _ = &window;
    let lang = this.lang();
    let mut body = v_flex().flex_1().min_h(px(0.)).gap_2().p_2();

    let in_blocks = !this.conflict.free_edit && !this.conflict.manual_text;
    let mut strategies = h_flex().items_center().gap_2().flex_none();
    strategies = strategies
        .child(
            Button::new("conflict-strategy-blocks")
                .xsmall()
                .label(lang.pick("按块选择", "Per block"))
                .selected(in_blocks && this.conflict.strategy == TextStrategy::Blocks)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.conflict.free_edit = false;
                    this.conflict.manual_text = false;
                    this.conflict.strategy = TextStrategy::Blocks;
                    cx.notify();
                })),
        )
        .child(
            Button::new("conflict-strategy-local")
                .xsmall()
                .label(lang.pick("整文件用本地", "Whole file: local"))
                .selected(!this.conflict.free_edit && this.conflict.strategy == TextStrategy::Local)
                .disabled(this.conflict.manual_text || details.local.is_none())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.conflict.free_edit = false;
                    this.conflict.strategy = TextStrategy::Local;
                    this.conflict.manual_text = false;
                    cx.notify();
                })),
        )
        .child(
            Button::new("conflict-strategy-incoming")
                .xsmall()
                .label(lang.pick("整文件用仓库", "Whole file: repository"))
                .selected(
                    !this.conflict.free_edit && this.conflict.strategy == TextStrategy::Incoming,
                )
                .disabled(this.conflict.manual_text || details.incoming.is_none())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.conflict.free_edit = false;
                    this.conflict.strategy = TextStrategy::Incoming;
                    this.conflict.manual_text = false;
                    cx.notify();
                })),
        )
        .child(div().flex_1())
        .child(
            Button::new("conflict-free-edit")
                .xsmall()
                .icon(IconName::Inspector)
                .label(lang.pick("应用内编辑", "Edit here"))
                .selected(this.conflict.free_edit)
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.conflict.free_edit {
                        this.conflict.free_edit = false;
                        cx.notify();
                    } else {
                        this.start_conflict_free_edit(window, cx);
                    }
                })),
        )
        .child(
            Button::new("conflict-manual-text")
                .ghost()
                .xsmall()
                .icon(IconName::FileText)
                .label(lang.pick("已在外部编辑", "Edited elsewhere"))
                .selected(this.conflict.manual_text)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.conflict.manual_text = !this.conflict.manual_text;
                    this.conflict.free_edit = false;
                    cx.notify();
                })),
        );
    body = body.child(strategies);

    if this.conflict.free_edit {
        let text = this.conflict_editor.read(cx).value();
        let markers = has_conflict_markers(&text);
        let mut status = h_flex().flex_none().items_center().gap_2();
        status = status.child(
            Icon::new(if markers {
                IconName::TriangleAlert
            } else {
                IconName::CircleCheck
            })
            .xsmall()
            .text_color(if markers { p.warning } else { p.success }),
        );
        status = status.child(
            div()
                .flex_1()
                .text_xs()
                .text_color(if markers { p.warning } else { p.muted })
                .child(if markers {
                    lang.pick(
                        "合并结果仍包含冲突标记，应用前请删除 <<<<<<<、=======、>>>>>>>。",
                        "Conflict markers remain; remove <<<<<<<, =======, >>>>>>> before applying.",
                    )
                    .to_string()
                } else {
                    lang.pick(
                        "编辑内容会直接写入工作副本；⌥↑/⌥↓ 切换冲突块，切换模式会重置此处内容。",
                        "Edits are written to the working copy; ⌥↑/⌥↓ switch blocks, changing mode resets this text.",
                    )
                    .to_string()
                }),
        );
        body = body.child(status);
        body = body.child(
            h_flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.muted)
                        .child(lang.pick("合并结果", "Merged result")),
                )
                .child(
                    Button::new("conflict-free-edit-reset")
                        .ghost()
                        .xsmall()
                        .icon(IconName::RefreshCw)
                        .label(lang.pick("重置为块合并结果", "Reset to block result"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.reset_conflict_free_edit(window, cx)
                        })),
                ),
        );
        body = body.child(
            div()
                .flex_1()
                .min_h(px(0.))
                .rounded(px(8.))
                .border_1()
                .border_color(p.outline_variant)
                .bg(p.surface_container)
                .overflow_hidden()
                .child(Textarea::new(&this.conflict_editor).h_full()),
        );
        return body.into_any_element();
    }

    if this.conflict.manual_text {
        body = body.child(
            div()
                .flex_none()
                .rounded(px(6.))
                .bg(p.primary_container)
                .px_3()
                .py_2()
                .text_xs()
                .text_color(p.on_primary_container)
                .child(lang.pick(
                    "将直接采用工作副本中的文件内容。请确认已删除全部冲突标记（<<<<<<<、=======、>>>>>>>）。",
                    "The working file will be used as-is. Remove every conflict marker first.",
                )),
        );
    }

    if details.working.is_none() {
        body = body.child(
            div()
                .p_3()
                .text_sm()
                .text_color(p.warning)
                .child(lang.pick(
                    "无法预览该文件（二进制、权限或超过 2 MB）。请使用“应用内编辑”或外部编辑器处理。",
                    "This file cannot be previewed (binary, permissions or over 2 MiB). Use in-app or external editing.",
                )),
        );
        return body.into_any_element();
    }

    // 实验性：用 GPUI Diff 组件渲染带冲突标记的工作文件，在组件内逐块选择
    // （本地 / 仓库 / 两侧拼接）；选择同步回 ConflictState，应用链路不变。
    if this.cfg.experimental_features
        && !this.conflict.manual_text
        && this.conflict.strategy == TextStrategy::Blocks
    {
        if let Some(state) = this.conflict_diff_state.clone() {
            let total = this.conflict.blocks.len();
            let remaining = this.conflict.remaining_blocks();
            let mut nav = h_flex().flex_none().items_center().gap_2().px_1();
            nav = nav
                .child(
                    div()
                        .text_xs()
                        .text_color(p.on_surface_variant)
                        .child(if total == 0 {
                            lang.pick(
                                "没有冲突标记，文件可直接应用。",
                                "No conflict markers; the file can be applied as-is.",
                            )
                            .to_string()
                        } else {
                            format!(
                                "{} {} · {} {}",
                                lang.pick("冲突块", "Blocks"),
                                total,
                                lang.pick("剩余", "remaining"),
                                remaining
                            )
                        }),
                )
                .child(div().flex_1())
                .child(
                    Button::new("conflict-comp-all-local")
                        .xsmall()
                        .label(lang.pick("全部用本地", "All local"))
                        .disabled(total == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.choose_all_conflict_blocks(ConflictSide::Local, cx)
                        })),
                )
                .child(
                    Button::new("conflict-comp-all-incoming")
                        .xsmall()
                        .label(lang.pick("全部用仓库", "All repository"))
                        .disabled(total == 0)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.choose_all_conflict_blocks(ConflictSide::Incoming, cx)
                        })),
                );
            body = body.child(nav);
            body = body.child(Diff::new(&state).flex_1().min_h(px(0.)));
            if remaining == 0 {
                if let Some(merged) = this.conflict.resolved_text() {
                    body = body.child(merged_preview(&merged, p, lang));
                }
            }
            return body.into_any_element();
        }
    }

    let total = this.conflict.blocks.len();
    let remaining = this.conflict.remaining_blocks();
    let active = this.conflict.active_block.min(total.saturating_sub(1));
    let mut nav = h_flex().flex_none().items_center().gap_2().px_1();
    nav = nav
        .child(
            Button::new("conflict-prev-block")
                .ghost()
                .xsmall()
                .label(lang.pick("上一处", "Previous"))
                .tooltip(lang.pick("上一处冲突块 (⌥↑)", "Previous block (⌥↑)"))
                .disabled(active == 0)
                .on_click(cx.listener(|this, _, _, cx| this.move_conflict_block(-1, cx))),
        )
        .child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(if total == 0 {
                    lang.pick(
                        "没有冲突标记，文件可直接应用。",
                        "No conflict markers; the file can be applied as-is.",
                    )
                    .to_string()
                } else {
                    format!(
                        "{} {} / {} · {} {}",
                        lang.pick("冲突块", "Block"),
                        active + 1,
                        total,
                        lang.pick("剩余", "remaining"),
                        remaining
                    )
                }),
        )
        .child(
            Button::new("conflict-next-block")
                .ghost()
                .xsmall()
                .label(lang.pick("下一处", "Next"))
                .tooltip(lang.pick("下一处冲突块 (⌥↓)", "Next block (⌥↓)"))
                .disabled(total == 0 || active + 1 >= total)
                .on_click(cx.listener(|this, _, _, cx| this.move_conflict_block(1, cx))),
        )
        .child(div().flex_1())
        .child(
            Button::new("conflict-all-local")
                .xsmall()
                .label(lang.pick("全部用本地", "All local"))
                .disabled(total == 0)
                .on_click(cx.listener(|this, _, _, cx| {
                    for index in 0..this.conflict.choices.len() {
                        this.conflict.choices[index] = Some(ConflictSide::Local);
                    }
                    this.conflict.strategy = TextStrategy::Blocks;
                    this.conflict.active_block = 0;
                    cx.notify();
                })),
        )
        .child(
            Button::new("conflict-all-incoming")
                .xsmall()
                .label(lang.pick("全部用仓库", "All repository"))
                .disabled(total == 0)
                .on_click(cx.listener(|this, _, _, cx| {
                    for index in 0..this.conflict.choices.len() {
                        this.conflict.choices[index] = Some(ConflictSide::Incoming);
                    }
                    this.conflict.strategy = TextStrategy::Blocks;
                    this.conflict.active_block = 0;
                    cx.notify();
                })),
        );
    body = body.child(nav);

    if total == 0 {
        body = body.child(ui_message(
            lang.pick(
                "工作文件里没有冲突标记，应用时会原样写回。",
                "The working file has no markers and will be kept unchanged.",
            ),
            p,
        ));
    } else {
        let palette = *p;
        let mut list = div()
            .id("conflict-block-scroll")
            .flex_1()
            .min_h(px(0.))
            .overflow_y_scroll()
            .track_scroll(&this.conflict_scroll);
        for (index, block) in this.conflict.blocks.iter().take(400).enumerate() {
            list = list.child(block_card(
                this,
                index,
                block,
                index == active,
                &palette,
                cx,
            ));
        }
        body = body.child(list);
    }

    if remaining == 0 {
        if let Some(merged) = this.conflict.resolved_text() {
            body = body.child(merged_preview(&merged, p, lang));
        }
    }

    body.into_any_element()
}

fn block_card(
    this: &AppView,
    index: usize,
    block: &crate::conflict::ConflictBlock,
    active: bool,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let lang = this.lang();
    let choice = this.conflict.choices.get(index).copied().flatten();
    let border = if active {
        p.primary
    } else if choice.is_none() {
        p.status_error_bg
    } else {
        p.success
    };
    let mut card = v_flex()
        .id(format!("conflict-block-{index}"))
        .gap_1()
        .p_2()
        .rounded(px(8.))
        .border_color(border)
        .bg(p.surface_low);
    card = if active {
        card.border_2()
    } else {
        card.border_1()
    };
    card = card.child(
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!(
                        "{} #{} · {} {}",
                        lang.pick("冲突块", "Block"),
                        index + 1,
                        lang.pick("行", "line"),
                        block.line
                    )),
            )
            .child(div().flex_1())
            .child(
                Button::new(format!("conflict-block-{index}-local"))
                    .xsmall()
                    .label(lang.pick("本地", "Local"))
                    .selected(choice == Some(ConflictSide::Local))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_conflict_block(index, ConflictSide::Local, cx)
                    })),
            )
            .child(
                Button::new(format!("conflict-block-{index}-incoming"))
                    .xsmall()
                    .label(lang.pick("仓库", "Repository"))
                    .selected(choice == Some(ConflictSide::Incoming))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_conflict_block(index, ConflictSide::Incoming, cx)
                    })),
            ),
    );

    let mut sources = v_flex().gap_1();
    sources = sources.child(source_row(
        lang.pick("本地", "Local"),
        &block.local,
        p.status_modified_fg,
        p,
    ));
    if let Some(base) = &block.base {
        sources = sources.child(source_row(lang.pick("基准", "Base"), base, p.muted, p));
    }
    sources = sources.child(source_row(
        lang.pick("仓库", "Repository"),
        &block.incoming,
        p.status_added_fg,
        p,
    ));
    card.child(sources)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.conflict.active_block = index;
            cx.notify();
        }))
        .into_any_element()
}

fn source_row(label: &str, value: &str, color: Rgba, p: &Palette) -> AnyElement {
    let text = truncate(value, 700);
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(label.to_string()),
        )
        .child(
            div()
                .rounded(px(4.))
                .bg(p.surface_lowest)
                .px_2()
                .py_1()
                .text_xs()
                .font_family("Menlo")
                .text_color(p.on_surface_variant)
                .child(SharedString::from(text)),
        )
        .into_any_element()
}

fn merged_preview(text: &str, p: &Palette, lang: Lang) -> AnyElement {
    let mut lines = v_flex().gap(px(1.));
    for line in text.lines().take(300) {
        lines = lines.child(
            div()
                .text_xs()
                .font_family("Menlo")
                .text_color(p.on_surface_variant)
                .child(SharedString::from(if line.is_empty() {
                    " ".to_string()
                } else {
                    line.to_string()
                })),
        );
    }
    v_flex()
        .flex_none()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.muted)
                .child(lang.pick("合并结果预览", "Merged preview")),
        )
        .child(
            div()
                .id("conflict-merged-preview")
                .max_h(px(150.))
                .overflow_y_scroll()
                .rounded(px(6.))
                .border_1()
                .border_color(p.outline_variant)
                .bg(p.surface_container)
                .p_2()
                .child(lines),
        )
        .into_any_element()
}

fn property_body(
    this: &mut AppView,
    details: &svn_core::svn::ConflictDetails,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let lang = this.lang();
    let mut body = v_flex().flex_1().min_h(px(0.)).gap_2().p_3();

    if let Some(rejection) = &details.rejection {
        body = body.child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.muted)
                        .child(lang.pick("SVN 拒绝文件", "SVN reject file")),
                )
                .child(
                    div()
                        .id("conflict-rejection-scroll")
                        .max_h(px(120.))
                        .overflow_y_scroll()
                        .rounded(px(6.))
                        .bg(p.surface_container)
                        .p_2()
                        .text_xs()
                        .font_family("Menlo")
                        .child(SharedString::from(truncate(rejection, 4000))),
                ),
        );
    }

    let readable = !details.properties.is_empty()
        && details
            .properties
            .iter()
            .all(|property| property.incoming_known);
    if !readable {
        body = body.child(
            v_flex()
                .gap_1()
                .rounded(px(6.))
                .bg(p.status_modified_bg)
                .px_3()
                .py_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(p.status_modified_fg)
                        .child(lang.pick(
                            "无法可靠解析属性冲突值，请手动处理后勾选下方选项。",
                            "Property values cannot be parsed reliably. Resolve them manually and enable the option below.",
                        )),
                ),
        );
        body = body.child(
            Button::new("conflict-property-manual")
                .small()
                .icon(IconName::Check)
                .label(lang.pick("我已在外部处理属性", "I resolved properties manually"))
                .selected(this.conflict.property_manual)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.conflict.property_manual = !this.conflict.property_manual;
                    cx.notify();
                })),
        );
        return body.into_any_element();
    }

    let index = this
        .conflict
        .property_index
        .min(details.properties.len().saturating_sub(1));
    let Some(property) = details.properties.get(index) else {
        return body.into_any_element();
    };

    let mut selector = v_flex().gap_1();
    for (position, item) in details.properties.iter().enumerate() {
        let reviewed = this
            .conflict
            .property_reviewed
            .get(position)
            .copied()
            .unwrap_or(false);
        let active = position == index;
        let mut row = h_flex()
            .id(format!("conflict-property-{position}"))
            .cursor_pointer()
            .items_center()
            .gap_2()
            .h(px(28.))
            .px_2()
            .rounded(px(6.));
        if active {
            row = row.bg(p.primary_container);
        }
        selector = selector.child(
            row.child(
                Icon::new(if reviewed {
                    IconName::CircleCheck
                } else {
                    IconName::CircleAlert
                })
                .xsmall()
                .text_color(if reviewed { p.success } else { p.warning }),
            )
            .child(
                div()
                    .text_xs()
                    .font_family("Menlo")
                    .child(SharedString::from(item.name.clone())),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.conflict.property_index = position;
                cx.notify();
            })),
        );
    }
    body = body.child(
        div()
            .id("conflict-property-list")
            .max_h(px(110.))
            .overflow_y_scroll()
            .child(selector),
    );

    let value_row = |label: &str, value: &Option<String>, color: Rgba, p: &Palette| -> AnyElement {
        v_flex()
            .gap_1()
            .child(
                div()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(label.to_string()),
            )
            .child(
                div()
                    .rounded(px(4.))
                    .bg(p.surface_container)
                    .px_2()
                    .py_1()
                    .text_xs()
                    .font_family("Menlo")
                    .child(SharedString::from(match value {
                        Some(value) => truncate(value, 900),
                        None => "（未设置）".to_string(),
                    })),
            )
            .into_any_element()
    };
    body = body
        .child(value_row(
            lang.pick("本地值", "Local value"),
            &property.local,
            p.status_modified_fg,
            p,
        ))
        .child(value_row(
            lang.pick("基准值", "Base value"),
            &property.base,
            p.muted,
            p,
        ))
        .child(value_row(
            lang.pick("仓库值", "Incoming value"),
            &property.incoming,
            p.status_added_fg,
            p,
        ));

    let current = this
        .conflict
        .property_values
        .get(index)
        .cloned()
        .unwrap_or(None);
    let local_value = property.local.clone();
    let incoming_value = property.incoming.clone();
    let incoming_known = property.incoming_known;
    let mut actions = h_flex().gap_2();
    actions = actions
        .child(
            Button::new("conflict-property-local")
                .small()
                .label(lang.pick("保留本地值", "Keep local"))
                .selected(current == local_value)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_conflict_property(local_value.clone(), cx)
                })),
        )
        .child(
            Button::new("conflict-property-incoming")
                .small()
                .label(lang.pick("使用仓库值", "Use repository"))
                .selected(incoming_known && current == incoming_value)
                .disabled(!incoming_known)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.choose_conflict_property(incoming_value.clone(), cx)
                })),
        )
        .child(
            Button::new("conflict-property-delete")
                .small()
                .label(lang.pick("删除该属性", "Delete property"))
                .selected(current.is_none())
                .on_click(cx.listener(|this, _, _, cx| this.choose_conflict_property(None, cx))),
        );
    body = body.child(actions);

    let reviewed = this
        .conflict
        .property_reviewed
        .get(index)
        .copied()
        .unwrap_or(false);
    body = body.child(
        div()
            .text_xs()
            .text_color(if reviewed { p.success } else { p.muted })
            .child(if reviewed {
                lang.pick("该属性已复核", "Property reviewed")
            } else {
                lang.pick(
                    "请选择本地值、仓库值或删除该属性",
                    "Choose local, repository or delete",
                )
            }),
    );

    body.into_any_element()
}

fn tree_body(
    this: &mut AppView,
    details: &svn_core::svn::ConflictDetails,
    p: &Palette,
    cx: &mut Context<AppView>,
) -> AnyElement {
    let lang = this.lang();
    let simple = this.conflict.simple_tree();
    let mut body = v_flex().flex_1().min_h(px(0.)).gap_3().p_4();

    body = body.child(
        div()
            .text_base()
            .font_weight(FontWeight::SEMIBOLD)
            .child(lang.pick("树冲突", "Tree conflict")),
    );

    let mut grid = v_flex().gap_2();
    grid = grid
        .child(kv_row(
            lang.pick("本地状态", "Local"),
            &localized(lang, "reason", &details.reason),
            p,
        ))
        .child(kv_row(
            lang.pick("仓库动作", "Incoming"),
            &localized(lang, "action", &details.action),
            p,
        ))
        .child(kv_row(
            lang.pick("操作来源", "Operation"),
            &localized(lang, "operation", &details.operation),
            p,
        ))
        .child(kv_row(
            lang.pick("对象类型", "Node"),
            if details.directory {
                lang.pick("目录", "directory")
            } else {
                lang.pick("文件", "file")
            },
            p,
        ));
    body = body.child(grid);

    if simple {
        body = body.child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(lang.pick(
                    "选择保留本地文件，或接受仓库的删除操作。",
                    "Keep the local file, or accept the repository deletion.",
                )),
        );
        body = body.child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("conflict-tree-working")
                        .small()
                        .label(lang.pick("保留本地文件", "Keep local file"))
                        .selected(this.conflict.tree_choice == TreeChoice::Working)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.conflict.tree_choice = TreeChoice::Working;
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("conflict-tree-delete")
                        .small()
                        .label(lang.pick("接受仓库删除", "Accept deletion"))
                        .selected(this.conflict.tree_choice == TreeChoice::Delete)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.conflict.tree_choice = TreeChoice::Delete;
                            cx.notify();
                        })),
                ),
        );
    } else {
        body = body.child(
            div()
                .rounded(px(6.))
                .bg(p.status_modified_bg)
                .px_3()
                .py_2()
                .child(
                    div()
                        .text_xs()
                        .text_color(p.status_modified_fg)
                        .child(lang.pick(
                        "这种树冲突需要手动处理后才能标记为已解决。",
                        "This tree conflict must be handled manually before marking it resolved.",
                    )),
                ),
        );
        body = body.child(
            Button::new("conflict-tree-manual")
                .small()
                .icon(IconName::Check)
                .label(lang.pick("我已手动解决树冲突", "I resolved the tree conflict"))
                .selected(this.conflict.tree_reviewed)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.conflict.tree_reviewed = !this.conflict.tree_reviewed;
                    cx.notify();
                })),
        );
    }

    body.into_any_element()
}

fn kv_row(label: &str, value: &str, p: &Palette) -> AnyElement {
    h_flex()
        .gap_3()
        .child(
            div()
                .w(px(110.))
                .flex_none()
                .text_xs()
                .text_color(p.muted)
                .child(label.to_string()),
        )
        .child(
            div()
                .flex_1()
                .text_xs()
                .child(SharedString::from(value.to_string())),
        )
        .into_any_element()
}

fn raw_body(details: &svn_core::svn::ConflictDetails, p: &Palette) -> AnyElement {
    let text = details
        .working
        .clone()
        .or_else(|| details.rejection.clone())
        .unwrap_or_else(|| "（没有可显示的内容）".to_string());
    let mut lines = v_flex().gap(px(1.)).p_2();
    for line in text.lines().take(4000) {
        lines = lines.child(
            div()
                .text_xs()
                .font_family("Menlo")
                .child(SharedString::from(line.to_string())),
        );
    }
    div()
        .id("conflict-raw-scroll")
        .flex_1()
        .min_h(px(0.))
        .overflow_y_scroll()
        .bg(p.surface_container)
        .child(lines)
        .into_any_element()
}

fn footer(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let lang = this.lang();
    let can_apply = this.conflict_can_apply(cx);
    let hint = if this.conflict.free_edit {
        if has_conflict_markers(&this.conflict_editor.read(cx).value()) {
            lang.pick(
                "合并结果仍包含冲突标记，请先删除。",
                "Conflict markers remain; remove them first.",
            )
        } else {
            lang.pick(
                "编辑中的内容会写入工作副本并标记为已解决。",
                "The edited text is written and marked resolved.",
            )
        }
    } else if !this.conflict.text_ready() {
        lang.pick(
            "请为每个冲突块选择版本，或勾选“已在外部编辑完成”。",
            "Choose a side for every conflict block, or enable the manual option.",
        )
    } else if !this.conflict.property_ready() {
        lang.pick(
            "请复核每一个属性冲突。",
            "Review every conflicting property.",
        )
    } else if !this.conflict.tree_ready() {
        lang.pick(
            "请选择树冲突的处理方式。",
            "Choose how to handle the tree conflict.",
        )
    } else {
        lang.pick(
            "应用后会写入结果并执行 svn resolve --accept working。",
            "Applying writes the result and runs svn resolve --accept working.",
        )
    };

    h_flex()
        .h(px(52.))
        .flex_none()
        .items_center()
        .gap_2()
        .px_3()
        .bg(p.surface_low)
        .border_t_1()
        .border_color(p.outline_variant)
        .child(
            div()
                .flex_1()
                .text_xs()
                .text_color(if can_apply { p.muted } else { p.warning })
                .child(SharedString::from(hint.to_string())),
        )
        .child(
            Button::new("conflict-apply")
                .primary()
                .small()
                .icon(IconName::Check)
                .label(lang.pick("应用并标记已解决", "Apply and mark resolved"))
                .tooltip(lang.pick("应用 (⌘↩ / Ctrl+回车)", "Apply (⌘↩ / Ctrl+Enter)"))
                .disabled(!can_apply || this.busy)
                .on_click(cx.listener(|this, _, _, cx| this.apply_conflict_resolution(cx))),
        )
        .into_any_element()
}

fn ui_message(text: &str, p: &Palette) -> AnyElement {
    div()
        .p_3()
        .text_sm()
        .text_color(p.on_surface_variant)
        .child(SharedString::from(text.to_string()))
        .into_any_element()
}

fn truncate(value: &str, limit: usize) -> String {
    if value.chars().count() <= limit {
        return value.to_string();
    }
    let mut result: String = value.chars().take(limit).collect();
    result.push('…');
    result
}

fn localized(lang: Lang, kind: &str, value: &str) -> String {
    let translated = match (kind, value) {
        ("operation", "update") => lang.pick("更新", "update"),
        ("operation", "merge") => lang.pick("合并", "merge"),
        ("operation", "switch") => lang.pick("切换", "switch"),
        ("reason", "edit") => lang.pick("本地已修改", "locally modified"),
        ("reason", "delete") => lang.pick("本地已删除", "locally deleted"),
        ("reason", "missing") => lang.pick("本地缺失", "locally missing"),
        ("reason", "obstructed") => lang.pick("被阻碍", "obstructed"),
        ("reason", "unversioned") => lang.pick("未纳管", "unversioned"),
        ("reason", "added") => lang.pick("本地已新增", "locally added"),
        ("action", "edit") => lang.pick("修改", "edit"),
        ("action", "delete") => lang.pick("删除", "delete"),
        ("action", "add") => lang.pick("新增", "add"),
        ("action", "replace") => lang.pick("替换", "replace"),
        _ => "",
    };
    if translated.is_empty() {
        format!("{value} ({kind})")
    } else {
        format!("{translated} ({value})")
    }
}

#[allow(dead_code)]
fn file_is_conflicted(this: &AppView) -> bool {
    this.selected_file
        .as_ref()
        .and_then(|file| this.statuses.iter().find(|status| &status.path == file))
        .is_some_and(model::is_conflicted)
}
