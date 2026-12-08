use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::input::Input;
use gpui_kit::component::{
    button::Button, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::*;

use crate::app::AppView;
use crate::connection::ConnectionKind;
use crate::ui::Palette;

pub fn render(this: &mut AppView, cx: &mut Context<AppView>, p: &Palette) -> AnyElement {
    let Some(prompt) = this.prompt.clone() else {
        return div().into_any_element();
    };
    let lang = this.lang();
    let (title, description, icon) = match prompt.kind {
        ConnectionKind::Auth => (
            lang.pick("SVN 身份认证", "SVN authentication"),
            if svn_core::svn::keychain::is_supported() {
                lang.pick(
                    "此服务器需要账号密码。登录成功后凭据保存在系统机密存储（macOS 钥匙串 / Windows 凭据管理器 / Linux Secret Service），下次自动使用。",
                    "This server requires credentials. Accepted credentials are saved in the system secret store (macOS Keychain / Windows Credential Manager / Linux Secret Service) and reused next time.",
                )
            } else {
                lang.pick(
                    "此服务器需要账号密码。当前平台没有可用的系统机密存储，凭据仅保留在本次运行内存中。",
                    "This server requires credentials. No system secret store is available here, so they are kept in memory for this session only.",
                )
            },
            IconName::CircleUser,
        ),
        ConnectionKind::Tls => (
            lang.pick("旧版 TLS 兼容", "Legacy TLS"),
            lang.pick(
                "服务器 TLS 握手失败。是否允许 TLS 1.0/1.1 与较低加密级别后重试？仅应对你信任的旧服务器启用。",
                "The TLS handshake failed. Allow TLS 1.0/1.1 and weaker ciphers for this trusted legacy server?",
            ),
            IconName::TriangleAlert,
        ),
        ConnectionKind::Certificate => (
            lang.pick("证书信任", "Certificate trust"),
            lang.pick(
                "服务器证书验证失败（过期、自签名或主机名不匹配）。是否信任并重试？这会降低连接安全性。",
                "Certificate verification failed (expired, self-signed or hostname mismatch). Trust it and retry? This weakens connection security.",
            ),
            IconName::TriangleAlert,
        ),
    };

    let mut body = v_flex().gap_3();
    body = body.child(
        div()
            .text_sm()
            .text_color(p.on_surface_variant)
            .child(SharedString::from(description.to_string())),
    );
    body = body.child(
        h_flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_xs()
                    .text_color(p.muted)
                    .child(lang.pick("服务器", "Server")),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .overflow_hidden()
                    .text_xs()
                    .font_family("Menlo")
                    .child(SharedString::from(prompt.server.clone())),
            ),
    );

    if prompt.kind.is_auth() {
        if !prompt.suggested_username.is_empty() {
            body = body.child(div().text_xs().text_color(p.muted).child(format!(
                "{}: {}",
                lang.pick("URL 中的账号", "Username from URL"),
                prompt.suggested_username
            )));
        }
        body = body
            .child(field(
                lang.pick("账号", "Username"),
                Input::new(&this.auth_username).w_full(),
                p,
            ))
            .child(field(
                lang.pick("密码", "Password"),
                Input::new(&this.auth_password).w_full(),
                p,
            ))
            .child(
                Button::new("prompt-remember-credentials")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Star)
                    .label(lang.pick("保存到系统钥匙串", "Save to system keychain"))
                    .selected(prompt.remember)
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_prompt_remember(cx))),
            );
    } else {
        let (label, selected, legacy, trust) = if prompt.kind == ConnectionKind::Tls {
            (
                lang.pick("启用旧版 TLS 兼容", "Enable legacy TLS"),
                prompt.legacy_tls,
                Some(!prompt.legacy_tls),
                None,
            )
        } else {
            (
                lang.pick("信任此服务器的证书", "Trust this server certificate"),
                prompt.trust_certificate,
                None,
                Some(!prompt.trust_certificate),
            )
        };
        body = body.child(
            Button::new("prompt-security-toggle")
                .small()
                .icon(IconName::Check)
                .label(label)
                .selected(selected)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.set_security_option(legacy, trust, None, cx)
                })),
        );
        body = body.child(
            Button::new("prompt-remember")
                .ghost()
                .xsmall()
                .icon(IconName::Star)
                .label(lang.pick("记住此服务器的例外", "Remember for this server"))
                .selected(prompt.remember)
                .on_click(cx.listener(|this, _, _, cx| this.toggle_prompt_remember(cx))),
        );
    }

    if let Some(error) = &prompt.error {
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

    let mut actions = h_flex().justify_end().gap_2();
    actions = actions.child(
        Button::new("prompt-cancel")
            .ghost()
            .small()
            .label(lang.pick("取消", "Cancel"))
            .on_click(cx.listener(|this, _, _, cx| this.dismiss_connection_prompt(cx))),
    );
    actions = actions.child(
        Button::new("prompt-submit")
            .primary()
            .small()
            .icon(IconName::ArrowRight)
            .label(if prompt.kind.is_auth() {
                lang.pick("登录并重试", "Sign in and retry")
            } else {
                lang.pick("允许并重试", "Allow and retry")
            })
            .disabled(this.busy)
            .on_click(cx.listener(|this, _, window, cx| this.submit_connection_prompt(window, cx))),
    );

    let card = v_flex()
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
                .child(Icon::new(icon).with_size(px(20.)).text_color(p.warning))
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(SharedString::from(title.to_string())),
                ),
        )
        .child(body)
        .child(actions);

    div()
        .id("connection-prompt-overlay")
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

fn field(label: &str, control: impl IntoElement, p: &Palette) -> AnyElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.on_surface_variant)
                .child(SharedString::from(label.to_string())),
        )
        .child(control)
        .into_any_element()
}
