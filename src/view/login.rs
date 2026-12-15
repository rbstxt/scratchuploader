//! Centered sign-in screen and saved-account gate.
//!
//! The screen is intentionally flat and calm: a language switch in the top-right corner, the
//! brand mark above a single card, and either the login form or the account picker inside it.
//! All labels come from `crate::i18n`; keys stay stable for headless tests.

use rune::tok::type_;
use rune::{Color, Cursor, El, TextStyle, Tx, col, el, row, secret_input, text, text_input};

use crate::app::{AccountRuntime, LoginTab, State};
use crate::i18n::t;
use crate::icons::{Icon, brand_mark, icon};
use crate::model::Lang;
use crate::store;
use crate::theme::Palette;
use crate::view::widgets::{ButtonKind, button, button_with_icon, segmented_option, style_input};

pub fn login_view(s: &State, pal: &Palette, lang: Lang) -> El {
    let language_switch = row()
        .w_full()
        .px(20.0)
        .py(14.0)
        .justify_end()
        .gap(4.0)
        .child(
            segmented_option("日本語", s.lang == Lang::Ja, pal)
                .key("login-lang-ja")
                .on_press(|s: &mut State, tx: &mut Tx| s.set_lang(Lang::Ja, tx)),
        )
        .child(
            segmented_option("English", s.lang == Lang::En, pal)
                .key("login-lang-en")
                .on_press(|s: &mut State, tx: &mut Tx| s.set_lang(Lang::En, tx)),
        );

    let brand = col()
        .gap(8.0)
        .center()
        .child(
            row()
                .gap(10.0)
                .center_y()
                .child(brand_mark(40.0, pal.dark))
                .child(
                    text(t(lang, "app.name"))
                        .font(TextStyle::new(22.0, 700.0))
                        .color(pal.text),
                ),
        )
        .child(
            text(t(lang, "app.tagline"))
                .font(TextStyle::new(12.5, 400.0))
                .color(pal.text_2),
        );

    let card = if s.login_gate && !s.accounts.is_empty() {
        gate_card(s, pal, lang)
    } else {
        login_card(s, pal, lang)
    };

    let content = col().gap(18.0).center().child(brand).child(card);

    let body = col()
        .grow(1.0)
        .w_full()
        .min_h(0.0)
        .center()
        .padding(20.0)
        .child(content);

    col()
        .key("login-screen")
        .w_full()
        .h_full()
        .fill(pal.bg)
        .child(language_switch)
        .child(body)
}

fn login_card(s: &State, pal: &Palette, lang: Lang) -> El {
    let password_tab = matches!(&s.login_tab, LoginTab::Password);
    let session_tab = matches!(&s.login_tab, LoginTab::Session);

    let tabs = row()
        .w_full()
        .padding(3.0)
        .gap(3.0)
        .radius(10.0)
        .fill(pal.surface_2)
        .child(
            tab_button(
                "login-tab-password",
                t(lang, "login.tab_password"),
                password_tab,
                pal,
            )
            .on_press(|s: &mut State, _tx: &mut Tx| s.login_set_tab(LoginTab::Password)),
        )
        .child(
            tab_button(
                "login-tab-session",
                t(lang, "login.tab_session"),
                session_tab,
                pal,
            )
            .on_press(|s: &mut State, _tx: &mut Tx| s.login_set_tab(LoginTab::Session)),
        );

    let fields = match &s.login_tab {
        LoginTab::Password => col()
            .w_full()
            .gap(12.0)
            .child(field(
                t(lang, "login.username"),
                style_input(
                    text_input(&s.login_username, type_::BODY)
                        .key("login-username")
                        .label(t(lang, "login.username"))
                        .placeholder(t(lang, "login.username_placeholder"), pal.text_3)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.login_username)
                        .on_submit(|s: &mut State, tx: &mut Tx| s.login_submit(tx)),
                    pal,
                ),
                pal,
            ))
            .child(field(
                t(lang, "login.password"),
                style_input(
                    secret_input(&s.login_password, type_::BODY)
                        .key("login-password")
                        .label(t(lang, "login.password"))
                        .placeholder(t(lang, "login.password_placeholder"), pal.text_3)
                        .on_secret_edit(|s: &mut State| &mut s.login_password)
                        .on_submit(|s: &mut State, tx: &mut Tx| s.login_submit(tx)),
                    pal,
                ),
                pal,
            )),
        LoginTab::Session => col()
            .w_full()
            .gap(12.0)
            .child(field(
                t(lang, "login.session"),
                style_input(
                    text_input(&s.login_session, type_::BODY)
                        .key("login-session")
                        .label(t(lang, "login.session"))
                        .placeholder(t(lang, "login.session_placeholder"), pal.text_3)
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.login_session)
                        .on_submit(|s: &mut State, tx: &mut Tx| s.login_submit(tx)),
                    pal,
                ),
                pal,
            ))
            .child(
                text(t(lang, "login.session_help"))
                    .font(TextStyle::new(11.5, 400.0))
                    .color(pal.text_3)
                    .wrap(),
            ),
    };

    let mut card = col()
        .key("login-card")
        .w(420.0)
        .padding(24.0)
        .gap(14.0)
        .radius(16.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .shadow(18.0, 40.0, pal.shadow)
        .child(
            text(t(lang, "login.title"))
                .role("heading")
                .level(2)
                .font(TextStyle::new(17.0, 650.0))
                .color(pal.text),
        )
        .child(
            text(t(lang, "login.subtitle"))
                .font(TextStyle::new(12.0, 400.0))
                .color(pal.text_2)
                .wrap(),
        )
        .child(tabs)
        .child(fields);

    if let Some(err) = &s.login_error {
        card = card.child(error_banner(t(lang, err.as_str()), pal));
    }

    let mut submit = button(
        if s.login_busy {
            t(lang, "login.submitting")
        } else {
            t(lang, "login.submit")
        },
        ButtonKind::Primary,
        pal,
    )
    .key("login-submit")
    .w_full()
    .h(40.0);
    if s.login_busy {
        submit = submit.opacity(0.65);
    } else {
        submit = submit.on_press(|s: &mut State, tx: &mut Tx| s.login_submit(tx));
    }

    card = card.child(submit).child(secure_note(pal, lang));
    if !s.accounts.is_empty() && !s.login_busy {
        card = card.child(
            row().w_full().justify_center().child(
                button(t(lang, "login.back_to_accounts"), ButtonKind::Ghost, pal)
                    .key("login-back-gate")
                    .on_press(|s: &mut State, tx: &mut Tx| s.login_back_to_gate(tx)),
            ),
        );
    }
    card
}

fn gate_card(s: &State, pal: &Palette, lang: Lang) -> El {
    let mut card = col()
        .key("account-gate")
        .w(420.0)
        .padding(24.0)
        .gap(14.0)
        .radius(16.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .shadow(18.0, 40.0, pal.shadow)
        .child(
            text(t(lang, "login.account_gate_title"))
                .role("heading")
                .level(2)
                .font(TextStyle::new(17.0, 650.0))
                .color(pal.text),
        )
        .child(
            text(t(lang, "login.account_gate_subtitle"))
                .font(TextStyle::new(12.0, 400.0))
                .color(pal.text_2)
                .wrap(),
        );

    if let Some(err) = &s.login_error {
        card = card.child(error_banner(t(lang, err.as_str()), pal));
    }

    let mut accounts = col().w_full().gap(8.0);
    for account in &s.accounts {
        accounts = accounts.child(gate_account_row(account, pal, lang));
    }
    card = card.child(accounts);

    card.child(
        button_with_icon(
            t(lang, "login.or_add"),
            ButtonKind::Primary,
            Icon::Plus,
            pal,
        )
        .key("gate-add")
        .w_full()
        .on_press(|s: &mut State, tx: &mut Tx| s.gate_add_account(tx)),
    )
}

fn gate_account_row(account: &AccountRuntime, pal: &Palette, lang: Lang) -> El {
    let username = account.meta.username.clone();
    let key = format!("gate-account-{}", store::user_key(&username));
    let initial = account
        .meta
        .username
        .chars()
        .find(|c| !c.is_whitespace())
        .and_then(|c| c.to_uppercase().next())
        .map(|c| c.to_string())
        .unwrap_or_else(|| "?".to_string());

    let status_text: String;
    let status_color: Color;
    if account.needs_login || account.session_id.is_none() {
        status_text = t(lang, "login.account_needs_relogin").to_string();
        status_color = pal.warning_text;
    } else if let Some(err) = &account.credential_error {
        status_text = if err.trim().is_empty() {
            t(lang, "login.error.store").to_string()
        } else {
            err.clone()
        };
        status_color = pal.danger_text;
    } else {
        status_text = t(lang, "account.current").to_string();
        status_color = pal.text_3;
    }

    let avatar = el()
        .size(30.0, 30.0)
        .center()
        .radius(15.0)
        .fill(pal.accent_soft)
        .child(
            text(initial)
                .font(TextStyle::new(13.0, 700.0))
                .color(pal.accent_text),
        );

    let details = col()
        .grow(1.0)
        .shrink()
        .gap(2.0)
        .child(
            text(account.meta.username.clone())
                .font(TextStyle::new(13.0, 600.0))
                .color(pal.text)
                .truncate(),
        )
        .child(
            text(status_text)
                .font(TextStyle::new(11.0, 500.0))
                .color(status_color)
                .truncate(),
        );

    row()
        .key(key)
        .role("button")
        .label(username.clone())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(54.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(10.0)
        .fill(pal.bg_soft)
        .border(1.0, pal.border)
        .hover_fill(pal.surface_2)
        .press_fill(pal.surface_3)
        .on_press(move |s: &mut State, tx: &mut Tx| s.gate_pick(&username, tx))
        .child(avatar)
        .child(details)
        .child(icon(Icon::ChevronRight, pal.text_3, 16.0))
}

fn tab_button(key: &'static str, label: &str, active: bool, pal: &Palette) -> El {
    el().key(key)
        .role("tab")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h(31.0)
        .center()
        .radius(8.0)
        .fill(if active {
            pal.surface
        } else {
            Color::TRANSPARENT
        })
        .border(
            if active { 1.0 } else { 0.0 },
            if active {
                pal.border
            } else {
                Color::TRANSPARENT
            },
        )
        .hover_fill(if active { pal.surface } else { pal.surface_2 })
        .child(
            text(label.to_string())
                .font(TextStyle::new(12.0, 600.0))
                .color(if active { pal.text } else { pal.text_2 }),
        )
}

fn field(label: &str, input: El, pal: &Palette) -> El {
    col()
        .w_full()
        .gap(6.0)
        .child(
            text(label.to_string())
                .font(TextStyle::new(11.5, 600.0))
                .color(pal.text_2),
        )
        .child(input)
}

fn error_banner(message: &str, pal: &Palette) -> El {
    row()
        .key("login-error")
        .role("alert")
        .w_full()
        .padding(10.0)
        .gap(8.0)
        .center_y()
        .radius(9.0)
        .fill(pal.danger_soft)
        .child(icon(Icon::Warning, pal.danger_text, 15.0))
        .child(
            text(message.to_string())
                .font(TextStyle::new(11.5, 500.0))
                .color(pal.danger_text)
                .wrap()
                .grow(1.0)
                .shrink(),
        )
}

fn secure_note(pal: &Palette, lang: Lang) -> El {
    row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(icon(Icon::Lock, pal.text_3, 13.0))
        .child(
            text(t(lang, "login.secure_note"))
                .font(TextStyle::new(10.5, 400.0))
                .color(pal.text_3)
                .wrap()
                .grow(1.0)
                .shrink(),
        )
}
