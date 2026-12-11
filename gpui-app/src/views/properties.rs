use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::scroll::{Scrollbar, ScrollbarAxis};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{button::Button, Icon, IconName, Sizable as _};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::{AppView, FileAction, FileOpKind};
use crate::ui::{self, badge, Palette};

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
                .child(lang.pick("SVN 属性", "SVN properties")),
        )
        .child(div().flex_1())
        .child(Input::new(&this.prop_search).small().w(px(300.)))
        .child(
            Button::new("property-search")
                .primary()
                .small()
                .icon(IconName::Search)
                .label(lang.pick("查找", "Find"))
                .on_click(cx.listener(|this, _, _, cx| this.search_properties(cx))),
        )
        .child(
            Button::new("workspace-relocate")
                .small()
                .icon(IconName::RefreshCw)
                .label(lang.pick("重定位…", "Relocate…"))
                .disabled(this.busy || this.info.is_none())
                .on_click(cx.listener(|this, _, window, cx| {
                    this.open_file_op(FileOpKind::Relocate, window, cx)
                })),
        )
        .child(
            Button::new("workspace-migrate")
                .small()
                .icon(gpui_kit::assets::IconName::GitBranch)
                .label(lang.pick("迁移到 Git…", "Migrate to Git…"))
                .disabled(this.busy)
                .on_click(cx.listener(|this, _, window, cx| {
                    let path = this.current_path.clone();
                    this.open_migrate_wizard(path, window, cx)
                })),
        );

    let palette = *p;
    let scroll = this.prop_scroll.clone();
    let count = this.prop_results.len();
    let results = if count == 0 {
        ui::empty_panel(
            IconName::Search,
            lang.pick("搜索项目文件", "Search project files"),
            lang.pick(
                "输入文件名或路径片段，查看对应的 SVN 属性。",
                "Type a file name or path fragment to inspect SVN properties.",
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
                    "property-result-list",
                    count,
                    cx.processor(
                        move |this: &mut AppView,
                              range: std::ops::Range<usize>,
                              _window: &mut Window,
                              cx: &mut Context<AppView>| {
                            let items = this.prop_results.clone();
                            let mut rows = Vec::with_capacity(range.len());
                            for index in range {
                                let Some(item) = items.get(index) else {
                                    continue;
                                };
                                let path = item.path.clone();
                                let selected = this
                                    .prop_selected
                                    .as_ref()
                                    .and_then(|details| details.info.as_ref())
                                    .is_some_and(|info| info.path.ends_with(&path));
                                let mut row = h_flex()
                                    .id(format!("prop-result-{index}"))
                                    .cursor_pointer()
                                    .items_center()
                                    .gap_2()
                                    .h(px(30.))
                                    .px_2()
                                    .border_b_1()
                                    .border_color(palette.outline_variant);
                                if selected {
                                    row = row.bg(palette.primary_container);
                                }
                                rows.push(
                                    row.child(
                                        Icon::new(crate::ui::file_type_icon(&path, item.directory))
                                            .xsmall()
                                            .text_color(palette.muted),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .overflow_hidden()
                                            .text_sm()
                                            .child(SharedString::from(path.clone())),
                                    )
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_property_file(path.clone(), cx)
                                    }))
                                    .into_any_element(),
                                );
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
    };

    let details = property_details_panel(this, window, cx, p);

    v_flex()
        .size_full()
        .child(toolbar)
        .child(
            h_flex()
                .flex_1()
                .min_h(px(0.))
                .child(
                    div()
                        .w(px(420.))
                        .h_full()
                        .flex_none()
                        .border_r_1()
                        .border_color(p.outline_variant)
                        .bg(p.surface_low)
                        .child(results),
                )
                .child(details),
        )
        .into_any_element()
}

fn property_details_panel(
    this: &mut AppView,
    _window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let lang = this.lang();
    let Some(details) = &this.prop_selected else {
        return v_flex()
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .child(ui::empty_panel(
                IconName::Inspector,
                lang.pick("选择文件查看属性", "Select a file"),
                lang.pick(
                    "属性包括版本信息、内容大小、修改时间与自定义 SVN 属性。",
                    "Details include revision info, size, modification time and custom SVN properties.",
                ),
                p,
            ))
            .into_any_element();
    };

    let mut body = v_flex().gap_2().p_4();
    body = body.child(
        h_flex()
            .gap_2()
            .items_center()
            .child(badge(
                if details.directory {
                    lang.pick("目录", "Directory")
                } else {
                    lang.pick("文件", "File")
                },
                p.primary_container,
                p.on_primary_container,
            ))
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(SharedString::from(
                        details
                            .info
                            .as_ref()
                            .map(|info| info.path.clone())
                            .unwrap_or_default(),
                    )),
            ),
    );

    if let Some(info) = &details.info {
        body = body.child(
            v_flex()
                .gap_1()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(SharedString::from(format!("URL: {}", info.url)))
                .child(SharedString::from(format!(
                    "{}: r{} · {}: {}",
                    lang.pick("版本", "Revision"),
                    info.revision,
                    lang.pick("状态", "Schedule"),
                    info.schedule
                ))),
        );
    }
    if let Some(size) = details.size {
        body = body.child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(format!("{}: {} B", lang.pick("大小", "Size"), size)),
        );
    }
    if let Some(link) = &details.link_target {
        body = body.child(div().text_xs().text_color(p.muted).child(format!(
            "{}: {}",
            lang.pick("链接目标", "Link target"),
            link
        )));
    }

    // 启用条件对齐旧版 SvnTargetOperations/SvnPropertyInspector。
    let schedule = details
        .info
        .as_ref()
        .map(|info| info.schedule.as_str())
        .unwrap_or("");
    let revision = details.info.as_ref().map(|info| info.revision).unwrap_or(0);
    let is_symlink = details.link_target.is_some();
    let can_export = details.info.is_some() && !is_symlink && schedule != "delete";
    let can_restore = details.editable && !is_symlink && schedule == "normal" && revision > 0;
    let can_move = details.info.is_some()
        && !is_symlink
        && schedule == "normal"
        && this
            .prop_selected_file
            .as_deref()
            .is_some_and(|file| file != ".");
    let can_cancel_add = schedule == "add";
    // #5 遗留入口：加入/删除/撤销/追溯，启用条件对齐旧版组件。
    let file_rel = this.prop_selected_file.clone().unwrap_or_default();
    let status_code = this
        .status_for_path(&file_rel)
        .map(|status| status.status_code.clone())
        .unwrap_or_default();
    let prop_status = this
        .status_for_path(&file_rel)
        .map(|status| status.prop_status.clone())
        .unwrap_or_default();
    let changed = !matches!(status_code.as_str(), "normal" | "none" | "")
        || !matches!(prop_status.as_str(), "normal" | "none" | "");
    let can_add = details.info.is_none()
        && !file_rel.is_empty()
        && file_rel != "."
        && !matches!(
            status_code.as_str(),
            "deleted" | "missing" | "external" | "obstructed"
        );
    let can_delete = !file_rel.is_empty()
        && file_rel != "."
        && !matches!(status_code.as_str(), "deleted" | "missing");
    let can_revert = details.info.is_some() && (changed || schedule != "normal");
    let can_blame = details.info.as_ref().is_some_and(|info| info.revision > 0)
        && !details.directory
        && !is_symlink
        && !matches!(status_code.as_str(), "unversioned" | "deleted" | "missing");
    body = body.child(
        h_flex()
            .gap_2()
            .flex_wrap()
            .mt_1()
            .child(
                Button::new("file-op-export")
                    .small()
                    .icon(IconName::ExternalLink)
                    .label(lang.pick("导出…", "Export…"))
                    .disabled(this.busy || !can_export)
                    .on_click(cx.listener(|this, _, window, cx| this.export_selected(window, cx))),
            )
            .child(
                Button::new("file-op-restore")
                    .small()
                    .icon(IconName::Undo)
                    .label(lang.pick("还原为某版本…", "Restore…"))
                    .disabled(this.busy || !can_restore)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_file_op(FileOpKind::Restore, window, cx)
                    })),
            )
            .child(
                Button::new("file-op-move")
                    .small()
                    .icon(IconName::ArrowRight)
                    .label(lang.pick("移动 / 重命名…", "Move / rename…"))
                    .disabled(this.busy || !can_move)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_file_op(FileOpKind::Move, window, cx)
                    })),
            )
            .child(
                Button::new("file-op-cancel-add")
                    .small()
                    .icon(IconName::Close)
                    .label(lang.pick("取消加入", "Cancel add"))
                    .disabled(this.busy || !can_cancel_add)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_file_op(FileOpKind::CancelAdd, window, cx)
                    })),
            )
            .child(
                Button::new("file-op-add")
                    .small()
                    .icon(IconName::Plus)
                    .label(lang.pick("加入版本控制", "Add"))
                    .disabled(this.busy || !can_add)
                    .on_click(cx.listener({
                        let target = file_rel.clone();
                        move |this, _, _, cx| {
                            this.run_file_action(target.clone(), FileAction::Add, cx)
                        }
                    })),
            )
            .child(
                Button::new("file-op-revert")
                    .small()
                    .icon(IconName::Undo2)
                    .label(lang.pick("撤销修改…", "Revert…"))
                    .disabled(this.busy || !can_revert)
                    .on_click(cx.listener({
                        let target = file_rel.clone();
                        move |this, _, _, cx| this.start_revert_review(vec![target.clone()], cx)
                    })),
            )
            .child(
                Button::new("file-op-blame")
                    .small()
                    .icon(IconName::User)
                    .label(lang.pick("逐行追溯", "Blame"))
                    .disabled(this.busy || !can_blame)
                    .on_click(cx.listener({
                        let target = file_rel.clone();
                        move |this, _, window, cx| this.open_blame(target.clone(), window, cx)
                    })),
            )
            .child(
                Button::new("file-op-delete")
                    .small()
                    .icon(IconName::Delete)
                    .label(lang.pick("删除…", "Delete…"))
                    .disabled(this.busy || !can_delete)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.open_file_op(FileOpKind::Delete, window, cx)
                    })),
            ),
    );

    body = body.child(super::section_title(
        format!(
            "{} ({})",
            lang.pick("属性", "Properties"),
            details.properties.len()
        ),
        p,
    ));

    if details.properties.is_empty() {
        body = body.child(
            div()
                .text_sm()
                .text_color(p.muted)
                .child(lang.pick("没有自定义属性。", "No custom properties.")),
        );
    } else {
        let mut rows = v_flex().gap_1();
        for property in &details.properties {
            let mut value_row = h_flex()
                .gap_2()
                .items_start()
                .px_2()
                .py_1()
                .rounded(px(6.))
                .bg(p.surface_lowest);
            value_row = value_row.child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .text_xs()
                    .font_weight(FontWeight::MEDIUM)
                    .child(SharedString::from(property.name.clone())),
            );
            value_row = value_row.child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .text_xs()
                    .text_color(p.on_surface_variant)
                    .child(SharedString::from(if property.binary {
                        lang.pick("（二进制值）", "(binary value)").to_string()
                    } else {
                        property.value.clone()
                    })),
            );
            let edit_name = property.name.clone();
            let edit_value = property.value.clone();
            let binary = property.binary;
            let delete_name = property.name.clone();
            value_row = value_row
                .child(
                    Button::new(format!("property-edit-{edit_name}"))
                        .ghost()
                        .xsmall()
                        .label(lang.pick("编辑", "Edit"))
                        .disabled(binary)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit_property_value(
                                edit_name.clone(),
                                Some(edit_value.clone()),
                                window,
                                cx,
                            )
                        })),
                )
                .child(
                    Button::new(format!("property-delete-{delete_name}"))
                        .ghost()
                        .xsmall()
                        .label(lang.pick("删除", "Delete"))
                        .disabled(binary)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.delete_property_named(delete_name.clone(), window, cx)
                        })),
                );
            rows = rows.child(value_row);
        }
        body = body.child(rows);
    }

    body = body.child(
        v_flex()
            .gap_2()
            .mt_2()
            .p_3()
            .rounded(px(8.))
            .border_1()
            .border_color(p.outline_variant)
            .bg(p.surface_low)
            .child(super::section_title(
                lang.pick("编辑或新增属性", "Edit or add a property"),
                p,
            ))
            .child(Input::new(&this.prop_name_input).small())
            .child(
                div()
                    .h(px(72.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(p.outline_variant)
                    .bg(p.surface_lowest)
                    .child(Textarea::new(&this.prop_value_input).h_full()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("property-save")
                            .primary()
                            .small()
                            .label(lang.pick("保存属性", "Save property"))
                            .disabled(this.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_property_form(window, cx)
                            })),
                    )
                    .child(
                        Button::new("property-delete-typed")
                            .small()
                            .label(lang.pick("按名称删除", "Delete by name"))
                            .disabled(this.busy)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.delete_property_form(None, window, cx)
                            })),
                    )
                    .child(
                        Button::new("property-clear-form")
                            .ghost()
                            .small()
                            .label(lang.pick("清空", "Clear"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.clear_property_form(window, cx)
                            })),
                    )
                    .child(div().flex_1())
                    .child(div().text_xs().text_color(p.muted).child(lang.pick(
                        "留空值表示设置空属性；删除请使用“按名称删除”或行内删除。",
                        "An empty value sets an empty property; use delete buttons to remove it.",
                    ))),
            ),
    );

    div()
        .id("property-detail-scroll")
        .flex_1()
        .h_full()
        .min_w(px(0.))
        .overflow_y_scroll()
        .child(body)
        .into_any_element()
}
