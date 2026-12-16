//! Modal dialogs: accounts, history, settings, bulk confirm, upload and metadata edit.

use std::time::{Duration, Instant};

use rune::{
    Color, Cursor, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input,
};
use rune_kit::{ScrollBar, ScrollBarStyle};

use super::widgets::{self, ButtonKind};
use crate::app::{
    ConfirmState, EditState, FromUrlState, Modal, State, Toast, ToastKind, UploadPhase, UploadState,
};
use crate::backend::UploadTarget;
use crate::i18n::{t, tf};
use crate::icons as ic;
use crate::model::{BulkAction, Lang, ThemePref, format_iso_short};
use crate::theme::{
    DESCRIPTION, DISPLAY, FIELD_TEXT, META, Paint, ROW_TITLE, SECTION, STRONG, Tone,
};

const UPLOAD_DROP_TOAST_SECS: u64 = 4;

const SUBTLE: TextStyle = TextStyle::new(11.5, 440.0).lh(16.0);
const LABEL: TextStyle = TextStyle::new(12.0, 530.0).lh(16.0);
const CONFIRM_BODY: TextStyle = TextStyle::new(13.5, 440.0).lh(20.0);
const DONE_SUMMARY: TextStyle = TextStyle::new(14.0, 530.0).lh(20.0);
const CHOICE_ON: TextStyle = TextStyle::new(12.5, 530.0).lh(18.0);
const CHOICE_OFF: TextStyle = TextStyle::new(12.5, 440.0).lh(18.0);

fn scroll_style(p: Paint) -> ScrollBarStyle {
    ScrollBarStyle::scroll_view(p.k)
        .thumb(p.k.c.text_faint)
        .thumb_hover(p.k.c.text_muted)
        .width(4.0)
        .hover_width(6.0)
}

pub fn modal_view(s: &State, p: Paint, lang: Lang) -> El {
    let dialog: El = match &s.modal {
        Some(Modal::Accounts) => accounts_modal(s, p, lang),
        Some(Modal::History) => history_modal(s, p, lang),
        Some(Modal::Settings) => settings_modal(s, p, lang),
        Some(Modal::Confirm(confirm)) => confirm_modal(s, confirm, p, lang),
        Some(Modal::Upload(up)) => upload_modal(s, up, p, lang),
        Some(Modal::Edit(edit)) => edit_modal(edit, p, lang),
        Some(Modal::FromUrl(form)) => from_url_modal(form, p, lang),
        None => el(),
    };

    el().key("modal-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(p.k.c.scrim)
        .child(dialog)
}

/// A raised rounded dialog sheet with elevated shadows and modal dismissal wiring.
fn sheet(p: Paint, key: &str, width: f32) -> El {
    let mut d = col()
        .key(key)
        .role("dialog")
        .w(width)
        .radius(p.k.radius.xl)
        .fill(p.k.c.surface_base)
        .border(p.hair, p.k.c.border_muted)
        .padding(20.0)
        .gap(14.0);
    for shadow in &p.k.elevation.floating {
        d = d.box_shadow(*shadow);
    }
    d.modal_tx(true, State::request_close_modal)
        .on_escape(State::request_close_modal)
}

/// The sheet's title block: display title, optional description and an optional close button.
fn header(p: Paint, lang: Lang, title: &str, subtitle: Option<String>, closable: bool) -> El {
    let mut titles = col().grow(1.0).shrink().gap(3.0).child(
        text(title.to_string())
            .role("heading")
            .level(2)
            .font(DISPLAY)
            .color(p.text()),
    );
    if let Some(sub) = subtitle {
        titles = titles.child(text(sub).font(DESCRIPTION).color(p.muted()).wrap());
    }
    let mut h = row()
        .w_full()
        .justify_between()
        .gap(12.0)
        .center_y()
        .child(titles);
    if closable {
        h = h.child(widgets::icon_button_ghost(
            p,
            "modal-close",
            ic::CLOSE,
            t(lang, "action.close"),
            |s: &mut State, tx: &mut Tx| s.request_close_modal(tx),
        ));
    }
    h
}

/// A quiet inset group surface whose rows are separated by hairlines.
fn group(p: Paint, key: &str) -> El {
    col()
        .key(key)
        .w_full()
        .radius(p.k.radius.lg)
        .fill(p.k.c.layer_01)
        .border(p.hair, p.k.c.border_muted)
}

/// A tinted inline error panel in the danger tone.
fn callout(p: Paint, key: &str, message: String) -> El {
    let d = &p.k.c.danger;
    col()
        .key(key)
        .w_full()
        .padding(10.0)
        .radius(p.k.radius.md)
        .fill(d.bg)
        .border(p.hair, d.border)
        .child(text(message).font(DESCRIPTION).color(d.fg).wrap())
}

/// A compact segmented choice (language, appearance, upload target).
fn choice(p: Paint, key: &str, label: &str, active: bool) -> El {
    let mut c = el()
        .key(key)
        .role("button")
        .label(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(30.0)
        .px(12.0)
        .gap(6.0)
        .center()
        .radius(p.k.radius.md)
        // The chosen option gets an ink edge and a tick, so it reads as picked rather than as
        // a button that happens to be grey.
        .border(
            if active { p.hair.max(1.0) } else { p.hair },
            if active {
                p.k.c.text_base
            } else {
                p.k.c.border_muted
            },
        )
        .fill(if active {
            p.k.c.layer_04
        } else {
            Color::TRANSPARENT
        });
    if active {
        c = c.child(rune::icon(ic::CHECK, 13.0).color(p.text()));
    } else {
        c = c.hover_fill(p.k.c.hover);
    }
    c.child(
        text(label.to_string())
            .font(if active { CHOICE_ON } else { CHOICE_OFF })
            .color(if active { p.text() } else { p.muted() }),
    )
}

fn initial_of(name: &str) -> String {
    match name.chars().next() {
        Some(c) => c.to_uppercase().collect::<String>(),
        None => "?".to_string(),
    }
}

// ---------------------------------------------------------------------- accounts

fn accounts_modal(s: &State, p: Paint, lang: Lang) -> El {
    let mut d = sheet(p, "modal-accounts", 500.0).child(header(
        p,
        lang,
        t(lang, "account.title"),
        Some(t(lang, "account.subtitle").to_string()),
        true,
    ));

    if s.accounts.is_empty() {
        d = d.child(
            text(t(lang, "error.no_accounts").to_string())
                .font(ROW_TITLE)
                .color(p.muted())
                .py(4.0),
        );
    } else {
        let mut surface = group(p, "accounts-group");
        for (i, acc) in s.accounts.iter().enumerate() {
            if i > 0 {
                surface = surface.child(widgets::hairline(p, &format!("account-sep-{i}")).w_full());
            }

            let username = acc.meta.username.clone();
            let current = s
                .active
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(&username));

            let mut details = col().grow(1.0).shrink().gap(2.0).min_w(0.0).child(
                text(username.clone())
                    .font(p.row_title(current))
                    .color(p.text())
                    .truncate(),
            );
            if acc.needs_login || acc.session_id.is_none() {
                details = details.child(
                    text(t(lang, "login.account_needs_relogin").to_string())
                        .font(SUBTLE)
                        .color(p.warning())
                        .truncate(),
                );
            } else {
                details = details.child(
                    text(format!("#{}", acc.meta.user_id))
                        .font(p.tabular(SUBTLE))
                        .color(p.muted())
                        .truncate(),
                );
            }
            if let Some(err) = &acc.credential_error {
                details =
                    details.child(text(err.clone()).font(SUBTLE).color(p.danger()).truncate());
            }

            let mut trailing = row().gap(6.0).center_y().shrink();
            if current {
                trailing = trailing.child(widgets::tone_tag(
                    p,
                    "account-current",
                    t(lang, "account.current"),
                    Tone::Accent,
                ));
            } else {
                let label = t(
                    lang,
                    if acc.needs_login {
                        "account.relogin"
                    } else {
                        "account.switch"
                    },
                )
                .to_string();
                let uname = username.clone();
                let action_key = format!("account-action-{username}");
                trailing = trailing.child(widgets::button(
                    p,
                    &action_key,
                    label,
                    ButtonKind::Secondary,
                    None,
                    move |s: &mut State, tx: &mut Tx| s.gate_pick(&uname, tx),
                ));
            }
            let remove_uname = username.clone();
            let remove_key = format!("account-remove-{username}");
            trailing = trailing.child(widgets::quiet_button(
                p,
                &remove_key,
                t(lang, "account.remove"),
                move |s: &mut State, tx: &mut Tx| {
                    s.account_ask_remove(&remove_uname);
                    tx.instant();
                },
            ));

            let account_row = row()
                .key(format!("account-row-{username}"))
                .w_full()
                .min_h(56.0)
                .px(12.0)
                .py(8.0)
                .gap(10.0)
                .center_y()
                .child(
                    el().size(28.0, 28.0)
                        .radius(14.0)
                        .fill(p.k.c.layer_03)
                        .border(p.hair, p.k.c.border_muted)
                        .center()
                        .shrink()
                        .child(
                            text(initial_of(&username))
                                .font(TextStyle::new(12.0, 600.0))
                                .color(p.text()),
                        ),
                )
                .child(details)
                .child(trailing);

            let mut block = col().w_full().child(account_row);

            if s.remove_pending.as_deref() == Some(username.as_str()) {
                let cancel_key = format!("account-remove-cancel-{username}");
                let confirm_key = format!("account-remove-confirm-{username}");
                let confirm = col()
                    .key(format!("account-confirm-{username}"))
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(8.0)
                    .radius(p.k.radius.md)
                    .fill(p.k.c.danger.bg)
                    .border(p.hair, p.k.c.danger.border)
                    .child(
                        text(t(lang, "account.remove_confirm").to_string())
                            .font(DESCRIPTION)
                            .color(p.k.c.danger.fg)
                            .wrap(),
                    )
                    .child(
                        row()
                            .w_full()
                            .justify_end()
                            .gap(6.0)
                            .child(widgets::quiet_button(
                                p,
                                &cancel_key,
                                t(lang, "action.cancel"),
                                |s: &mut State, tx: &mut Tx| {
                                    s.account_cancel_remove();
                                    tx.instant();
                                },
                            ))
                            .child(widgets::button(
                                p,
                                &confirm_key,
                                t(lang, "account.remove"),
                                ButtonKind::Danger,
                                None,
                                |s: &mut State, tx: &mut Tx| s.account_confirm_remove(tx),
                            )),
                    );
                block = block.child(col().w_full().px(8.0).py(8.0).child(confirm));
            }

            surface = surface.child(block);
        }
        let list = col()
            .key("accounts-list")
            .w_full()
            .max_h(360.0)
            .scroll(ScrollSpec::default())
            .child(surface)
            .scroll_bar_styled(scroll_style(p));
        d = d.child(list);
    }

    d.child(row().w_full().justify_end().gap(8.0).child(widgets::button(
        p,
        "account-add",
        t(lang, "account.add"),
        ButtonKind::Primary,
        Some(ic::PLUS),
        |s: &mut State, tx: &mut Tx| s.add_account(tx),
    )))
}

// ---------------------------------------------------------------------- history

fn history_modal(s: &State, p: Paint, lang: Lang) -> El {
    let mut d = sheet(p, "modal-history", 600.0).child(header(
        p,
        lang,
        t(lang, "history.title"),
        Some(t(lang, "history.subtitle").to_string()),
        true,
    ));

    if s.history.entries.is_empty() {
        d = d.child(
            text(t(lang, "history.empty").to_string())
                .font(ROW_TITLE)
                .color(p.muted())
                .py(4.0),
        );
    } else {
        let mut list = col()
            .key("history-list")
            .w_full()
            .max_h(400.0)
            .gap(8.0)
            .scroll(ScrollSpec::default());
        for (idx, e) in s.history.entries.iter().enumerate() {
            let kind_label = match e.kind.as_str() {
                "zip" => t(lang, "history.kind_zip").to_string(),
                "single" => t(lang, "history.kind_single").to_string(),
                other => other.to_string(),
            };
            let count_s = e.count.to_string();
            let reveal_key = format!("history-reveal-{idx}");
            let reimport_key = format!("history-reimport-{idx}");

            let entry = col()
                .key(format!("history-{idx}"))
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(6.0)
                .radius(p.k.radius.lg)
                .fill(p.k.c.layer_01)
                .border(p.hair, p.k.c.border_muted)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(text(kind_label).font(SECTION).color(p.text()))
                        .child(
                            text(format_iso_short(&e.time))
                                .font(p.tabular(META))
                                .color(p.muted()),
                        )
                        .child(el().grow(1.0))
                        .child(
                            text(tf(lang, "history.count", &[("n", count_s.as_str())]))
                                .font(p.tabular(META))
                                .color(p.faint()),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .min_w(0.0)
                        .gap(8.0)
                        .center_y()
                        .child(
                            text(e.account.clone())
                                .font(SUBTLE)
                                .color(p.muted())
                                .shrink(),
                        )
                        .child(
                            text(e.path.clone())
                                .font(DESCRIPTION)
                                .color(p.muted())
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .truncate_middle(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .justify_end()
                        .child(widgets::button(
                            p,
                            &reveal_key,
                            t(lang, "history.open"),
                            ButtonKind::Ghost,
                            Some(ic::FOLDER),
                            move |s: &mut State, tx: &mut Tx| s.history_reveal(idx, tx),
                        ))
                        .child(widgets::button(
                            p,
                            &reimport_key,
                            t(lang, "history.reimport"),
                            ButtonKind::Secondary,
                            Some(ic::UPLOAD),
                            move |s: &mut State, tx: &mut Tx| s.history_reimport(idx, tx),
                        )),
                );

            list = list.child(entry);
        }
        d = d.child(list.scroll_bar_styled(scroll_style(p)));
    }
    d
}

// ---------------------------------------------------------------------- settings

fn settings_modal(s: &State, p: Paint, lang: Lang) -> El {
    let ja_label = t(lang, "settings.language_ja").to_string();
    let en_label = t(lang, "settings.language_en").to_string();
    let lang_row = row()
        .w_full()
        .gap(6.0)
        .child(
            choice(p, "lang-ja", &ja_label, s.lang == Lang::Ja)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_lang(Lang::Ja, tx)),
        )
        .child(
            choice(p, "lang-en", &en_label, s.lang == Lang::En)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_lang(Lang::En, tx)),
        );

    let system_label = t(lang, "settings.theme_system").to_string();
    let light_label = t(lang, "settings.theme_light").to_string();
    let dark_label = t(lang, "settings.theme_dark").to_string();
    let theme_row = row()
        .w_full()
        .gap(6.0)
        .child(
            choice(
                p,
                "theme-system",
                &system_label,
                s.theme_pref == ThemePref::System,
            )
            .on_press(|s: &mut State, tx: &mut Tx| s.set_theme(ThemePref::System, tx)),
        )
        .child(
            choice(
                p,
                "theme-light",
                &light_label,
                s.theme_pref == ThemePref::Light,
            )
            .on_press(|s: &mut State, tx: &mut Tx| s.set_theme(ThemePref::Light, tx)),
        )
        .child(
            choice(
                p,
                "theme-dark",
                &dark_label,
                s.theme_pref == ThemePref::Dark,
            )
            .on_press(|s: &mut State, tx: &mut Tx| s.set_theme(ThemePref::Dark, tx)),
        );

    sheet(p, "modal-settings", 460.0)
        .child(header(p, lang, t(lang, "settings.title"), None, true))
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text(t(lang, "settings.language").to_string())
                        .font(LABEL)
                        .color(p.muted()),
                )
                .child(lang_row),
        )
        .child(widgets::hairline(p, "settings-sep-1").w_full())
        .child(
            col()
                .w_full()
                .gap(8.0)
                .child(
                    text(t(lang, "settings.theme").to_string())
                        .font(LABEL)
                        .color(p.muted()),
                )
                .child(theme_row),
        )
        .child(widgets::hairline(p, "settings-sep-2").w_full())
        .child(
            text(t(lang, "settings.about").to_string())
                .font(DESCRIPTION)
                .color(p.faint())
                .wrap(),
        )
}

// ---------------------------------------------------------------------- confirm

/// How many project names a confirm dialog lists before "and N more".
const CONFIRM_NAMES: usize = 5;

/// The projects an action is about to touch, by name, so the last look says which ones.
fn affected_list(s: &State, ids: &[u64], p: Paint, lang: Lang) -> El {
    let mut list = col()
        .key("confirm-names")
        .w_full()
        .px(12.0)
        .py(8.0)
        .gap(2.0)
        .radius(p.k.radius.md)
        .fill(p.k.c.layer_01)
        .border(p.hair, p.k.c.border_muted);
    for id in ids.iter().take(CONFIRM_NAMES) {
        let title = s
            .find_project(*id)
            .map(|p| p.title.clone())
            .unwrap_or_else(|| format!("#{id}"));
        list = list.child(
            row()
                .w_full()
                .h(24.0)
                .gap(8.0)
                .center_y()
                .child(
                    text(title)
                        .font(ROW_TITLE)
                        .color(p.text())
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(
                    text(format!("#{id}"))
                        .font(p.tabular(META))
                        .color(p.faint()),
                ),
        );
    }
    if ids.len() > CONFIRM_NAMES {
        let rest = (ids.len() - CONFIRM_NAMES).to_string();
        list = list.child(
            text(tf(lang, "confirm.more", &[("n", rest.as_str())]))
                .font(DESCRIPTION)
                .color(p.muted())
                .pt(2.0),
        );
    }
    list
}

fn confirm_modal(s: &State, confirm: &ConfirmState, p: Paint, lang: Lang) -> El {
    let n = confirm.ids.len().to_string();
    let (title, body, confirm_label, kind) = match confirm.action {
        BulkAction::DeleteForever => (
            t(lang, "confirm.delete_title").to_string(),
            tf(lang, "confirm.delete_body", &[("n", n.as_str())]),
            t(lang, "confirm.delete_action").to_string(),
            ButtonKind::Danger,
        ),
        BulkAction::Trash => (
            t(lang, "confirm.trash_title").to_string(),
            tf(lang, "confirm.trash_body", &[("n", n.as_str())]),
            t(lang, "confirm.trash_action").to_string(),
            ButtonKind::Primary,
        ),
        BulkAction::Unshare => (
            t(lang, "confirm.unshare_title").to_string(),
            tf(lang, "confirm.unshare_body", &[("n", n.as_str())]),
            t(lang, "confirm.unshare_action").to_string(),
            ButtonKind::Primary,
        ),
        BulkAction::Restore => (
            t(lang, "confirm.restore_title").to_string(),
            tf(lang, "confirm.restore_body", &[("n", n.as_str())]),
            t(lang, "confirm.restore_action").to_string(),
            ButtonKind::Primary,
        ),
        BulkAction::Share => (
            t(lang, "confirm.share_title").to_string(),
            tf(lang, "confirm.share_body", &[("n", n.as_str())]),
            t(lang, "confirm.share_action").to_string(),
            ButtonKind::Primary,
        ),
    };

    sheet(p, "modal-confirm", 440.0)
        .child(header(p, lang, &title, None, false))
        .child(text(body).font(CONFIRM_BODY).color(p.muted()).wrap())
        .child(affected_list(s, &confirm.ids, p, lang))
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(widgets::quiet_button(
                    p,
                    "confirm-cancel",
                    t(lang, "action.cancel"),
                    |s: &mut State, tx: &mut Tx| s.close_modal(tx),
                ))
                .child(widgets::button(
                    p,
                    "confirm-accept",
                    confirm_label,
                    kind,
                    None,
                    |s: &mut State, tx: &mut Tx| s.confirm_accept(tx),
                )),
        )
}

// ---------------------------------------------------------------------- edit

fn edit_title_access(s: &mut State) -> Option<&mut TextEdit> {
    match &mut s.modal {
        Some(Modal::Edit(e)) => Some(&mut e.title),
        _ => None,
    }
}

/// One "before / after" line in the edit dialog's last look.
fn change_row(p: Paint, label: &str, value: &str, strong: bool) -> El {
    row()
        .w_full()
        .gap(12.0)
        .items_start()
        .child(text(label.to_string()).font(LABEL).color(p.muted()).w(64.0))
        .child(
            text(value.to_string())
                .font(if strong { STRONG } else { ROW_TITLE })
                .color(if strong { p.text() } else { p.muted() })
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .wrap(),
        )
}

fn edit_confirm_modal(edit: &EditState, p: Paint, lang: Lang) -> El {
    let new_title = edit.title.text.trim().to_string();
    let save_label = t(
        lang,
        if edit.busy {
            "edit.saving"
        } else {
            "edit.confirm_action"
        },
    );
    let mut d = sheet(p, "modal-edit", 460.0)
        .child(header(
            p,
            lang,
            t(lang, "edit.confirm_title"),
            None,
            !edit.busy,
        ))
        .child(
            text(t(lang, "edit.confirm_body").to_string())
                .font(CONFIRM_BODY)
                .color(p.muted())
                .wrap(),
        )
        .child(
            col()
                .key("edit-change")
                .w_full()
                .px(12.0)
                .py(10.0)
                .gap(8.0)
                .radius(p.k.radius.md)
                .fill(p.k.c.layer_01)
                .border(p.hair, p.k.c.border_muted)
                .child(change_row(
                    p,
                    t(lang, "edit.before"),
                    &edit.original_title,
                    false,
                ))
                .child(change_row(p, t(lang, "edit.after"), &new_title, true)),
        );
    if let Some(err) = &edit.error {
        d = d.child(callout(p, "edit-error", err.clone()).role("alert"));
    }
    d.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .child(widgets::button_enabled(
                p,
                "edit-back",
                t(lang, "action.back"),
                ButtonKind::Ghost,
                None,
                !edit.busy,
                |s: &mut State, tx: &mut Tx| s.edit_back(tx),
            ))
            .child(
                widgets::button_enabled(
                    p,
                    "edit-commit",
                    save_label,
                    ButtonKind::Primary,
                    None,
                    !edit.busy,
                    |s: &mut State, tx: &mut Tx| s.edit_commit(tx),
                )
                .autofocus(),
            ),
    )
}

fn edit_modal(edit: &EditState, p: Paint, lang: Lang) -> El {
    if edit.confirming {
        return edit_confirm_modal(edit, p, lang);
    }
    let mut title_input = widgets::field(text_input(&edit.title, FIELD_TEXT), p)
        .key("edit-title-input")
        .label(t(lang, "edit.project_title").to_string())
        .placeholder(t(lang, "edit.project_title"), p.faint())
        .single_line()
        .read_only(edit.busy)
        .w_full();
    if !edit.busy {
        title_input = title_input
            .autofocus()
            .on_edit_opt(edit_title_access)
            .on_submit(|s: &mut State, tx: &mut Tx| s.edit_save(tx));
    }

    let mut d = sheet(p, "modal-edit", 460.0)
        .child(header(p, lang, t(lang, "edit.title"), None, !edit.busy))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text(t(lang, "edit.project_title").to_string())
                        .font(LABEL)
                        .color(p.muted()),
                )
                .child(title_input),
        );

    if let Some(err) = &edit.error {
        d = d.child(callout(p, "edit-error", err.clone()).role("alert"));
    }

    let cancel = widgets::button_enabled(
        p,
        "edit-cancel",
        t(lang, "action.cancel"),
        ButtonKind::Ghost,
        None,
        !edit.busy,
        |s: &mut State, tx: &mut Tx| s.request_close_modal(tx),
    );
    let save_label = t(lang, "edit.save");
    let save = widgets::button_enabled(
        p,
        "edit-save",
        save_label,
        ButtonKind::Primary,
        None,
        !edit.busy,
        |s: &mut State, tx: &mut Tx| s.edit_save(tx),
    );

    d.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .child(cancel)
            .child(save),
    )
}

// ---------------------------------------------------------------------- save by link or id

fn from_url_access(s: &mut State) -> Option<&mut TextEdit> {
    match &mut s.modal {
        Some(Modal::FromUrl(form)) => Some(&mut form.input),
        _ => None,
    }
}

fn from_url_modal(form: &FromUrlState, p: Paint, lang: Lang) -> El {
    let mut input = widgets::field(text_input(&form.input, FIELD_TEXT), p)
        .key("from-url-input")
        .label(t(lang, "from_url.field").to_string())
        .placeholder("https://scratch.mit.edu/projects/…", p.faint())
        .single_line()
        .read_only(form.busy)
        .w_full();
    if !form.busy {
        input = input
            .autofocus()
            .on_edit_opt(from_url_access)
            .on_submit(|s: &mut State, tx: &mut Tx| s.from_url_submit(tx));
    }
    let mut d = sheet(p, "modal-from-url", 480.0)
        .child(header(
            p,
            lang,
            t(lang, "from_url.title"),
            Some(t(lang, "from_url.body").to_string()),
            true,
        ))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text(t(lang, "from_url.field").to_string())
                        .font(LABEL)
                        .color(p.muted()),
                )
                .child(input),
        );
    if let Some(err) = &form.error {
        d = d.child(callout(p, "from-url-error", err.clone()).role("alert"));
    }
    let submit = if form.busy {
        "from_url.looking"
    } else {
        "from_url.submit"
    };
    d.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .child(widgets::button(
                p,
                "from-url-cancel",
                t(lang, "action.cancel"),
                ButtonKind::Ghost,
                None,
                |s: &mut State, tx: &mut Tx| s.request_close_modal(tx),
            ))
            .child(widgets::button_enabled(
                p,
                "from-url-submit",
                t(lang, submit),
                ButtonKind::Primary,
                None,
                !form.busy,
                |s: &mut State, tx: &mut Tx| s.from_url_submit(tx),
            )),
    )
}

// ---------------------------------------------------------------------- upload

/// The upload's last look: which files become new projects and which replace an existing
/// project on Scratch, before anything is sent.
fn upload_review(s: &State, up: &UploadState, p: Paint, lang: Lang) -> El {
    let ready: Vec<&crate::app::UploadCandidate> = up
        .candidates
        .iter()
        .filter(|c| c.selected && c.error.is_none() && c.bytes.is_some())
        .collect();
    let creates: Vec<&crate::app::UploadCandidate> = ready
        .iter()
        .copied()
        .filter(|c| c.target == UploadTarget::New)
        .collect();
    let replaces: Vec<(&crate::app::UploadCandidate, u64)> = ready
        .iter()
        .filter_map(|c| match c.target {
            UploadTarget::Update(id) => Some((*c, id)),
            UploadTarget::New => None,
        })
        .collect();
    let n = ready.len().to_string();

    let group = |key: &str, heading: String, rows: Vec<(String, String)>| -> El {
        let mut list = col()
            .key(key.to_string())
            .w_full()
            .px(12.0)
            .py(8.0)
            .gap(2.0)
            .radius(p.k.radius.md)
            .fill(p.k.c.layer_01)
            .border(p.hair, p.k.c.border_muted);
        let total = rows.len();
        for (title, meta) in rows.into_iter().take(CONFIRM_NAMES) {
            list = list.child(
                row()
                    .w_full()
                    .h(24.0)
                    .gap(8.0)
                    .center_y()
                    .child(
                        text(title)
                            .font(ROW_TITLE)
                            .color(p.text())
                            .grow(1.0)
                            .shrink()
                            .truncate(),
                    )
                    .child(
                        text(meta)
                            .font(p.tabular(META))
                            .color(p.faint())
                            .shrink()
                            .truncate(),
                    ),
            );
        }
        if total > CONFIRM_NAMES {
            let rest = (total - CONFIRM_NAMES).to_string();
            list = list.child(
                text(tf(lang, "confirm.more", &[("n", rest.as_str())]))
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .pt(2.0),
            );
        }
        col()
            .w_full()
            .gap(6.0)
            .child(text(heading).font(LABEL).color(p.muted()))
            .child(list)
    };

    let mut body = col().key("upload-review").w_full().gap(14.0).child(
        text(tf(lang, "upload.review_body", &[("n", n.as_str())]))
            .font(CONFIRM_BODY)
            .color(p.muted())
            .wrap(),
    );
    if !creates.is_empty() {
        let count = creates.len().to_string();
        body = body.child(group(
            "upload-review-new",
            tf(lang, "upload.review_new", &[("n", count.as_str())]),
            creates
                .iter()
                .map(|c| (c.title.clone(), c.source_name.clone()))
                .collect(),
        ));
    }
    if !replaces.is_empty() {
        let count = replaces.len().to_string();
        body = body
            .child(group(
                "upload-review-replace",
                tf(lang, "upload.review_replace", &[("n", count.as_str())]),
                replaces
                    .iter()
                    .map(|(c, id)| {
                        let current = s
                            .find_project(*id)
                            .map(|p| p.title.clone())
                            .unwrap_or_else(|| c.title.clone());
                        (current, format!("#{id}"))
                    })
                    .collect(),
            ))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_start()
                    .child(rune::icon(ic::WARNING, 14.0).color(p.warning()))
                    .child(
                        text(t(lang, "upload.review_replace_note").to_string())
                            .font(DESCRIPTION)
                            .color(p.warning())
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .wrap(),
                    ),
            );
    }

    body.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .child(widgets::button(
                p,
                "upload-review-back",
                t(lang, "action.back"),
                ButtonKind::Ghost,
                None,
                |s: &mut State, tx: &mut Tx| s.upload_review_back(tx),
            ))
            .child(
                widgets::button(
                    p,
                    "upload-start",
                    tf(lang, "upload.review_action", &[("n", n.as_str())]),
                    ButtonKind::Primary,
                    Some(ic::UPLOAD),
                    |s: &mut State, tx: &mut Tx| s.upload_start(tx),
                )
                .autofocus(),
            ),
    )
}

fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

/// Explain why one upload failed in the user's language, keeping the server's own words for
/// anything unexpected so it can still be reported.
fn upload_error_text(lang: Lang, err: &scapi::ScapiError) -> String {
    use scapi::ScapiError as E;
    match err {
        E::Unauthorized(_) | E::InvalidSession(_) => t(lang, "upload.err_auth").to_string(),
        E::Forbidden(_) => t(lang, "upload.err_forbidden").to_string(),
        E::NotFound(_) => t(lang, "upload.err_not_found").to_string(),
        E::RateLimited(_) => t(lang, "upload.err_rate_limited").to_string(),
        E::Cancelled => t(lang, "upload.err_cancelled").to_string(),
        E::Network(_) => t(lang, "upload.err_network").to_string(),
        E::InvalidProject(detail) => tf(lang, "upload.err_project", &[("err", detail.as_str())]),
        E::Http { status, .. } if *status == 413 => t(lang, "upload.err_too_large").to_string(),
        other => tf(
            lang,
            "upload.err_other",
            &[("err", other.to_string().as_str())],
        ),
    }
}

fn upload_modal(s: &State, up: &UploadState, p: Paint, lang: Lang) -> El {
    let title = t(lang, "upload.title");
    let mut d = sheet(p, "modal-upload", 620.0)
        .child(header(p, lang, title, None, true))
        .accepts_extensions(&["sb3", "zip"])
        .on_drop_files(|s: &mut State, files, tx: &mut Tx| s.files_dropped(files, tx))
        .on_drop_rejected(|s: &mut State, _files, tx: &mut Tx| {
            let delay = Duration::from_secs(UPLOAD_DROP_TOAST_SECS);
            let message = t(s.lang, "drop.unsupported").to_string();
            s.toast = Some(Toast {
                text: message,
                kind: ToastKind::Info,
            });
            s.toast_deadline = Some(Instant::now() + delay);
            tx.wake_after(delay);
            tx.instant();
        });

    match up.phase {
        UploadPhase::Picking => {
            let mut zone = col()
                .key("upload-dropzone")
                .w_full()
                .padding(28.0)
                .gap(10.0)
                .center()
                .radius(p.k.radius.lg)
                .fill(p.k.c.layer_01)
                .border(p.hair, p.k.c.border_muted)
                .child(
                    el().size(44.0, 44.0)
                        .radius(12.0)
                        .fill(p.k.c.layer_03)
                        .radial_gradient(
                            [0.35, 0.25],
                            [44.0, 44.0],
                            [(0.0, p.k.c.layer_04), (1.0, p.k.c.layer_03)],
                        )
                        .center()
                        .child(rune::icon(ic::UPLOAD, 20.0).color(p.text())),
                )
                .child(
                    text(t(lang, "upload.drop_title").to_string())
                        .font(STRONG)
                        .color(p.text()),
                )
                .child(
                    text(t(lang, "upload.drop_sub").to_string())
                        .font(DESCRIPTION)
                        .color(p.muted()),
                );
            if up.preparing {
                zone = zone.child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(rune::icon(ic::REFRESH, 14.0).color(p.muted()))
                        .child(
                            text(t(lang, "upload.preparing").to_string())
                                .font(SUBTLE)
                                .color(p.muted()),
                        ),
                );
            } else {
                zone = zone.child(widgets::button(
                    p,
                    "upload-choose",
                    t(lang, "upload.choose_files"),
                    ButtonKind::Secondary,
                    Some(ic::UPLOAD),
                    |s: &mut State, tx: &mut Tx| s.upload_pick_files(tx),
                ));
            }
            d = d.child(zone);
            if let Some(err) = &up.error {
                d = d.child(callout(p, "upload-error", err.clone()));
            }
            d = d.child(row().w_full().justify_end().gap(8.0).child(widgets::button(
                p,
                "upload-cancel",
                t(lang, "action.cancel"),
                ButtonKind::Ghost,
                None,
                |s: &mut State, tx: &mut Tx| s.request_close_modal(tx),
            )));
        }

        UploadPhase::Ready if up.confirming => {
            d = d.child(upload_review(s, up, p, lang));
        }

        UploadPhase::Ready => {
            let selected_count = s.upload_selected_count();
            let sel_s = selected_count.to_string();
            let total_s = up.candidates.len().to_string();

            d = d.child(
                text(tf(
                    lang,
                    "upload.selected_count",
                    &[("n", sel_s.as_str()), ("total", total_s.as_str())],
                ))
                .font(p.tabular(DESCRIPTION))
                .color(p.muted()),
            );
            if let Some(err) = &up.error {
                d = d.child(callout(p, "upload-error", err.clone()));
            }

            let mut list = col()
                .key("upload-list")
                .w_full()
                .max_h(360.0)
                .gap(8.0)
                .scroll(ScrollSpec::default());

            for (idx, c) in up.candidates.iter().enumerate() {
                let invalid = c.error.is_some();
                let selected = c.selected && !invalid;

                let check: El = if invalid {
                    // Same footprint as the kit checkbox (16 pt box plus its 12 pt label gap),
                    // so an unreadable file lines up with the rows around it.
                    row().w(28.0).shrink().child(
                        el().size(16.0, 16.0)
                            .radius(p.k.radius.sm)
                            .border(p.hair.max(0.5), p.k.c.border_muted)
                            .opacity(0.4),
                    )
                } else {
                    let check_key = format!("upload-check-{idx}");
                    widgets::checkbox(
                        p,
                        &check_key,
                        selected,
                        false,
                        &c.title,
                        move |s: &mut State, tx: &mut Tx| s.upload_toggle_candidate(idx, tx),
                    )
                };

                let meta_label = t(
                    lang,
                    if c.from_meta {
                        "upload.from_meta"
                    } else {
                        "upload.title_from_file"
                    },
                )
                .to_string();
                let meta_tone = if c.from_meta {
                    Tone::Accent
                } else {
                    Tone::Neutral
                };
                let meta_key = format!("upload-meta-{idx}");
                let meta_row = row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(widgets::tone_tag(p, &meta_key, meta_label, meta_tone))
                    .child(
                        text(c.source_name.clone())
                            .font(META)
                            .color(p.faint())
                            .grow(1.0)
                            .shrink()
                            .truncate(),
                    )
                    .child(
                        text(format_size(c.size))
                            .font(p.tabular(META))
                            .color(p.faint())
                            .shrink(),
                    );

                let mut content = col()
                    .grow(1.0)
                    .shrink()
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        text(c.title.clone())
                            .font(STRONG)
                            .color(if invalid { p.muted() } else { p.text() })
                            .truncate(),
                    )
                    .child(meta_row);

                if let Some(err) = &c.error {
                    content = content.child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_start()
                            .child(rune::icon(ic::WARNING, 14.0).color(p.danger()))
                            .child(
                                text(tf(lang, "upload.invalid", &[("err", err.as_str())]))
                                    .font(DESCRIPTION)
                                    .color(p.danger())
                                    .grow(1.0)
                                    .shrink()
                                    .wrap(),
                            ),
                    );
                } else {
                    let update_id = c.project_id.filter(|&id| s.project_exists(id));
                    let targets = if let Some(id) = update_id {
                        let new_label = t(lang, "upload.mode_new").to_string();
                        let new_key = format!("upload-new-{idx}");
                        let id_s = id.to_string();
                        let update_label = tf(lang, "upload.mode_update", &[("id", id_s.as_str())]);
                        let update_key = format!("upload-update-{idx}");
                        row()
                            .w_full()
                            .gap(6.0)
                            .flex_wrap()
                            .center_y()
                            .child(
                                choice(p, &new_key, &new_label, c.target == UploadTarget::New)
                                    .on_press(move |s: &mut State, tx: &mut Tx| {
                                        s.upload_set_target_new(idx, tx)
                                    }),
                            )
                            .child(
                                choice(
                                    p,
                                    &update_key,
                                    &update_label,
                                    c.target == UploadTarget::Update(id),
                                )
                                .on_press(
                                    move |s: &mut State, tx: &mut Tx| {
                                        s.upload_set_target_update(idx, tx)
                                    },
                                ),
                            )
                    } else {
                        // Only one thing can happen to this file, so say it instead of showing
                        // a lone, already-pressed button.
                        row()
                            .w_full()
                            .gap(6.0)
                            .center_y()
                            .child(rune::icon(ic::PLUS, 13.0).color(p.muted()))
                            .child(
                                text(t(lang, "upload.will_create").to_string())
                                    .font(DESCRIPTION)
                                    .color(p.muted()),
                            )
                    };
                    content = content.child(targets);

                    if let Some(id) = c.project_id {
                        if !s.project_exists(id) {
                            let id_s = id.to_string();
                            content = content.child(
                                text(tf(
                                    lang,
                                    "upload.warning_not_found",
                                    &[("id", id_s.as_str())],
                                ))
                                .font(SUBTLE)
                                .color(p.warning())
                                .wrap(),
                            );
                        }
                    }
                    if matches!(c.target, UploadTarget::New) && s.title_exists(&c.title, None) {
                        let title_s = c.title.clone();
                        content = content.child(
                            text(tf(
                                lang,
                                "upload.conflict_title",
                                &[("title", title_s.as_str())],
                            ))
                            .font(SUBTLE)
                            .color(p.warning())
                            .wrap(),
                        );
                    }
                }

                let card = row()
                    .key(format!("upload-candidate-{idx}"))
                    .w_full()
                    .gap(10.0)
                    .items_start()
                    .px(12.0)
                    .py(10.0)
                    .radius(p.k.radius.lg)
                    .fill(p.k.c.layer_01)
                    .border(
                        p.hair,
                        if selected {
                            p.k.c.border_strong
                        } else {
                            p.k.c.border_muted
                        },
                    )
                    .child(check)
                    .child(content);
                list = list.child(card);
            }
            d = d.child(list.scroll_bar_styled(scroll_style(p)));

            let back = widgets::quiet_button(
                p,
                "upload-back",
                t(lang, "upload.back_to_pick"),
                |s: &mut State, tx: &mut Tx| s.upload_back_to_pick(tx),
            );

            let start_label = tf(lang, "upload.start", &[("n", sel_s.as_str())]);
            let start = widgets::button_enabled(
                p,
                "upload-start",
                start_label,
                ButtonKind::Primary,
                None,
                selected_count > 0,
                |s: &mut State, tx: &mut Tx| s.upload_review(tx),
            );

            d = d.child(
                row()
                    .w_full()
                    .justify_end()
                    .gap(8.0)
                    .child(back)
                    .child(start),
            );
        }

        UploadPhase::Done => {
            let failed_n = up.results.iter().filter(|r| r.error.is_some()).count();
            let ok_n = up.results.len() - failed_n;
            let ok_s = ok_n.to_string();
            let summary = if failed_n == 0 {
                tf(lang, "upload.done_all", &[("ok", ok_s.as_str())])
            } else {
                let failed_s = failed_n.to_string();
                tf(
                    lang,
                    "upload.done",
                    &[("ok", ok_s.as_str()), ("failed", failed_s.as_str())],
                )
            };
            d = d.child(text(summary).font(DONE_SUMMARY).color(p.text()).wrap());
            if up.auth_failed {
                d = d.child(callout(
                    p,
                    "upload-auth-error",
                    t(lang, "error.auth_expired").to_string(),
                ));
            }

            if !up.results.is_empty() {
                let mut list = col()
                    .key("upload-results")
                    .w_full()
                    .max_h(280.0)
                    .gap(6.0)
                    .scroll(ScrollSpec::default());
                for (idx, r) in up.results.iter().enumerate() {
                    let success = r.error.is_none();
                    let detail = if success {
                        match r.target {
                            UploadTarget::New => {
                                let id_s = r.project_id.unwrap_or(0).to_string();
                                tf(lang, "upload.result_new", &[("id", id_s.as_str())])
                            }
                            UploadTarget::Update(id) => {
                                let id_s = id.to_string();
                                tf(lang, "upload.result_updated", &[("id", id_s.as_str())])
                            }
                        }
                    } else {
                        r.error
                            .as_ref()
                            .map(|e| upload_error_text(lang, e))
                            .unwrap_or_default()
                    };
                    let detail_color = if success { p.muted() } else { p.danger() };
                    let item = row()
                        .key(format!("upload-result-{idx}"))
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .px(12.0)
                        .py(10.0)
                        .radius(p.k.radius.md)
                        .fill(p.k.c.layer_01)
                        .border(p.hair, p.k.c.border_muted)
                        .child(
                            rune::icon(if success { ic::CHECK } else { ic::WARNING }, 16.0)
                                .color(if success { p.success() } else { p.danger() }),
                        )
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .min_w(0.0)
                                .gap(2.0)
                                .child(
                                    text(r.title.clone())
                                        .font(ROW_TITLE)
                                        .color(p.text())
                                        .truncate(),
                                )
                                .child(text(detail).font(DESCRIPTION).color(detail_color).wrap()),
                        );
                    list = list.child(item);
                }
                d = d.child(list.scroll_bar_styled(scroll_style(p)));
            }

            let mut footer = row().w_full().justify_end().gap(8.0);
            if failed_n > 0 {
                let retry_s = failed_n.to_string();
                footer = footer.child(widgets::button(
                    p,
                    "upload-retry-failed",
                    tf(lang, "upload.retry_failed", &[("n", retry_s.as_str())]),
                    ButtonKind::Secondary,
                    Some(ic::REFRESH),
                    |s: &mut State, tx: &mut Tx| s.upload_retry_failed(tx),
                ));
            }
            d = d.child(footer.child(widgets::button(
                p,
                "upload-close",
                t(lang, "action.close"),
                ButtonKind::Primary,
                None,
                |s: &mut State, tx: &mut Tx| s.request_close_modal(tx),
            )));
        }
    }

    d
}
