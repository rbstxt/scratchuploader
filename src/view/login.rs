//! Centered sign-in screen and saved-account gate.
//!
//! The screen is intentionally flat and calm: a quiet language switch in the top-right corner,
//! the brand mark above a single card, and either the login form or the account picker inside it.
//! All labels come from `crate::i18n`; keys stay stable for headless tests.

use rune::{Color, Cursor, El, TextStyle, Tx, col, el, row, secret_input, text, text_input};

use crate::app::{AccountRuntime, LoginTab, State};
use crate::i18n::t;
use crate::icons as ic;
use crate::model::Lang;
use crate::store;
use crate::theme::{
    DESCRIPTION, DISPLAY, FIELD_TEXT, HEADLINE, META, Paint, ROW_TITLE, ROW_TITLE_SELECTED, STRONG,
};
use crate::view::widgets::{self, ButtonKind};

pub fn login_view(s: &State, p: Paint, lang: Lang) -> El {
    let language_switch = row()
        .key("login-topbar")
        .w_full()
        .window_drag()
        .px(20.0)
        .py(12.0)
        .justify_end()
        .gap(4.0)
        .child(
            language_option("login-lang-ja", "日本語", s.lang == Lang::Ja, p)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_lang(Lang::Ja, tx)),
        )
        .child(
            language_option("login-lang-en", "English", s.lang == Lang::En, p)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_lang(Lang::En, tx)),
        );

    let brand = col()
        .gap(8.0)
        .center()
        .child(ic::brand_mark(44.0, p))
        .child(
            text(t(lang, "app.name").to_string())
                .font(HEADLINE)
                .color(p.text()),
        )
        .child(
            text(t(lang, "app.tagline").to_string())
                .font(DESCRIPTION)
                .color(p.muted()),
        );

    let card = if s.login_gate && !s.accounts.is_empty() {
        gate_card(s, p, lang)
    } else {
        login_card(s, p, lang)
    };

    let content = col().w(392.0).gap(18.0).center().child(brand).child(card);

    let body = col().grow(1.0).w_full().min_h(0.0).center().child(content);

    col()
        .key("login-screen")
        .w_full()
        .h_full()
        .child(language_switch)
        .child(body)
}

fn language_option(key: &str, label: &str, active: bool, p: Paint) -> El {
    el().key(key)
        .role("button")
        .label(label.to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(28.0)
        .px(10.0)
        .center()
        .radius(p.k.radius.sm)
        .fill(if active {
            p.k.c.layer_02
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if active { p.k.c.layer_02 } else { p.k.c.hover })
        .child(
            text(label.to_string())
                .font(if active {
                    TextStyle::new(12.0, 530.0)
                } else {
                    TextStyle::new(12.0, 440.0)
                })
                .color(if active { p.text() } else { p.muted() }),
        )
}

fn login_card(s: &State, p: Paint, lang: Lang) -> El {
    let password_tab = matches!(&s.login_tab, LoginTab::Password);
    let session_tab = matches!(&s.login_tab, LoginTab::Session);

    let tabs = row()
        .w_full()
        .h(34.0)
        .padding(2.0)
        .gap(2.0)
        .radius(p.k.radius.md)
        .fill(p.k.c.layer_02)
        .child(
            tab_button(
                "login-tab-password",
                t(lang, "login.tab_password"),
                password_tab,
                p,
            )
            .on_press(|s: &mut State, _tx: &mut Tx| s.login_set_tab(LoginTab::Password)),
        )
        .child(
            tab_button(
                "login-tab-session",
                t(lang, "login.tab_session"),
                session_tab,
                p,
            )
            .on_press(|s: &mut State, _tx: &mut Tx| s.login_set_tab(LoginTab::Session)),
        );

    let fields = match &s.login_tab {
        LoginTab::Password => col()
            .w_full()
            .gap(12.0)
            .child(field_wrap(
                t(lang, "login.username"),
                widgets::field(
                    text_input(&s.login_username, FIELD_TEXT)
                        .key("login-username")
                        .label(t(lang, "login.username"))
                        .placeholder(t(lang, "login.username_placeholder"), p.faint())
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.login_username)
                        .on_submit(|s: &mut State, tx: &mut Tx| s.login_submit(tx)),
                    p,
                ),
                p,
            ))
            .child(password_wrap(
                s,
                lang,
                widgets::field(
                    secret_input(&s.login_password, FIELD_TEXT)
                        .revealed(s.login_password_revealed)
                        .key("login-password")
                        .label(t(lang, "login.password"))
                        .placeholder(t(lang, "login.password_placeholder"), p.faint())
                        .on_secret_edit(|s: &mut State| &mut s.login_password)
                        .on_submit(|s: &mut State, tx: &mut Tx| s.login_submit(tx)),
                    p,
                ),
                p,
            )),
        LoginTab::Session => col()
            .w_full()
            .gap(12.0)
            .child(field_wrap(
                t(lang, "login.session"),
                widgets::field(
                    text_input(&s.login_session, FIELD_TEXT)
                        .key("login-session")
                        .label(t(lang, "login.session"))
                        .placeholder(t(lang, "login.session_placeholder"), p.faint())
                        .single_line()
                        .on_edit(|s: &mut State| &mut s.login_session)
                        .on_submit(|s: &mut State, tx: &mut Tx| s.login_submit(tx)),
                    p,
                ),
                p,
            ))
            .child(
                text(t(lang, "login.session_help").to_string())
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
            ),
    };

    let mut card = card(p, "login-card")
        .child(
            text(t(lang, "login.title").to_string())
                .role("heading")
                .level(2)
                .font(DISPLAY)
                .color(p.text()),
        )
        .child(
            text(t(lang, "login.subtitle").to_string())
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap(),
        )
        .child(tabs)
        .child(fields);

    if let Some(err) = &s.login_error {
        card = card.child(error_banner(t(lang, err.as_str()), p));
    }

    let submit_label = if s.login_busy {
        t(lang, "login.submitting")
    } else {
        t(lang, "login.submit")
    };
    card = card
        .child(
            widgets::button_enabled(
                p,
                "login-submit",
                submit_label,
                ButtonKind::Primary,
                None,
                !s.login_busy,
                |s: &mut State, tx: &mut Tx| s.login_submit(tx),
            )
            .w_full(),
        )
        .child(secure_note(p, lang));

    if !s.accounts.is_empty() && !s.login_busy {
        card = card.child(row().w_full().justify_center().child(widgets::quiet_button(
            p,
            "login-back-gate",
            t(lang, "login.back_to_accounts"),
            |s: &mut State, tx: &mut Tx| s.login_back_to_gate(tx),
        )));
    }
    card
}

fn gate_card(s: &State, p: Paint, lang: Lang) -> El {
    let mut card = card(p, "account-gate")
        .child(
            text(t(lang, "login.account_gate_title").to_string())
                .role("heading")
                .level(2)
                .font(DISPLAY)
                .color(p.text()),
        )
        .child(
            text(t(lang, "login.account_gate_subtitle").to_string())
                .font(DESCRIPTION)
                .color(p.muted())
                .wrap(),
        );

    if let Some(err) = &s.login_error {
        card = card.child(error_banner(t(lang, err.as_str()), p));
    }

    let mut list = col()
        .key("gate-list")
        .w_full()
        .radius(p.k.radius.lg)
        .fill(p.k.c.layer_01)
        .border(p.hair, p.k.c.border_muted);
    for (index, account) in s.accounts.iter().enumerate() {
        if index > 0 {
            let sep_key = format!("gate-sep-{index}");
            list = list.child(widgets::hairline(p, &sep_key).w_full());
        }
        list = list.child(gate_account_row(account, p, lang));
    }

    card.child(list).child(
        widgets::button(
            p,
            "gate-add",
            t(lang, "login.or_add"),
            ButtonKind::Primary,
            Some(ic::PLUS),
            |s: &mut State, tx: &mut Tx| s.gate_add_account(tx),
        )
        .w_full(),
    )
}

fn gate_account_row(account: &AccountRuntime, p: Paint, lang: Lang) -> El {
    let username = account.meta.username.clone();
    let key = format!("gate-account-{}", store::user_key(&username));
    let pick_name = username.clone();
    let initial = username
        .chars()
        .find(|c| !c.is_whitespace())
        .and_then(|c| c.to_uppercase().next())
        .map(|c| c.to_string())
        .unwrap_or_else(|| "?".to_string());

    let (status_text, status_color): (String, Color) =
        if account.needs_login || account.session_id.is_none() {
            (
                t(lang, "login.account_needs_relogin").to_string(),
                p.k.c.warning.fg,
            )
        } else if let Some(err) = &account.credential_error {
            let text = if err.trim().is_empty() {
                t(lang, "login.error.store").to_string()
            } else {
                err.clone()
            };
            (text, p.k.c.danger.fg)
        } else {
            (t(lang, "account.current").to_string(), p.muted())
        };

    let avatar = el()
        .size(28.0, 28.0)
        .center()
        .radius(14.0)
        .fill(p.k.c.layer_03)
        .border(p.hair, p.k.c.border_muted)
        .child(
            text(initial)
                .font(TextStyle::new(12.0, 600.0))
                .color(p.text()),
        );

    let details = col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(1.0)
        .child(text(username).font(STRONG).color(p.text()).truncate())
        .child(text(status_text).font(META).color(status_color).truncate());

    row()
        .key(key)
        .role("button")
        .label(pick_name.clone())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .min_h(56.0)
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .radius(p.k.radius.md)
        .hover_fill(p.k.c.hover)
        .press_fill(p.k.c.pressed)
        .on_press(move |s: &mut State, tx: &mut Tx| s.gate_pick(&pick_name, tx))
        .child(avatar)
        .child(details)
        .child(rune::icon(ic::CHEVRON_RIGHT, 14.0).color(p.faint()))
}

fn tab_button(key: &str, label: &str, active: bool, p: Paint) -> El {
    el().key(key)
        .role("tab")
        .label(label.to_string())
        .checked(active)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .grow(1.0)
        .h_full()
        .center()
        .radius(p.k.radius.sm)
        .fill(if active {
            p.k.c.layer_04
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if active { p.k.c.layer_04 } else { p.k.c.hover })
        .child(
            text(label.to_string())
                .font(if active {
                    ROW_TITLE_SELECTED
                } else {
                    ROW_TITLE
                })
                .color(if active { p.text() } else { p.muted() }),
        )
}

fn field_wrap(label: &str, input: El, p: Paint) -> El {
    col()
        .w_full()
        .gap(5.0)
        .child(text(label.to_string()).font(DESCRIPTION).color(p.muted()))
        .child(input)
}

/// The password field with a show/hide switch beside its label, so a typo can be checked
/// before sending instead of after Scratch rejects it.
fn password_wrap(s: &State, lang: Lang, input: El, p: Paint) -> El {
    let revealed = s.login_password_revealed;
    let toggle = row()
        .key("login-password-reveal")
        .role("button")
        .label(t(
            lang,
            if revealed {
                "login.password_hide"
            } else {
                "login.password_show"
            },
        ))
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .gap(4.0)
        .center_y()
        .child(rune::icon(if revealed { ic::EYE_OFF } else { ic::EYE }, 13.0).color(p.muted()))
        .child(
            text(t(
                lang,
                if revealed {
                    "login.password_hide"
                } else {
                    "login.password_show"
                },
            ))
            .font(DESCRIPTION)
            .color(p.muted()),
        )
        .on_press(|s: &mut State, tx: &mut Tx| {
            s.login_password_revealed = !s.login_password_revealed;
            tx.instant();
        });
    col()
        .w_full()
        .gap(5.0)
        .child(
            row()
                .w_full()
                .center_y()
                .child(
                    text(t(lang, "login.password").to_string())
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .grow(1.0),
                )
                .child(toggle),
        )
        .child(input)
}

fn error_banner(message: &str, p: Paint) -> El {
    row()
        .key("login-error")
        .role("alert")
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(p.k.c.danger.bg)
        .border(p.hair, p.k.c.danger.border)
        .child(rune::icon(ic::WARNING, 14.0).color(p.k.c.danger.fg))
        .child(
            text(message.to_string())
                .font(DESCRIPTION)
                .color(p.k.c.danger.fg)
                .wrap()
                .grow(1.0)
                .shrink(),
        )
}

fn secure_note(p: Paint, lang: Lang) -> El {
    row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(rune::icon(ic::LOCK, 13.0).color(p.muted()))
        .child(
            text(t(lang, "login.secure_note").to_string())
                .font(META)
                .color(p.faint())
                .wrap()
                .grow(1.0)
                .shrink(),
        )
}

fn card(p: Paint, key: &str) -> El {
    let mut card = col()
        .key(key)
        .w(392.0)
        .padding(24.0)
        .gap(14.0)
        .radius(p.k.radius.xl)
        .fill(p.k.c.surface_base)
        .border(p.hair, p.k.c.border_muted);
    for shadow in &p.k.elevation.floating {
        card = card.box_shadow(*shadow);
    }
    card
}
