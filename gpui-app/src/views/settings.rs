use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::{Input, Textarea};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::{
    button::Button, ActiveTheme as _, Icon, IconName, Selectable as _, Sizable as _,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
use crate::ui::{self, Palette};

pub fn render(
    this: &mut AppView,
    _window: &mut Window,
    cx: &mut Context<AppView>,
    p: &Palette,
) -> AnyElement {
    let lang = this.lang();
    let app_icon = if cx.theme().is_dark() {
        "icons/gpuisvn-dark.png"
    } else {
        "icons/gpuisvn.png"
    };
    let theme = this.cfg.theme.to_ascii_lowercase();
    let runtime = this.runtime.as_ref().map(|info| {
        (
            info.version.clone(),
            info.path.to_string_lossy().into_owned(),
            match info.source {
                "custom" => lang.pick("自定义路径", "Custom path"),
                "bundled" => lang.pick("内置", "Bundled"),
                _ => lang.pick("系统", "System"),
            },
        )
    });

    let mut content = v_flex().gap_3().p_4().max_w(px(880.));

    // Appearance
    content = content.child(setting_card(
        lang.pick("外观", "Appearance"),
        v_flex()
            .gap_3()
            .child(setting_row(
                lang.pick("主题", "Theme"),
                lang.pick(
                    "跟随系统外观，或固定为浅色 / 深色。",
                    "Follow the system appearance, or pin light / dark.",
                ),
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("theme-light")
                            .small()
                            .icon(IconName::Sun)
                            .label(lang.pick("浅色", "Light"))
                            .selected(theme == "light")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_theme("light", cx);
                            })),
                    )
                    .child(
                        Button::new("theme-dark")
                            .small()
                            .icon(IconName::Moon)
                            .label(lang.pick("深色", "Dark"))
                            .selected(theme == "dark")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_theme("dark", cx);
                            })),
                    )
                    .child(
                        Button::new("theme-auto")
                            .small()
                            .icon(AssetIconName::Monitor)
                            .label(lang.pick("跟随系统", "System"))
                            .selected(theme == "auto")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.set_theme("auto", cx);
                            })),
                    )
                    .into_any_element(),
                p,
            ))
            .child(setting_row(
                lang.pick("语言", "Language"),
                lang.pick("界面文案语言。", "Interface copy language."),
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("lang-zh")
                            .small()
                            .label("简体中文")
                            .selected(lang == crate::i18n::Lang::ZhCn)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.set_language("zh-CN", window, cx);
                            })),
                    )
                    .child(
                        Button::new("lang-en")
                            .small()
                            .label("English")
                            .selected(lang == crate::i18n::Lang::EnUs)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.set_language("en-US", window, cx);
                            })),
                    )
                    .into_any_element(),
                p,
            )),
        p,
    ));

    // Open with
    let editor_note = lang.pick(
        "打开文件时默认使用系统默认应用。可以指定常用开发编辑器；编辑器不可用时自动回退到系统默认。",
        "Files open in the system default app. Choose a developer editor here; the system default is used when it is unavailable.",
    );
    let mut editor_presets = h_flex().gap_2().flex_wrap();
    for (id, label) in [
        ("system", lang.pick("系统默认", "System default")),
        ("vscode", "VS Code"),
        ("cursor", "Cursor"),
        ("sublime", "Sublime Text"),
        ("zed", "Zed"),
        ("idea", "IntelliJ IDEA"),
        ("custom", lang.pick("自定义", "Custom")),
    ] {
        let selected =
            this.cfg.editor_preset == id || (id == "system" && this.cfg.editor_preset.is_empty());
        editor_presets = editor_presets.child(
            Button::new(SharedString::from(format!("editor-preset-{id}")))
                .small()
                .label(label)
                .selected(selected)
                .on_click(cx.listener(move |this, _, _, cx| this.set_editor_preset(id, cx))),
        );
    }
    // 选中的编辑器在本机不存在时会回退到系统默认，这里提前提示。
    let preset = this.cfg.editor_preset.as_str();
    let chosen = !preset.is_empty()
        && preset != "system"
        && !(preset == "custom" && this.cfg.editor_command.trim().is_empty());
    let mut editor_control = v_flex().gap_2().child(editor_presets);
    if chosen && !crate::svn_bridge::editor_available(preset, &this.cfg.editor_command) {
        let note = match this.lang() {
            crate::i18n::Lang::ZhCn => format!(
                "未检测到 {}，打开文件会回退到系统默认应用。",
                this.editor_name()
            ),
            crate::i18n::Lang::EnUs => format!(
                "{} was not found; files will fall back to the system default editor.",
                this.editor_name()
            ),
        };
        editor_control = editor_control.child(div().text_xs().text_color(p.warning).child(note));
    }
    content = content.child(setting_card(
        lang.pick("打开方式", "Open with"),
        v_flex()
            .gap_3()
            .child(setting_row(
                lang.pick("编辑器", "Editor"),
                editor_note,
                editor_control.into_any_element(),
                p,
            ))
            .child(setting_row(
                lang.pick("自定义命令", "Custom command"),
                lang.pick(
                    "命令后会自动追加文件路径；留空使用系统默认。例如 code --reuse-window。",
                    "The file path is appended to the command; leave blank for the system default, e.g. code --reuse-window.",
                ),
                h_flex()
                    .gap_2()
                    .child(
                        Input::new(&this.settings_editor_command)
                            .small()
                            .w(px(320.)),
                    )
                    .child(
                        Button::new("editor-command-save")
                            .primary()
                            .small()
                            .label(lang.pick("保存", "Save"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_editor_command(cx))),
                    )
                    .into_any_element(),
                p,
            )),
        p,
    ));

    // External compare
    let diff_note = lang.pick(
        "查看差异时可选用外部比对工具打开；Beyond Compare 在冲突场景下自动使用三栏合并视图。",
        "Open diffs in an external compare tool; Beyond Compare switches to a three-pane merge view for conflicts.",
    );
    let diff_preset = this.cfg.diff_tool_preset.as_str();
    let mut diff_presets = h_flex().gap_2().flex_wrap();
    for (id, label) in [
        ("none", lang.pick("仅应用内", "Built-in only")),
        ("beyond-compare", "Beyond Compare"),
        ("kdiff3", "KDiff3"),
        ("meld", "Meld"),
        ("winmerge", "WinMerge"),
        ("p4merge", "P4Merge"),
    ] {
        // Beyond Compare 已实测通过，其余工具尚未验证，先置灰不可选。
        let verified = matches!(id, "none" | "beyond-compare");
        let selected = diff_preset == id;
        let mut button = Button::new(SharedString::from(format!("diff-tool-preset-{id}")))
            .small()
            .label(label)
            .selected(selected)
            .disabled(!verified);
        if !verified {
            button = button.tooltip(SharedString::from(lang.pick(
                "该工具尚未完成验证，暂不可选",
                "This tool is not verified yet and is temporarily unavailable",
            )));
        }
        if verified {
            button = button
                .on_click(cx.listener(move |this, _, _, cx| this.set_diff_tool_preset(id, cx)));
        }
        diff_presets = diff_presets.child(button);
    }
    let mut diff_control = v_flex().gap_2().child(diff_presets);
    if diff_preset != "none" && diff_preset != "custom" {
        if !crate::svn_bridge::diff_tool_available(diff_preset, &this.cfg.diff_tool_path) {
            let name = crate::app::diff_tool_display_name(diff_preset, "");
            let miss = match this.lang() {
                crate::i18n::Lang::ZhCn => {
                    format!("未检测到 {name}，可填写下方自定义路径指向其可执行文件。")
                }
                crate::i18n::Lang::EnUs => {
                    format!("{name} was not found; point the custom path below at its executable.")
                }
            };
            diff_control = diff_control.child(div().text_xs().text_color(p.warning).child(miss));
        }
    }
    content = content.child(setting_card(
        lang.pick("外部比对", "External compare"),
        v_flex()
            .gap_3()
            .child(setting_row(
                lang.pick("比对工具", "Compare tool"),
                diff_note,
                diff_control.into_any_element(),
                p,
            ))
            .child(setting_row(
                lang.pick("自定义路径", "Custom path"),
                lang.pick(
                    "预设未命中时填写工具可执行文件的完整路径，保存后生效。",
                    "When a preset is not found, enter the full path of the tool executable; it applies after saving.",
                ),
                h_flex()
                    .gap_2()
                    .child(
                        Input::new(&this.settings_diff_tool_path)
                            .small()
                            .w(px(340.)),
                    )
                    .child(
                        Button::new("diff-tool-path-save")
                            .primary()
                            .small()
                            .label(lang.pick("保存", "Save"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_diff_tool_path(cx))),
                    )
                    .child(
                        Button::new("diff-tool-test")
                            .ghost()
                            .small()
                            .icon(IconName::ExternalLink)
                            .label(lang.pick("测试", "Test"))
                            .on_click(cx.listener(|this, _, _, cx| this.test_diff_tool(cx))),
                    )
                    .into_any_element(),
                p,
            )),
        p,
    ));

    // SVN runtime
    let mut runtime_block = v_flex().gap_2();
    if let Some((version, path, source)) = runtime {
        runtime_block = runtime_block.child(
            h_flex()
                .gap_2()
                .items_center()
                .text_xs()
                .child(ui::badge(
                    source.to_string(),
                    p.status_added_bg,
                    p.status_added_fg,
                ))
                .child(div().text_color(p.on_surface_variant).child(version))
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .text_color(p.muted)
                        .child(path),
                ),
        );
    } else {
        runtime_block = runtime_block.child(
            div()
                .text_xs()
                .text_color(p.warning)
                .child(lang.pick("尚未检测到可用的 SVN。", "No usable SVN detected yet.")),
        );
    }
    runtime_block = runtime_block.child(setting_row(
        lang.pick("SVN 可执行文件", "SVN executable"),
        lang.pick(
            "填写完整路径；留空则自动探测系统 SVN。",
            "Enter a full path, or leave blank to auto-detect.",
        ),
        h_flex()
            .gap_2()
            .child(Input::new(&this.settings_svn_path).small().w(px(340.)))
            .child(
                Button::new("svn-apply")
                    .primary()
                    .small()
                    .label(lang.pick("验证并应用", "Apply"))
                    .disabled(this.busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        let value = this.settings_svn_path.read(cx).value().to_string();
                        let executable = if value.trim().is_empty() {
                            None
                        } else {
                            Some(value.trim().to_string())
                        };
                        this.apply_svn_executable(executable, cx);
                    })),
            )
            .child(
                Button::new("svn-detect")
                    .ghost()
                    .small()
                    .icon(IconName::RefreshCw)
                    .label(lang.pick("重新探测", "Detect"))
                    .on_click(cx.listener(|this, _, _, cx| this.apply_svn_executable(None, cx))),
            )
            .into_any_element(),
        p,
    ));

    content = content.child(setting_card(
        lang.pick("SVN 配置", "SVN settings"),
        runtime_block,
        p,
    ));

    // Network proxy
    let proxy_mode = this.cfg.proxy_mode.as_str();
    let mut proxy_body = v_flex().gap_3().child(setting_row(
        lang.pick("代理模式", "Proxy mode"),
        lang.pick(
            "自动读取操作系统网络代理，也可手动指定代理服务器。",
            "Use the operating system proxy, or configure one manually.",
        ),
        h_flex()
            .gap_2()
            .child(
                Button::new("proxy-mode-off")
                    .small()
                    .label(lang.pick("关闭", "Off"))
                    .selected(proxy_mode == "off")
                    .on_click(cx.listener(|this, _, _, cx| this.set_proxy_mode("off", cx))),
            )
            .child(
                Button::new("proxy-mode-auto")
                    .small()
                    .label(lang.pick("自动检测", "Automatic"))
                    .selected(proxy_mode == "auto")
                    .on_click(cx.listener(|this, _, _, cx| this.set_proxy_mode("auto", cx))),
            )
            .child(
                Button::new("proxy-mode-manual")
                    .small()
                    .label(lang.pick("手动", "Manual"))
                    .selected(proxy_mode == "manual")
                    .on_click(cx.listener(|this, _, _, cx| this.set_proxy_mode("manual", cx))),
            )
            .into_any_element(),
        p,
    ));

    match proxy_mode {
        "auto" => {
            let mut detected_block = v_flex()
                .gap_2()
                .rounded(px(8.))
                .p_3()
                .bg(p.surface_container)
                .child(
                    div()
                        .text_xs()
                        .text_color(p.on_surface_variant)
                        .child(lang.pick("当前系统代理", "Current system proxy")),
                );
            match &this.proxy_detected {
                Some(detected) => {
                    let endpoint = match detected.config.port {
                        Some(port) => format!("{}:{port}", detected.config.host),
                        None => detected.config.host.clone(),
                    };
                    let source = match detected.source {
                        "macos" => lang.pick("macOS 系统设置", "macOS system settings"),
                        "windows" => lang.pick("Windows Internet 选项", "Windows Internet options"),
                        "gnome" => lang.pick("GNOME 系统代理", "GNOME system proxy"),
                        "environment" => lang.pick("代理环境变量", "Proxy environment variables"),
                        other => other,
                    };
                    detected_block = detected_block.child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .text_sm()
                            .child(
                                div()
                                    .font_family("Menlo")
                                    .child(SharedString::from(endpoint)),
                            )
                            .child(div().text_xs().text_color(p.muted).child(source)),
                    );
                    if !detected.config.exceptions.is_empty() {
                        detected_block =
                            detected_block.child(div().text_xs().text_color(p.muted).child(
                                SharedString::from(format!(
                                    "{}: {}",
                                    lang.pick("例外", "Exceptions"),
                                    detected.config.exceptions
                                )),
                            ));
                    }
                }
                None => {
                    detected_block = detected_block.child(
                        div()
                            .text_xs()
                            .text_color(p.muted)
                            .child(lang.pick("未检测到系统代理", "No system proxy detected")),
                    );
                }
            }
            detected_block = detected_block.child(
                h_flex().justify_end().child(
                    Button::new("proxy-detect")
                        .ghost()
                        .xsmall()
                        .icon(IconName::RefreshCw)
                        .label(lang.pick("重新读取", "Refresh"))
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_proxy_detection(cx))),
                ),
            );
            proxy_body = proxy_body.child(detected_block);
        }
        "manual" => {
            proxy_body = proxy_body
                .child(setting_row(
                    lang.pick("代理服务器", "Proxy server"),
                    lang.pick(
                        "主机与端口；可直接粘贴 http://host:port。",
                        "Host and port; you can paste http://host:port.",
                    ),
                    h_flex()
                        .gap_2()
                        .child(Input::new(&this.settings_proxy_host).small().w(px(220.)))
                        .child(Input::new(&this.settings_proxy_port).small().w(px(100.)))
                        .into_any_element(),
                    p,
                ))
                .child(setting_row(
                    lang.pick("代理账号", "Proxy account"),
                    lang.pick(
                        "密码保存在系统机密存储；留空保持不变。",
                        "The password is kept in the OS secret store; leave blank to keep it.",
                    ),
                    h_flex()
                        .gap_2()
                        .child(
                            Input::new(&this.settings_proxy_username)
                                .small()
                                .w(px(150.)),
                        )
                        .child(
                            Input::new(&this.settings_proxy_password)
                                .small()
                                .w(px(150.)),
                        )
                        .into_any_element(),
                    p,
                ))
                .child(setting_row(
                    lang.pick("例外主机", "Exceptions"),
                    lang.pick(
                        "不经过代理的主机，逗号分隔。",
                        "Hosts that bypass the proxy, comma separated.",
                    ),
                    Input::new(&this.settings_proxy_exceptions)
                        .small()
                        .w(px(320.))
                        .into_any_element(),
                    p,
                ))
                .child(
                    h_flex().justify_end().child(
                        Button::new("proxy-save")
                            .primary()
                            .small()
                            .label(lang.pick("保存并应用", "Save and apply"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.save_proxy_settings(window, cx)
                            })),
                    ),
                );
        }
        _ => {
            proxy_body = proxy_body.child(div().text_xs().text_color(p.muted).child(lang.pick(
                "不向 SVN 传递代理参数，仍沿用 ~/.subversion/servers 中的配置。",
                "No proxy arguments are passed, so ~/.subversion/servers still applies.",
            )));
        }
    }

    content = content.child(setting_card(
        lang.pick("网络代理", "Network proxy"),
        proxy_body,
        p,
    ));

    // Saved credentials (stored in the OS secret store)
    let saved = svn_core::svn::keychain::saved();
    let mut credentials_block = v_flex().gap_2().child(
        div()
            .text_xs()
            .text_color(p.on_surface_variant)
            .child(if svn_core::svn::keychain::is_supported() {
                lang.pick(
                    "密码保存在系统机密存储（macOS 钥匙串 / Windows 凭据管理器 / Linux Secret Service），此处仅记录服务器与账号。",
                    "Passwords live in the system secret store (macOS Keychain / Windows Credential Manager / Linux Secret Service); only the server and account are listed here.",
                )
            } else {
                lang.pick(
                    "当前平台没有可用的系统机密存储，凭据仅保留在本次运行内存中。",
                    "No system secret store is available on this platform, so credentials are kept in memory for this session only.",
                )
            }),
    );
    if saved.is_empty() {
        credentials_block = credentials_block.child(
            div()
                .text_xs()
                .text_color(p.muted)
                .child(lang.pick("尚未保存任何凭据。", "No saved credentials yet.")),
        );
    } else {
        for (index, record) in saved.into_iter().enumerate() {
            let mut row = h_flex()
                .items_center()
                .gap_2()
                .rounded(px(8.))
                .px_3()
                .py_2()
                .bg(p.surface_container)
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_xs()
                        .font_family("Menlo")
                        .child(SharedString::from(record.server.clone())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.on_surface_variant)
                        .child(SharedString::from(record.username.clone())),
                );
            let target = record.clone();
            row = row.child(
                Button::new(SharedString::from(format!("credential-forget-{index}")))
                    .ghost()
                    .xsmall()
                    .icon(IconName::Delete)
                    .label(lang.pick("删除", "Remove"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.forget_saved_credential(target.clone(), cx);
                    })),
            );
            credentials_block = credentials_block.child(row);
        }
    }
    content = content.child(setting_card(
        lang.pick("已保存的凭据", "Saved credentials"),
        credentials_block,
        p,
    ));

    // Filters
    content = content.child(setting_card(
        lang.pick("文件过滤", "File filters"),
        v_flex()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(p.on_surface_variant)
                    .child(lang.pick(
                        "全局生效，每行一条。支持 *、?、**，匹配目录时包含全部子项。",
                        "Applies globally, one rule per line. Supports *, ?, **; matching a directory includes its children.",
                    )),
            )
            .child(
                div()
                    .h(px(120.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(p.outline_variant)
                    .bg(p.surface_lowest)
                    .child(Textarea::new(&this.settings_filter_rules).h_full()),
            )
            .child(
                h_flex()
                    .justify_end()
                    .child(
                        Button::new("filter-rules-save")
                            .small()
                            .primary()
                            .label(lang.pick("保存规则", "Save rules"))
                            .on_click(cx.listener(|this, _, _, cx| this.save_filter_rules(cx))),
                    ),
            ),
        p,
    ));

    // Experimental
    let experimental_entity = cx.entity().downgrade();
    content = content.child(setting_card(
        lang.pick("实验性功能", "Experimental"),
        v_flex().gap_3().child(setting_row(
            lang.pick("新 Diff 视图", "New diff view"),
            lang.pick(
                "用 GPUI Diff 组件渲染工作区与日志差异，支持行内 / 并排切换；解析失败时自动回退到原视图。",
                "Render workspace and log diffs with the GPUI Diff component, with inline / split toggle; falls back to the original view when parsing fails.",
            ),
            Switch::new("experimental-diff")
                .checked(this.cfg.experimental_features)
                .on_click(move |checked, _window, app| {
                    let on = *checked;
                    let _ = experimental_entity.update(app, move |this, cx| {
                        this.set_experimental_features(on, cx);
                    });
                })
                .into_any_element(),
            p,
        )),
        p,
    ));

    // About（版本 + 更新检查 + 命令行入口）
    let update_note: Option<String> = match this.update_state {
        crate::update::UpdateState::Checking => Some(lang.pick("检查中…", "Checking…").to_string()),
        crate::update::UpdateState::UpToDate => Some(
            lang.pick("已是最新版本", "You are on the latest version")
                .to_string(),
        ),
        crate::update::UpdateState::Available => Some(match &this.update_latest {
            Some(latest) => match lang {
                crate::i18n::Lang::ZhCn => format!("发现新版本 v{latest}"),
                crate::i18n::Lang::EnUs => format!("Update v{latest} available"),
            },
            None => lang.pick("发现新版本", "Update available").to_string(),
        }),
        crate::update::UpdateState::Failed => Some(
            lang.pick(
                "检查失败，请检查网络后重试。",
                "Check failed; verify the network and retry.",
            )
            .to_string(),
        ),
        crate::update::UpdateState::Idle => None,
    };
    let update_color = match this.update_state {
        crate::update::UpdateState::Available => p.primary,
        crate::update::UpdateState::Failed => p.warning,
        _ => p.muted,
    };
    let mut update_row = h_flex().gap_2().items_center();
    if this.update_state == crate::update::UpdateState::Available {
        update_row = update_row.child(
            Button::new("update-download")
                .primary()
                .xsmall()
                .icon(IconName::ArrowDown)
                .label(lang.pick("前往下载", "Download"))
                .on_click(cx.listener(|this, _, _, cx| this.open_release_page(cx))),
        );
    }
    update_row = update_row.child(
        Button::new("update-check")
            .ghost()
            .xsmall()
            .icon(IconName::RefreshCw)
            .label(lang.pick("检查更新", "Check"))
            .disabled(this.update_state == crate::update::UpdateState::Checking)
            .on_click(cx.listener(|this, _, window, cx| {
                this.check_for_updates(window, cx);
            })),
    );

    // 命令行入口：展示当前可执行文件路径，类 Unix 可一键安装 gpuisvn 命令。
    let exe_path = std::env::current_exe()
        .map(|exe| exe.to_string_lossy().into_owned())
        .unwrap_or_else(|_| lang.pick("无法获取", "Unavailable").to_string());
    let mut cli_block = v_flex()
        .gap_2()
        .child(
            div()
                .text_xs()
                .text_color(p.on_surface_variant)
                .child(lang.pick(
                    "终端运行 gpuisvn [工作副本目录] 可直接打开；gpuisvn --version 查看版本。",
                    "Run gpuisvn [working-copy directory] in a terminal to open it; gpuisvn --version prints the version.",
                )),
        )
        .child(
            h_flex()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.))
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .text_xs()
                        .font_family("Menlo")
                        .child(SharedString::from(exe_path.clone())),
                )
                .child(
                    Button::new("cli-copy-exe")
                        .ghost()
                        .xsmall()
                        .icon(IconName::Copy)
                        .label(lang.pick("复制", "Copy"))
                        .on_click(cx.listener(|this, _, _, cx| this.copy_exe_path(cx))),
                ),
        );
    if cfg!(unix) {
        cli_block = cli_block.child(
            h_flex().justify_end().child(
                Button::new("cli-install")
                    .small()
                    .icon(IconName::SquareTerminal)
                    .label(lang.pick("安装 gpuisvn 命令", "Install gpuisvn command"))
                    .on_click(cx.listener(|this, _, _, cx| this.install_cli_launcher(cx))),
            ),
        );
    } else {
        cli_block = cli_block.child(div().text_xs().text_color(p.muted).child(lang.pick(
            "Windows 为便携版：请把 exe 所在目录加入 PATH。",
            "Windows ships as a portable build: add the folder containing the exe to PATH.",
        )));
    }

    content = content.child(setting_card(
        lang.pick("关于", "About"),
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_1()
                    .child(
                        h_flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .size(px(48.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(11.))
                                    .overflow_hidden()
                                    .child(img(app_icon).size(px(48.))),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("GpuiSVN · GPUI"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.muted)
                                    .child(env!("CARGO_PKG_VERSION")),
                            ),
                    )
                    .child(div().text_xs().text_color(p.muted).child(lang.pick(
                        "Rust + GPUI 桌面界面，SVN 逻辑复用同一 svn-core。",
                        "Rust + GPUI desktop UI, sharing the same svn-core SVN logic.",
                    ))),
            )
            .child(setting_row(
                lang.pick("应用更新", "App updates"),
                update_note.as_deref().unwrap_or_else(|| {
                    lang.pick(
                        "启动时自动检查 GitHub Releases，可手动重试。",
                        "GitHub Releases are checked automatically at startup; retry manually here.",
                    )
                }),
                update_row.text_color(update_color).into_any_element(),
                p,
            ))
            .child(setting_row(
                lang.pick("命令行", "Command line"),
                lang.pick(
                    "安装后可在终端用 gpuisvn 打开工作副本。",
                    "After installing, open working copies from a terminal with gpuisvn.",
                ),
                div().flex_1().min_w(px(0.)).child(cli_block).into_any_element(),
                p,
            )),
        p,
    ));

    div()
        .id("settings-scroll")
        .size_full()
        .overflow_y_scroll()
        .child(content)
        .into_any_element()
}

fn setting_card(title: &str, body: impl IntoElement, p: &Palette) -> AnyElement {
    v_flex()
        .gap_3()
        .p_4()
        .rounded(px(10.))
        .border_1()
        .border_color(p.outline_variant)
        .bg(p.surface_lowest)
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(SharedString::from(title.to_string())),
        )
        .child(body)
        .into_any_element()
}

fn setting_row(title: &str, description: &str, control: AnyElement, p: &Palette) -> AnyElement {
    h_flex()
        .items_center()
        .gap_4()
        .child(
            v_flex()
                .flex_1()
                .min_w(px(0.))
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(SharedString::from(title.to_string())),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.muted)
                        .child(SharedString::from(description.to_string())),
                ),
        )
        .child(control)
        .into_any_element()
}

#[allow(dead_code)]
fn info_icon(p: &Palette) -> AnyElement {
    Icon::new(IconName::Info)
        .small()
        .text_color(p.muted)
        .into_any_element()
}
