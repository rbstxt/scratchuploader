//! Modal dialogs: accounts, history, settings, bulk confirm, upload and metadata edit.

use std::time::{Duration, Instant};

use rune::tok::type_;
use rune::{
    Color, Cursor, El, ScrollSpec, TextEdit, TextStyle, Tx, col, el, row, text, text_input,
};

use super::widgets::{
    BadgeKind, ButtonKind, badge, button, button_with_icon, icon_button, progress_bar,
    segmented_option, style_input,
};
use crate::app::{
    ConfirmState, EditState, Modal, State, Toast, ToastKind, UploadPhase, UploadState,
};
use crate::backend::UploadTarget;
use crate::i18n::{t, tf};
use crate::icons::{Icon, icon};
use crate::model::{BulkAction, Lang, ThemePref, format_iso_short};
use crate::theme::Palette;

const UPLOAD_DROP_TOAST_SECS: u64 = 4;

pub fn modal_view(s: &State, pal: &Palette, lang: Lang) -> El {
    let dialog: El = match &s.modal {
        Some(Modal::Accounts) => accounts_modal(s, pal, lang),
        Some(Modal::History) => history_modal(s, pal, lang),
        Some(Modal::Settings) => settings_modal(s, pal, lang),
        Some(Modal::Confirm(confirm)) => confirm_modal(confirm, pal, lang),
        Some(Modal::Upload(up)) => upload_modal(s, up, pal, lang),
        Some(Modal::Edit(edit)) => edit_modal(edit, pal, lang),
        None => el(),
    };

    el().key("modal-backdrop")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(pal.overlay)
        .child(dialog)
}

fn dialog(key: &str, width: f32, pal: &Palette) -> El {
    col()
        .key(key)
        .role("dialog")
        .w(width)
        .radius(14.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .shadow(16.0, 36.0, pal.shadow)
        .padding(20.0)
        .gap(14.0)
        .modal_tx(true, State::request_close_modal)
        .on_escape(State::request_close_modal)
}

fn modal_header(
    title: String,
    subtitle: Option<String>,
    closable: bool,
    pal: &Palette,
    lang: Lang,
) -> El {
    let mut titles = col().grow(1.0).shrink().gap(4.0).child(
        text(title)
            .font(TextStyle::new(16.0, 650.0))
            .color(pal.text),
    );
    if let Some(sub) = subtitle {
        titles = titles.child(
            text(sub)
                .font(TextStyle::new(11.5, 450.0))
                .color(pal.text_2)
                .wrap(),
        );
    }
    let mut header = row()
        .w_full()
        .justify_between()
        .gap(12.0)
        .center_y()
        .child(titles);
    if closable {
        header = header.child(
            icon_button(Icon::Close, t(lang, "action.close"), pal)
                .key("modal-close")
                .on_press(|s: &mut State, tx: &mut Tx| s.request_close_modal(tx)),
        );
    }
    header
}

fn initial_of(name: &str) -> String {
    match name.chars().next() {
        Some(c) => c.to_uppercase().collect::<String>(),
        None => "?".to_string(),
    }
}

fn callout(key: &str, message: String, fg: Color, bg: Color, pal: &Palette) -> El {
    col()
        .key(key)
        .w_full()
        .padding(10.0)
        .radius(8.0)
        .fill(bg)
        .child(
            text(message)
                .font(TextStyle::new(11.5, 500.0))
                .color(fg)
                .wrap(),
        )
        .border(1.0, pal.border)
}

// ---------------------------------------------------------------------- accounts

fn accounts_modal(s: &State, pal: &Palette, lang: Lang) -> El {
    let mut d = dialog("modal-accounts", 560.0, pal).child(modal_header(
        t(lang, "account.title").to_string(),
        Some(t(lang, "account.subtitle").to_string()),
        true,
        pal,
        lang,
    ));

    if s.accounts.is_empty() {
        d = d.child(
            text(t(lang, "error.no_accounts").to_string())
                .font(TextStyle::new(12.0, 450.0))
                .color(pal.text_2),
        );
    } else {
        let mut list = col()
            .key("accounts-list")
            .w_full()
            .max_h(360.0)
            .gap(8.0)
            .scroll(ScrollSpec::default());

        for acc in &s.accounts {
            let username = acc.meta.username.clone();
            let current = s
                .active
                .as_deref()
                .is_some_and(|a| a.eq_ignore_ascii_case(&username));

            let mut details = col().grow(1.0).shrink().gap(2.0).child(
                text(username.clone())
                    .font(TextStyle::new(13.0, 600.0))
                    .color(pal.text)
                    .truncate(),
            );
            if acc.needs_login || acc.session_id.is_none() {
                details = details.child(
                    text(t(lang, "login.account_needs_relogin").to_string())
                        .font(TextStyle::new(11.0, 500.0))
                        .color(pal.warning_text)
                        .truncate(),
                );
            } else {
                details = details.child(
                    text(format!("#{}", acc.meta.user_id))
                        .font(TextStyle::new(11.0, 500.0))
                        .color(pal.text_3)
                        .truncate(),
                );
            }
            if let Some(err) = &acc.credential_error {
                details = details.child(
                    text(err.clone())
                        .font(TextStyle::new(10.5, 450.0))
                        .color(pal.danger_text)
                        .truncate(),
                );
            }

            let mut trailing = row().gap(6.0).center_y().shrink();
            if current {
                trailing = trailing.child(badge(
                    t(lang, "account.current").to_string(),
                    BadgeKind::Accent,
                    pal,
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
                trailing = trailing.child(
                    button(label, ButtonKind::Secondary, pal)
                        .key(format!("account-action-{username}"))
                        .on_press(move |s: &mut State, tx: &mut Tx| s.gate_pick(&uname, tx)),
                );
            }
            let remove_uname = username.clone();
            trailing = trailing.child(
                button(t(lang, "account.remove"), ButtonKind::Ghost, pal)
                    .key(format!("account-remove-{username}"))
                    .on_press(move |s: &mut State, tx: &mut Tx| {
                        s.account_ask_remove(&remove_uname);
                        tx.instant();
                    }),
            );

            let account_row = row()
                .key(format!("account-row-{username}"))
                .w_full()
                .gap(10.0)
                .center_y()
                .padding(10.0)
                .radius(10.0)
                .fill(pal.bg_soft)
                .border(1.0, pal.border)
                .child(
                    el().size(30.0, 30.0)
                        .radius(15.0)
                        .fill(pal.accent_soft)
                        .center()
                        .shrink()
                        .child(
                            text(initial_of(&username))
                                .font(TextStyle::new(12.0, 700.0))
                                .color(pal.accent_text),
                        ),
                )
                .child(details)
                .child(trailing);

            let mut block = col().w_full().gap(6.0).child(account_row);

            if s.remove_pending.as_deref() == Some(username.as_str()) {
                let confirm = col()
                    .key(format!("account-confirm-{username}"))
                    .w_full()
                    .padding(10.0)
                    .gap(8.0)
                    .radius(10.0)
                    .fill(pal.danger_soft)
                    .child(
                        text(t(lang, "account.remove_confirm").to_string())
                            .font(TextStyle::new(11.5, 500.0))
                            .color(pal.danger_text)
                            .wrap(),
                    )
                    .child(
                        row()
                            .w_full()
                            .justify_end()
                            .gap(6.0)
                            .child(
                                button(t(lang, "action.cancel"), ButtonKind::Ghost, pal)
                                    .key(format!("account-remove-cancel-{username}"))
                                    .on_press(|s: &mut State, tx: &mut Tx| {
                                        s.account_cancel_remove();
                                        tx.instant();
                                    }),
                            )
                            .child(
                                button(t(lang, "account.remove"), ButtonKind::Danger, pal)
                                    .key(format!("account-remove-confirm-{username}"))
                                    .on_press(|s: &mut State, tx: &mut Tx| {
                                        s.account_confirm_remove(tx)
                                    }),
                            ),
                    );
                block = block.child(confirm);
            }

            list = list.child(block);
        }
        d = d.child(list);
    }

    d.child(
        row()
            .w_full()
            .gap(8.0)
            .center_y()
            .child(
                button_with_icon(t(lang, "account.add"), ButtonKind::Primary, Icon::Plus, pal)
                    .key("account-add")
                    .on_press(|s: &mut State, tx: &mut Tx| s.add_account(tx)),
            )
            .child(el().grow(1.0)),
    )
}

// ---------------------------------------------------------------------- history

fn history_modal(s: &State, pal: &Palette, lang: Lang) -> El {
    let mut d = dialog("modal-history", 640.0, pal).child(modal_header(
        t(lang, "history.title").to_string(),
        Some(t(lang, "history.subtitle").to_string()),
        true,
        pal,
        lang,
    ));

    if s.history.entries.is_empty() {
        d = d.child(
            text(t(lang, "history.empty").to_string())
                .font(TextStyle::new(12.0, 450.0))
                .color(pal.text_2),
        );
    } else {
        let mut list = col()
            .key("history-list")
            .w_full()
            .max_h(380.0)
            .gap(8.0)
            .scroll(ScrollSpec::default());
        for (idx, e) in s.history.entries.iter().enumerate() {
            let kind_label = match e.kind.as_str() {
                "zip" => t(lang, "history.kind_zip").to_string(),
                "single" => t(lang, "history.kind_single").to_string(),
                other => other.to_string(),
            };
            let count_s = e.count.to_string();

            let entry = col()
                .key(format!("history-{idx}"))
                .w_full()
                .padding(10.0)
                .gap(6.0)
                .radius(10.0)
                .fill(pal.bg_soft)
                .border(1.0, pal.border)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(text(kind_label).font(type_::SECTION).color(pal.accent_text))
                        .child(
                            text(format_iso_short(&e.time))
                                .font(TextStyle::new(11.0, 500.0))
                                .color(pal.text_3),
                        )
                        .child(el().grow(1.0))
                        .child(
                            text(tf(lang, "history.count", &[("n", count_s.as_str())]))
                                .font(TextStyle::new(11.0, 500.0))
                                .color(pal.text_3),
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
                                .font(TextStyle::new(11.0, 550.0))
                                .color(pal.text_2)
                                .shrink(),
                        )
                        .child(
                            text(e.path.clone())
                                .font(TextStyle::new(11.0, 450.0))
                                .color(pal.text_3)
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
                        .child(
                            button_with_icon(
                                t(lang, "history.open"),
                                ButtonKind::Ghost,
                                Icon::Folder,
                                pal,
                            )
                            .key(format!("history-reveal-{idx}"))
                            .on_press(move |s: &mut State, tx: &mut Tx| s.history_reveal(idx, tx)),
                        )
                        .child(
                            button_with_icon(
                                t(lang, "history.reimport"),
                                ButtonKind::Secondary,
                                Icon::Upload,
                                pal,
                            )
                            .key(format!("history-reimport-{idx}"))
                            .on_press(
                                move |s: &mut State, tx: &mut Tx| s.history_reimport(idx, tx),
                            ),
                        ),
                );

            list = list.child(entry);
        }
        d = d.child(list);
    }
    d
}

// ---------------------------------------------------------------------- settings

fn settings_modal(s: &State, pal: &Palette, lang: Lang) -> El {
    let ja_label = t(lang, "settings.language_ja").to_string();
    let en_label = t(lang, "settings.language_en").to_string();
    let lang_row = row()
        .w_full()
        .gap(6.0)
        .child(
            segmented_option(ja_label.clone(), s.lang == Lang::Ja, pal)
                .key("lang-ja")
                .label(ja_label)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_lang(Lang::Ja, tx)),
        )
        .child(
            segmented_option(en_label.clone(), s.lang == Lang::En, pal)
                .key("lang-en")
                .label(en_label)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_lang(Lang::En, tx)),
        );

    let system_label = t(lang, "settings.theme_system").to_string();
    let light_label = t(lang, "settings.theme_light").to_string();
    let dark_label = t(lang, "settings.theme_dark").to_string();
    let theme_row = row()
        .w_full()
        .gap(6.0)
        .child(
            segmented_option(system_label.clone(), s.theme_pref == ThemePref::System, pal)
                .key("theme-system")
                .label(system_label)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_theme(ThemePref::System, tx)),
        )
        .child(
            segmented_option(light_label.clone(), s.theme_pref == ThemePref::Light, pal)
                .key("theme-light")
                .label(light_label)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_theme(ThemePref::Light, tx)),
        )
        .child(
            segmented_option(dark_label.clone(), s.theme_pref == ThemePref::Dark, pal)
                .key("theme-dark")
                .label(dark_label)
                .on_press(|s: &mut State, tx: &mut Tx| s.set_theme(ThemePref::Dark, tx)),
        );

    dialog("modal-settings", 460.0, pal)
        .child(modal_header(
            t(lang, "settings.title").to_string(),
            None,
            true,
            pal,
            lang,
        ))
        .child(
            text(t(lang, "settings.language").to_string())
                .font(type_::SECTION)
                .color(pal.text_2),
        )
        .child(lang_row)
        .child(
            text(t(lang, "settings.theme").to_string())
                .font(type_::SECTION)
                .color(pal.text_2),
        )
        .child(theme_row)
        .child(el().w_full().h(1.0).fill(pal.border))
        .child(
            text(t(lang, "settings.about").to_string())
                .font(TextStyle::new(11.5, 450.0))
                .color(pal.text_3),
        )
}

// ---------------------------------------------------------------------- confirm

fn confirm_modal(confirm: &ConfirmState, pal: &Palette, lang: Lang) -> El {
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
            ButtonKind::Danger,
        ),
        BulkAction::Unshare => (
            t(lang, "bulk.unshare").to_string(),
            tf(lang, "confirm.unshare_body", &[("n", n.as_str())]),
            t(lang, "confirm.unshare_action").to_string(),
            ButtonKind::Primary,
        ),
        BulkAction::Restore => (
            t(lang, "bulk.restore").to_string(),
            tf(lang, "confirm.restore_body", &[("n", n.as_str())]),
            t(lang, "confirm.action").to_string(),
            ButtonKind::Primary,
        ),
        BulkAction::Share => (
            t(lang, "bulk.share").to_string(),
            tf(lang, "confirm.share_body", &[("n", n.as_str())]),
            t(lang, "confirm.action").to_string(),
            ButtonKind::Primary,
        ),
    };

    dialog("modal-confirm", 440.0, pal)
        .child(modal_header(title, None, false, pal, lang))
        .child(
            text(body)
                .font(TextStyle::new(12.5, 450.0))
                .color(pal.text_2)
                .wrap(),
        )
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(
                    button(t(lang, "action.cancel"), ButtonKind::Ghost, pal)
                        .key("confirm-cancel")
                        .on_press(|s: &mut State, tx: &mut Tx| s.close_modal(tx)),
                )
                .child(
                    button(confirm_label, kind, pal)
                        .key("confirm-accept")
                        .on_press(|s: &mut State, tx: &mut Tx| s.confirm_accept(tx)),
                ),
        )
}

// ---------------------------------------------------------------------- edit

fn edit_title_access(s: &mut State) -> Option<&mut TextEdit> {
    match &mut s.modal {
        Some(Modal::Edit(e)) => Some(&mut e.title),
        _ => None,
    }
}

fn edit_modal(edit: &EditState, pal: &Palette, lang: Lang) -> El {
    let mut title_input = style_input(text_input(&edit.title, type_::BODY), pal)
        .key("edit-title-input")
        .label(t(lang, "edit.project_title").to_string())
        .placeholder(t(lang, "edit.project_title"), pal.text_3)
        .single_line()
        .read_only(edit.busy)
        .w_full();
    if !edit.busy {
        title_input = title_input
            .autofocus()
            .on_edit_opt(edit_title_access)
            .on_submit(|s: &mut State, tx: &mut Tx| s.edit_save(tx));
    }

    let mut d = dialog("modal-edit", 480.0, pal)
        .child(modal_header(
            t(lang, "edit.title").to_string(),
            None,
            !edit.busy,
            pal,
            lang,
        ))
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text(t(lang, "edit.project_title").to_string())
                        .font(type_::SECTION)
                        .color(pal.text_2),
                )
                .child(title_input),
        );

    if let Some(err) = &edit.error {
        d = d.child(
            text(err.clone())
                .key("edit-error")
                .role("alert")
                .font(TextStyle::new(11.5, 500.0))
                .color(pal.danger_text)
                .wrap(),
        );
    }

    let mut cancel = button(t(lang, "action.cancel"), ButtonKind::Ghost, pal).key("edit-cancel");
    if edit.busy {
        cancel = cancel.opacity(0.5).disabled(true);
    } else {
        cancel = cancel.on_press(|s: &mut State, tx: &mut Tx| s.request_close_modal(tx));
    }

    let mut save = button(
        t(
            lang,
            if edit.busy {
                "edit.saving"
            } else {
                "edit.save"
            },
        ),
        ButtonKind::Primary,
        pal,
    )
    .key("edit-save");
    if edit.busy {
        save = save.opacity(0.6).disabled(true);
    } else {
        save = save.on_press(|s: &mut State, tx: &mut Tx| s.edit_save(tx));
    }

    d.child(
        row()
            .w_full()
            .justify_end()
            .gap(8.0)
            .child(cancel)
            .child(save),
    )
}

// ---------------------------------------------------------------------- upload

fn format_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

fn upload_modal(s: &State, up: &UploadState, pal: &Palette, lang: Lang) -> El {
    let closable = up.phase != UploadPhase::Uploading;
    let title = if up.phase == UploadPhase::Uploading {
        t(lang, "upload.uploading_title")
    } else {
        t(lang, "upload.title")
    };
    let header = modal_header(title.to_string(), None, closable, pal, lang);
    let mut d = dialog("modal-upload", 620.0, pal)
        .child(header)
        .accepts_extensions(&["sb3", "zip"])
        .on_drop_files(|s: &mut State, files, tx: &mut Tx| s.files_dropped(files, tx))
        .on_drop_rejected(|s: &mut State, _files, tx: &mut Tx| {
            let delay = Duration::from_secs(UPLOAD_DROP_TOAST_SECS);
            s.toast = Some(Toast {
                text: t(s.lang, "drop.unsupported").to_string(),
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
                .padding(26.0)
                .radius(12.0)
                .fill(pal.surface_2)
                .border(1.5, pal.border_strong)
                .gap(8.0)
                .center()
                .child(icon(Icon::Upload, pal.accent, 26.0))
                .child(
                    text(t(lang, "upload.drop_title").to_string())
                        .font(TextStyle::new(13.0, 600.0))
                        .color(pal.text),
                )
                .child(
                    text(t(lang, "upload.drop_sub").to_string())
                        .font(TextStyle::new(11.5, 450.0))
                        .color(pal.text_2),
                );
            if up.preparing {
                zone = zone.child(
                    row()
                        .gap(8.0)
                        .center_y()
                        .child(icon(Icon::Refresh, pal.text_2, 15.0))
                        .child(
                            text(t(lang, "upload.preparing").to_string())
                                .font(TextStyle::new(12.0, 500.0))
                                .color(pal.text_2),
                        ),
                );
            } else {
                zone = zone.child(
                    button(t(lang, "upload.choose_files"), ButtonKind::Secondary, pal)
                        .key("upload-choose")
                        .on_press(|s: &mut State, tx: &mut Tx| s.upload_pick_files(tx)),
                );
            }
            d = d.child(zone);
            if let Some(err) = &up.error {
                d = d.child(callout(
                    "upload-error",
                    err.clone(),
                    pal.danger_text,
                    pal.danger_soft,
                    pal,
                ));
            }
            d = d.child(
                row().w_full().justify_end().gap(8.0).child(
                    button(t(lang, "action.cancel"), ButtonKind::Ghost, pal)
                        .key("upload-cancel")
                        .on_press(|s: &mut State, tx: &mut Tx| s.request_close_modal(tx)),
                ),
            );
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
                .font(TextStyle::new(11.5, 500.0))
                .color(pal.text_2),
            );
            if let Some(err) = &up.error {
                d = d.child(callout(
                    "upload-error",
                    err.clone(),
                    pal.danger_text,
                    pal.danger_soft,
                    pal,
                ));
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
                    el().size(18.0, 18.0)
                        .radius(5.0)
                        .border(1.5, pal.border)
                        .opacity(0.4)
                        .shrink()
                } else {
                    let mut chk = el()
                        .key(format!("upload-check-{idx}"))
                        .role("checkbox")
                        .label(c.title.clone())
                        .focusable(true)
                        .press_on_return()
                        .cursor(Cursor::Pointer)
                        .size(18.0, 18.0)
                        .radius(5.0)
                        .center()
                        .shrink()
                        .checked(selected)
                        .fill(if selected {
                            pal.accent
                        } else {
                            Color::TRANSPARENT
                        })
                        .border(
                            1.5,
                            if selected {
                                pal.accent
                            } else {
                                pal.border_strong
                            },
                        )
                        .on_press(move |s: &mut State, tx: &mut Tx| {
                            s.upload_toggle_candidate(idx, tx)
                        });
                    if selected {
                        chk = chk.child(icon(Icon::Check, Color::WHITE, 12.0));
                    }
                    chk
                };

                let meta_badge_kind = if c.from_meta {
                    BadgeKind::Info
                } else {
                    BadgeKind::Neutral
                };
                let meta_badge_label = t(
                    lang,
                    if c.from_meta {
                        "upload.from_meta"
                    } else {
                        "upload.title_from_file"
                    },
                )
                .to_string();
                let meta_row = row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(badge(meta_badge_label, meta_badge_kind, pal))
                    .child(
                        text(c.source_name.clone())
                            .font(TextStyle::new(10.5, 450.0))
                            .color(pal.text_3)
                            .grow(1.0)
                            .shrink()
                            .truncate(),
                    )
                    .child(
                        text(format_size(c.size))
                            .font(TextStyle::new(10.5, 500.0))
                            .color(pal.text_3)
                            .shrink(),
                    );

                let mut content = col()
                    .grow(1.0)
                    .shrink()
                    .gap(4.0)
                    .child(
                        text(c.title.clone())
                            .font(TextStyle::new(12.5, 600.0))
                            .color(if invalid { pal.text_2 } else { pal.text })
                            .truncate(),
                    )
                    .child(meta_row);

                if let Some(err) = &c.error {
                    content = content.child(
                        row()
                            .w_full()
                            .gap(6.0)
                            .items_start()
                            .child(icon(Icon::Warning, pal.danger_text, 14.0))
                            .child(
                                text(tf(lang, "upload.invalid", &[("err", err.as_str())]))
                                    .font(TextStyle::new(11.5, 450.0))
                                    .color(pal.danger_text)
                                    .grow(1.0)
                                    .shrink()
                                    .wrap(),
                            ),
                    );
                } else {
                    let new_label = t(lang, "upload.mode_new").to_string();
                    let mut targets = row().w_full().gap(6.0).flex_wrap().center_y().child(
                        segmented_option(new_label.clone(), c.target == UploadTarget::New, pal)
                            .key(format!("upload-new-{idx}"))
                            .label(new_label)
                            .on_press(move |s: &mut State, tx: &mut Tx| {
                                s.upload_set_target_new(idx, tx)
                            }),
                    );
                    if let Some(id) = c.project_id.filter(|&id| s.project_exists(id)) {
                        let id_s = id.to_string();
                        let update_label = tf(lang, "upload.mode_update", &[("id", id_s.as_str())]);
                        targets = targets.child(
                            segmented_option(
                                update_label.clone(),
                                c.target == UploadTarget::Update(id),
                                pal,
                            )
                            .key(format!("upload-update-{idx}"))
                            .label(update_label)
                            .on_press(
                                move |s: &mut State, tx: &mut Tx| {
                                    s.upload_set_target_update(idx, tx)
                                },
                            ),
                        );
                    }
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
                                .font(TextStyle::new(11.0, 450.0))
                                .color(pal.warning_text)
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
                            .font(TextStyle::new(11.0, 450.0))
                            .color(pal.warning_text)
                            .wrap(),
                        );
                    }
                }

                let card = row()
                    .key(format!("upload-candidate-{idx}"))
                    .w_full()
                    .gap(10.0)
                    .items_start()
                    .padding(10.0)
                    .radius(10.0)
                    .fill(pal.bg_soft)
                    .border(
                        if selected { 1.5 } else { 1.0 },
                        if selected { pal.accent } else { pal.border },
                    )
                    .child(check)
                    .child(content);
                list = list.child(card);
            }
            d = d.child(list);

            let back = button(t(lang, "upload.back_to_pick"), ButtonKind::Ghost, pal)
                .key("upload-back")
                .on_press(|s: &mut State, tx: &mut Tx| s.upload_back_to_pick(tx));

            let start_label = tf(lang, "upload.start", &[("n", sel_s.as_str())]);
            let mut start = button(start_label, ButtonKind::Primary, pal).key("upload-start");
            if selected_count > 0 {
                start = start.on_press(|s: &mut State, tx: &mut Tx| s.upload_start(tx));
            } else {
                start = start.opacity(0.5).disabled(true);
            }

            d = d.child(
                row()
                    .w_full()
                    .justify_end()
                    .gap(8.0)
                    .child(back)
                    .child(start),
            );
        }

        UploadPhase::Uploading => {
            if let Some((done, total, title)) = &up.progress {
                let done_s = done.to_string();
                let total_s = total.to_string();
                d = d.child(
                    text(tf(
                        lang,
                        "upload.uploading",
                        &[
                            ("done", done_s.as_str()),
                            ("total", total_s.as_str()),
                            ("title", title.as_str()),
                        ],
                    ))
                    .font(TextStyle::new(12.0, 500.0))
                    .color(pal.text_2)
                    .wrap(),
                );
                let ratio = if *total > 0 {
                    *done as f32 / *total as f32
                } else {
                    0.0
                };
                d = d.child(progress_bar(ratio, pal).w_full());
            } else {
                d = d.child(
                    text(t(lang, "upload.preparing").to_string())
                        .font(TextStyle::new(12.0, 500.0))
                        .color(pal.text_2),
                );
            }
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
            d = d.child(
                text(summary)
                    .font(TextStyle::new(13.0, 600.0))
                    .color(pal.text)
                    .wrap(),
            );
            if up.auth_failed {
                d = d.child(callout(
                    "upload-auth-error",
                    t(lang, "error.auth_expired").to_string(),
                    pal.danger_text,
                    pal.danger_soft,
                    pal,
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
                        r.error.clone().unwrap_or_default()
                    };
                    let detail_color = if success { pal.text_2 } else { pal.danger_text };
                    let item = row()
                        .key(format!("upload-result-{idx}"))
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .padding(8.0)
                        .radius(8.0)
                        .fill(pal.bg_soft)
                        .border(1.0, pal.border)
                        .child(icon(
                            if success { Icon::Check } else { Icon::Warning },
                            if success {
                                pal.success
                            } else {
                                pal.danger_text
                            },
                            15.0,
                        ))
                        .child(
                            col()
                                .grow(1.0)
                                .shrink()
                                .gap(2.0)
                                .child(
                                    text(r.title.clone())
                                        .font(TextStyle::new(12.0, 600.0))
                                        .color(pal.text)
                                        .truncate(),
                                )
                                .child(
                                    text(detail)
                                        .font(TextStyle::new(11.0, 450.0))
                                        .color(detail_color)
                                        .wrap(),
                                ),
                        );
                    list = list.child(item);
                }
                d = d.child(list);
            }

            d = d.child(
                row().w_full().justify_end().gap(8.0).child(
                    button(t(lang, "action.close"), ButtonKind::Primary, pal)
                        .key("upload-close")
                        .on_press(|s: &mut State, tx: &mut Tx| s.request_close_modal(tx)),
                ),
            );
        }
    }

    d
}
