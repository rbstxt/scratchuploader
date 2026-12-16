//! Main explorer: sidebar, pane header, selection bar, list column, detail pane and status bar.

use rune::{
    Align, Color, Cursor, El, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, text,
    text_input,
};
use rune_kit::{ScrollBar, ScrollBarStyle};

use crate::app::State;
use crate::i18n::{t, tf};
use crate::icons as ic;
use crate::model::{
    Badge, BulkAction, Lang, PROJECT_KINDS, Project, ProjectKind, format_iso_short, now_ms,
    relative_time,
};
use crate::theme::{
    BODY, DESCRIPTION, DISPLAY, FIELD_TEXT, HEADER_H, HEADLINE, ITEM_H, LIST_W, META, NAV_H,
    PANEL_INSET, Paint, SIDEBAR_W, STRONG, Tone, placeholder_hue, tone_colors,
};
use crate::view::widgets::{
    ButtonKind, button, button_enabled, checkbox, hairline, icon_button_ghost, panel, quiet_button,
    section_label, tone_tag,
};

fn scroll_style(p: Paint) -> ScrollBarStyle {
    ScrollBarStyle::scroll_view(p.k)
        .thumb(p.k.c.text_faint)
        .thumb_hover(p.k.c.text_muted)
        .width(4.0)
        .hover_width(6.0)
}

pub fn explorer_view(s: &State, p: Paint, lang: Lang) -> El {
    let vis = s.visible();
    let selected = s.selected_projects();
    let auth_issue = s.lists_auth_error || s.active_account().is_some_and(|a| a.needs_login);
    let now = now_ms();

    let sidebar = sidebar_view(s, p, lang);

    let mut inner = col()
        .key("panel-inner")
        .w_full()
        .h_full()
        .min_h(0.0)
        .clip_rounded(p.k.radius.xl)
        .child(pane_header(s, &vis, p, lang, !selected.is_empty()))
        .child(hairline(p, "header-rule").w_full());

    if let Some(banner) = banners(s, p, lang, auth_issue) {
        inner = inner.child(banner);
    }
    if !selected.is_empty() {
        inner = inner.child(selection_bar(s, selected.len(), p, lang));
    }

    inner = inner
        .child(
            row()
                .key("body-split")
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .w_full()
                .child(list_column(s, &vis, p, lang, auth_issue, now))
                .child(
                    el().key("split-rule")
                        .w(p.hair)
                        .h_full()
                        .fill(p.k.c.border_muted)
                        .a11y_hidden(),
                )
                .child(detail_pane(s, p, lang)),
        )
        .child(hairline(p, "status-rule").w_full())
        .child(status_bar(s, p, lang));

    row()
        .key("explorer")
        .w_full()
        .h_full()
        .min_h(0.0)
        .child(sidebar)
        .child(
            col()
                .key("content-wrap")
                .grow(1.0)
                .shrink()
                .h_full()
                .min_h(0.0)
                .min_w(0.0)
                .pt(PANEL_INSET)
                .pr(PANEL_INSET)
                .pb(PANEL_INSET)
                .pl(6.0)
                .child(
                    panel(p, "content-panel", inner)
                        .w_full()
                        .grow(1.0)
                        .min_h(0.0),
                ),
        )
}

// ---------------------------------------------------------------------- sidebar

fn initial_of(name: &str) -> String {
    match name.chars().next() {
        Some(c) => c.to_uppercase().collect::<String>(),
        None => "?".to_string(),
    }
}

fn tab_icon(kind: ProjectKind, color: Color) -> El {
    let glyph = match kind {
        ProjectKind::All => ic::FOLDER,
        ProjectKind::Shared => ic::GLOBE,
        ProjectKind::NotShared => ic::LOCK,
        ProjectKind::Trashed => ic::TRASH,
    };
    rune::icon(glyph, 16.0).color(color)
}

fn tab_label_key(kind: ProjectKind) -> &'static str {
    match kind {
        ProjectKind::All => "tabs.all",
        ProjectKind::Shared => "tabs.shared",
        ProjectKind::NotShared => "tabs.notshared",
        ProjectKind::Trashed => "tabs.trashed",
    }
}

fn sidebar_tab(s: &State, kind: ProjectKind, p: Paint, lang: Lang) -> El {
    let active = s.tab == kind;
    let count = s.tab_count(kind).to_string();
    let icon_color = if active {
        p.k.c.icon_accent
    } else {
        p.k.c.icon_muted
    };
    let text_color = if active { p.text() } else { p.muted() };
    let count_color = if active { p.muted() } else { p.faint() };
    let label = t(lang, tab_label_key(kind)).to_string();
    row()
        .key(format!("tab-{}", kind.list_segment()))
        .role("tab")
        .label(label.clone())
        .a11y_selected(active)
        .focusable(true)
        .focus_selected(active)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(NAV_H)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(if active {
            p.selection()
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(p.k.c.hover)
        .on_press(move |s: &mut State, tx: &mut Tx| s.set_tab(kind, tx))
        .child(tab_icon(kind, icon_color))
        .child(
            text(label)
                .font(p.row_title(active))
                .color(text_color)
                .grow(1.0)
                .shrink()
                .truncate(),
        )
        .child(text(count).font(p.tabular(p.k.ty.small)).color(count_color))
}

fn sidebar_link(
    p: Paint,
    key: &str,
    icon: El,
    label: String,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(NAV_H)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .hover_fill(p.k.c.hover)
        .on_press(press)
        .child(icon)
        .child(
            text(label)
                .font(p.k.ty.ui)
                .color(p.muted())
                .grow(1.0)
                .shrink()
                .truncate(),
        )
}

fn sidebar_view(s: &State, p: Paint, lang: Lang) -> El {
    let account = s.active_account();
    let (acct_name, acct_initial, needs_relogin) = match account {
        Some(a) => (
            a.meta.username.clone(),
            initial_of(&a.meta.username),
            a.needs_login,
        ),
        None => (
            t(lang, "error.no_accounts").to_string(),
            "?".to_string(),
            false,
        ),
    };

    let header = row()
        .key("sidebar-header")
        .w_full()
        .h(40.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .child(ic::brand_mark(22.0, p))
        .child(
            text("ScratchUploader")
                .font(TextStyle::new(13.0, 600.0).lh(20.0).tracking(-0.1))
                .color(p.text())
                .truncate(),
        );

    let avatar = el()
        .size(22.0, 22.0)
        .radius(11.0)
        .fill(p.k.c.layer_03)
        .border(p.hair, p.k.c.border_muted)
        .center()
        .child(
            text(acct_initial)
                .font(TextStyle::new(11.0, 600.0).lh(14.0))
                .color(p.text()),
        );

    let mut account_btn = row()
        .key("account-switcher")
        .role("button")
        .label(t(lang, "sidebar.accounts").to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(36.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(Color::TRANSPARENT)
        .hover_fill(p.k.c.hover)
        .on_press(|s: &mut State, tx: &mut Tx| s.open_accounts(tx))
        .child(avatar)
        .child(
            text(acct_name)
                .font(p.k.ty.ui)
                .color(p.text())
                .grow(1.0)
                .shrink()
                .truncate(),
        );
    if needs_relogin {
        account_btn = account_btn.child(rune::icon(ic::WARNING, 14.0).color(p.warning()));
    }
    account_btn = account_btn.child(rune::icon(ic::CHEVRON_DOWN, 14.0).color(p.muted()));

    let mut tabs = col().key("tabs").w_full().gap(2.0);
    for kind in PROJECT_KINDS {
        tabs = tabs.child(sidebar_tab(s, kind, p, lang));
    }

    let mut main = col()
        .key("sidebar-main")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pt(12.0)
        .pl(12.0)
        .pr(12.0)
        .pb(6.0)
        .gap(4.0)
        .child(header)
        .child(account_btn)
        .child(el().h(2.0))
        .child(tabs)
        .child(el().grow(1.0));

    if needs_relogin {
        let (fill, border, ink) = tone_colors(p, Tone::Danger);
        main = main.child(
            row()
                .key("relogin-active")
                .role("button")
                .label(t(lang, "account.relogin").to_string())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w_full()
                .h(32.0)
                .px(8.0)
                .gap(8.0)
                .center_y()
                .radius(p.k.radius.md)
                .fill(fill)
                .border(p.hair, border)
                .hover_fill(p.k.c.hover)
                .on_press(|s: &mut State, tx: &mut Tx| s.relogin_active(tx))
                .child(rune::icon(ic::WARNING, 15.0).color(ink))
                .child(
                    text(t(lang, "account.relogin"))
                        .font(TextStyle::new(12.5, 530.0).lh(16.0))
                        .color(ink)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                ),
        );
    }

    let footer = col()
        .key("sidebar-footer")
        .w_full()
        .pl(12.0)
        .pr(12.0)
        .pt(8.0)
        .pb(10.0)
        .gap(2.0)
        .child(sidebar_link(
            p,
            "nav-history",
            rune::icon(ic::HISTORY, 16.0).color(p.k.c.icon_muted),
            t(lang, "sidebar.history").to_string(),
            |s: &mut State, tx: &mut Tx| s.open_history(tx),
        ))
        .child(sidebar_link(
            p,
            "nav-settings",
            rune::icon(ic::SETTINGS, 16.0).color(p.k.c.icon_muted),
            t(lang, "sidebar.settings").to_string(),
            |s: &mut State, tx: &mut Tx| s.open_settings(tx),
        ));

    let mut sidebar = col()
        .key("sidebar")
        .role("navigation")
        .label("ScratchUploader")
        .w(SIDEBAR_W)
        .min_w(SIDEBAR_W)
        .h_full()
        .min_h(0.0);
    if p.top_inset > 0.0 {
        // Room for the macOS traffic lights; dragging here moves the window.
        sidebar = sidebar.child(
            el().key("titlebar-band")
                .w_full()
                .h(p.top_inset - 12.0)
                .window_drag()
                .a11y_hidden(),
        );
    }
    sidebar
        .child(main)
        .child(hairline(p, "sidebar-rule").w_full())
        .child(footer)
}

// ---------------------------------------------------------------------- header

fn search_access(s: &mut State) -> &mut TextEdit {
    &mut s.query
}

fn search_box(s: &State, p: Paint, lang: Lang) -> El {
    row()
        .key("search-box")
        .w(220.0)
        .h(30.0)
        .px(8.0)
        .gap(6.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(p.k.c.layer_02)
        .border(p.hair, p.k.c.border_muted)
        .child(rune::icon(ic::SEARCH, 14.0).color(p.faint()))
        .child(
            text_input(&s.query, FIELD_TEXT)
                .key("search-input")
                .label(t(lang, "toolbar.search_label"))
                .placeholder(t(lang, "toolbar.search_placeholder"), p.faint())
                .single_line()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .h(28.0)
                .py(5.0)
                .px(2.0)
                .color(p.text())
                .fill(Color::TRANSPARENT)
                .border(0.0, Color::TRANSPARENT)
                .focus_border(Color::TRANSPARENT)
                .on_edit(search_access)
                .on_input_change(|s: &mut State, tx: &mut Tx| {
                    if !s.selection.is_empty() || s.focused.is_some() || s.anchor.is_some() {
                        s.clear_selection(tx);
                    }
                }),
        )
}

fn pane_header(s: &State, vis: &[&Project], p: Paint, lang: Lang, has_selection: bool) -> El {
    let title = t(lang, tab_label_key(s.tab)).to_string();

    // The key button names what the list is sorted by; the arrow next to it shows and flips
    // the direction, so the two controls no longer read as one label plus a stray chevron.
    let sort_label = t(lang, s.sort.label_key()).to_string();
    let dir_label = tf(
        lang,
        "sort.dir_toggle",
        &[(
            "dir",
            t(lang, if s.sort_asc { "sort.asc" } else { "sort.desc" }),
        )],
    );

    let mut refresh = icon_button_ghost(
        p,
        "refresh-btn",
        ic::REFRESH,
        t(lang, "toolbar.refresh"),
        |s: &mut State, tx: &mut Tx| s.refresh(tx),
    );
    if s.lists_refreshing || s.lists_loading {
        refresh = refresh.opacity(0.55);
    }

    row()
        .key("pane-header")
        .window_drag()
        .w_full()
        .h(HEADER_H)
        .px(16.0)
        .gap(6.0)
        .center_y()
        .child(
            text(title)
                .key("pane-title")
                .role("heading")
                .level(1)
                .font(DISPLAY)
                .color(p.text())
                .shrink(),
        )
        .child(
            text(format!("{}", vis.len()))
                .font(p.tabular(DESCRIPTION))
                .color(p.muted())
                .shrink(),
        )
        .child(el().grow(1.0))
        .child(search_box(s, p, lang))
        .child(button(
            p,
            "sort-key",
            sort_label,
            ButtonKind::Ghost,
            Some(ic::SORT),
            |s: &mut State, tx: &mut Tx| s.cycle_sort(tx),
        ))
        .child(icon_button_ghost(
            p,
            "sort-dir",
            if s.sort_asc {
                ic::SORT_ASC
            } else {
                ic::SORT_DESC
            },
            &dir_label,
            |s: &mut State, tx: &mut Tx| s.toggle_sort_dir(tx),
        ))
        .child(refresh)
        .child(button_enabled(
            p,
            "export-btn",
            t(lang, "toolbar.export_zip"),
            ButtonKind::Secondary,
            Some(ic::ARCHIVE),
            has_selection && !s.op_busy(),
            |s: &mut State, tx: &mut Tx| s.export_selected_zip(tx),
        ))
        .child(button(
            p,
            "upload-btn",
            t(lang, "toolbar.upload"),
            ButtonKind::Primary,
            Some(ic::UPLOAD),
            |s: &mut State, tx: &mut Tx| s.start_upload_dialog(tx),
        ))
}

// ---------------------------------------------------------------------- banners

fn banners(s: &State, p: Paint, lang: Lang, auth_issue: bool) -> Option<El> {
    // With nothing cached to show, the list area explains the problem itself; a banner on top
    // would only repeat it.
    let list_empty = s.tab_projects().is_empty();
    if auth_issue && list_empty {
        None
    } else if auth_issue {
        let (fill, border, ink) = tone_colors(p, Tone::Danger);
        Some(
            row()
                .key("banner-auth")
                .role("status")
                .w_full()
                .h(34.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .fill(fill)
                .border(p.hair, border)
                .child(rune::icon(ic::WARNING, 15.0).color(ink))
                .child(
                    text(t(lang, "error.auth_expired"))
                        .font(TextStyle::new(12.0, 530.0).lh(16.0))
                        .color(ink)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(quiet_button(
                    p,
                    "banner-relogin",
                    t(lang, "account.relogin"),
                    |s: &mut State, tx: &mut Tx| s.relogin_active(tx),
                )),
        )
    } else if s.lists_offline {
        let (fill, border, ink) = tone_colors(p, Tone::Warning);
        Some(
            row()
                .key("banner-offline")
                .role("status")
                .w_full()
                .h(34.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .fill(fill)
                .border(p.hair, border)
                .child(rune::icon(ic::INFO, 15.0).color(ink))
                .child(
                    text(t(lang, "status.offline"))
                        .font(TextStyle::new(12.0, 530.0).lh(16.0))
                        .color(ink)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(quiet_button(
                    p,
                    "banner-retry",
                    t(lang, "action.retry"),
                    |s: &mut State, tx: &mut Tx| s.refresh(tx),
                )),
        )
    } else if let Some(err) = s.lists_error.as_ref().filter(|_| !list_empty) {
        let (fill, border, ink) = tone_colors(p, Tone::Warning);
        Some(
            row()
                .key("banner-error")
                .role("status")
                .w_full()
                .h(34.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .fill(fill)
                .border(p.hair, border)
                .child(rune::icon(ic::WARNING, 15.0).color(ink))
                .child(
                    text(err.clone())
                        .font(TextStyle::new(12.0, 530.0).lh(16.0))
                        .color(ink)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                )
                .child(quiet_button(
                    p,
                    "banner-retry",
                    t(lang, "action.retry"),
                    |s: &mut State, tx: &mut Tx| s.refresh(tx),
                )),
        )
    } else {
        None
    }
}

// ---------------------------------------------------------------------- selection bar

fn selection_bar(s: &State, count: usize, p: Paint, lang: Lang) -> El {
    let n = count.to_string();
    let mut actions = row().gap(4.0).center_y();
    if s.tab == ProjectKind::Trashed {
        actions = actions
            .child(button(
                p,
                "bulk-restore",
                t(lang, "bulk.restore"),
                ButtonKind::Secondary,
                Some(ic::RESTORE),
                |s: &mut State, tx: &mut Tx| s.request_bulk(BulkAction::Restore, tx),
            ))
            .child(button(
                p,
                "bulk-delete",
                t(lang, "bulk.delete"),
                ButtonKind::DangerGhost,
                Some(ic::TRASH),
                |s: &mut State, tx: &mut Tx| s.request_bulk(BulkAction::DeleteForever, tx),
            ));
    } else {
        actions = actions
            .child(button(
                p,
                "bulk-share",
                t(lang, "bulk.share"),
                ButtonKind::Ghost,
                Some(ic::GLOBE),
                |s: &mut State, tx: &mut Tx| s.request_bulk(BulkAction::Share, tx),
            ))
            .child(button(
                p,
                "bulk-unshare",
                t(lang, "bulk.unshare"),
                ButtonKind::Ghost,
                Some(ic::LOCK),
                |s: &mut State, tx: &mut Tx| s.request_bulk(BulkAction::Unshare, tx),
            ))
            .child(button(
                p,
                "bulk-trash",
                t(lang, "bulk.trash"),
                ButtonKind::Ghost,
                Some(ic::TRASH),
                |s: &mut State, tx: &mut Tx| s.request_bulk(BulkAction::Trash, tx),
            ));
    }

    col()
        .key("selection-bar-wrap")
        .w_full()
        .shrink()
        .child(
            row()
                .key("selection-bar")
                .w_full()
                .h(40.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .child(
                    text(tf(lang, "selection.count", &[("n", n.as_str())]))
                        .font(STRONG)
                        .color(p.accent()),
                )
                .child(quiet_button(
                    p,
                    "selection-clear",
                    t(lang, "selection.clear"),
                    |s: &mut State, tx: &mut Tx| s.clear_selection(tx),
                ))
                .child(el().grow(1.0))
                .child(actions),
        )
        .child(hairline(p, "selection-rule").w_full())
}

// ---------------------------------------------------------------------- list column

fn badge_tone(b: Badge) -> Tone {
    match b {
        Badge::Shared => Tone::Success,
        Badge::Unshared => Tone::Neutral,
        Badge::Trash => Tone::Danger,
    }
}

/// Low-chroma gradient pair for a project's placeholder art, dark/light aware.
fn placeholder_gradient(id: u64, p: Paint) -> (Color, Color, Color) {
    let hue = placeholder_hue(id);
    let jitter = (id % 5) as f32 * 0.018;
    if p.dark {
        let l1 = 0.33 + jitter;
        let l2 = 0.25 + jitter * 0.5;
        let c1 = rune::oklch(l1, 0.045, hue);
        let c2 = rune::oklch(l2, 0.05, hue + 24.0);
        (c1, c2, p.k.c.text_base.alpha(0.42))
    } else {
        let l1 = 0.905 - jitter * 0.4;
        let l2 = 0.84 - jitter * 0.4;
        let c1 = rune::oklch(l1, 0.024, hue);
        let c2 = rune::oklch(l2, 0.03, hue + 24.0);
        (c1, c2, p.k.c.text_base.alpha(0.38))
    }
}

fn list_thumbnail(s: &State, project: &Project, p: Paint) -> El {
    let id = project.id;
    if let Some(px) = s.thumbs.get(&id) {
        el().key(format!("thumb-{id}"))
            .size(48.0, 36.0)
            .radius(p.k.radius.sm)
            .fill(p.k.c.layer_02)
            .pixels_fit(px, SurfaceFit::Fill)
    } else {
        let (c1, c2, glyph) = placeholder_gradient(id, p);
        el().key(format!("thumb-{id}"))
            .size(48.0, 36.0)
            .radius(p.k.radius.sm)
            .linear_gradient(2.2, [(0.0, c1), (1.0, c2)])
            .border(p.hair, p.k.c.border_muted)
            .center()
            .child(rune::icon(ic::FOLDER, 14.0).color(glyph))
    }
}

fn project_row(
    s: &State,
    project: &Project,
    p: Paint,
    lang: Lang,
    selected_for_bulk: bool,
    is_focused: bool,
    now: i64,
) -> El {
    let id = project.id;
    let active = selected_for_bulk || is_focused;
    let badge = Badge::of(project, s.tab);
    let badge_label = t(lang, badge.label_key()).to_string();
    let time_label = project
        .modified_at
        .as_deref()
        .map(|iso| relative_time(iso, now, lang))
        .map(|label| match label.split_once(' ') {
            // Older items show only the date in the list; the detail pane has the time.
            Some((date, _)) if date.len() == 10 && date.as_bytes()[4] == b'-' => date.to_string(),
            _ => label,
        })
        .unwrap_or_else(|| "—".to_string());

    let fill = if selected_for_bulk {
        p.selection()
    } else if is_focused {
        p.k.c.layer_02
    } else {
        Color::TRANSPARENT
    };

    row()
        .key(format!("project-{id}"))
        .role("listitem")
        .label(project.title.clone())
        .a11y_selected(active)
        .w_full()
        .min_h(ITEM_H)
        .px(8.0)
        .py(6.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(fill)
        .hover_fill(p.k.c.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut Tx| s.click_project(id, tx))
        .child(checkbox(
            p,
            &format!("check-{id}"),
            selected_for_bulk,
            false,
            &project.title,
            move |s: &mut State, tx: &mut Tx| s.toggle_project(id, tx),
        ))
        .child(list_thumbnail(s, project, p))
        .child(
            col()
                .key("row-text")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(
                    row()
                        .w_full()
                        .gap(8.0)
                        .center_y()
                        .child(
                            text(project.title.clone())
                                .font(p.row_title(active))
                                .color(p.text())
                                .grow(1.0)
                                .shrink()
                                .truncate(),
                        )
                        .child(
                            text(time_label)
                                .font(p.tabular(META))
                                .color(p.faint())
                                .shrink(),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(tone_tag(p, "badge", badge_label, badge_tone(badge)))
                        .child(
                            text(format!("#{}", id))
                                .font(p.tabular(META))
                                .color(p.faint())
                                .shrink(),
                        ),
                ),
        )
}

fn empty_tab_message(tab: ProjectKind) -> &'static str {
    match tab {
        ProjectKind::All => "empty.all",
        ProjectKind::Shared => "empty.shared",
        ProjectKind::NotShared => "empty.notshared",
        ProjectKind::Trashed => "empty.trashed",
    }
}

/// Start each Japanese sentence on its own line, so a two-sentence message breaks at the
/// sentence end instead of in the middle of a word like ログイン. Other text is unchanged.
fn sentence_lines(message: &str) -> String {
    message.trim().replace("。", "。\n").trim_end().to_string()
}

fn state_callout(
    p: Paint,
    key: &str,
    message: String,
    tone: Tone,
    action_key: &str,
    action_label: &str,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let (fill, border, ink) = tone_colors(p, tone);
    col().key(key).w_full().px(16.0).pt(16.0).child(
        col()
            .w_full()
            .padding(14.0)
            .gap(10.0)
            .radius(p.k.radius.lg)
            .fill(fill)
            .border(p.hair, border)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .items_start()
                    .child(rune::icon(ic::WARNING, 16.0).color(ink))
                    .child(
                        text(sentence_lines(&message))
                            .font(TextStyle::new(13.0, 440.0).lh(20.0))
                            .color(ink)
                            .grow(1.0)
                            .shrink()
                            .min_w(0.0)
                            .wrap(),
                    ),
            )
            .child(row().w_full().justify_end().child(button(
                p,
                action_key,
                action_label,
                ButtonKind::Secondary,
                None,
                press,
            ))),
    )
}

fn empty_list(s: &State, p: Paint, lang: Lang, auth_issue: bool) -> El {
    if s.lists_loading && s.tab_projects().is_empty() {
        col()
            .key("grid-loading")
            .w_full()
            .padding(24.0)
            .gap(8.0)
            .center()
            .child(rune::icon(ic::REFRESH, 22.0).color(p.faint()))
            .child(
                text(t(lang, "status.loading"))
                    .font(DESCRIPTION)
                    .color(p.muted())
                    .wrap(),
            )
    } else if auth_issue && s.tab_projects().is_empty() {
        state_callout(
            p,
            "grid-auth-error",
            t(lang, "error.auth_expired").to_string(),
            Tone::Danger,
            "grid-relogin",
            t(lang, "account.relogin"),
            |s: &mut State, tx: &mut Tx| s.relogin_active(tx),
        )
    } else if s.lists_error.is_some() && s.tab_projects().is_empty() {
        let err = s
            .lists_error
            .clone()
            .unwrap_or_else(|| t(lang, "error.load").to_string());
        state_callout(
            p,
            "grid-error",
            err,
            Tone::Danger,
            "grid-retry",
            t(lang, "action.retry"),
            |s: &mut State, tx: &mut Tx| s.refresh(tx),
        )
    } else if !s.query.text.trim().is_empty() {
        let q = s.query.text.trim().to_string();
        col()
            .key("grid-search-empty")
            .w_full()
            .padding(24.0)
            .gap(10.0)
            .center()
            .child(rune::icon(ic::SEARCH, 24.0).color(p.faint()))
            .child(
                text(tf(lang, "empty.search", &[("q", q.as_str())]))
                    .font(TextStyle::new(13.0, 440.0).lh(20.0))
                    .color(p.muted())
                    .max_w(320.0)
                    .wrap()
                    .align(Align::Center),
            )
            .child(button(
                p,
                "grid-search-clear",
                t(lang, "action.clear_search"),
                ButtonKind::Ghost,
                None,
                |s: &mut State, tx: &mut Tx| {
                    s.query.replace_text("");
                    tx.instant();
                },
            ))
    } else {
        col()
            .key("grid-empty")
            .w_full()
            .padding(24.0)
            .gap(10.0)
            .center()
            .child(rune::icon(ic::FOLDER, 24.0).color(p.faint()))
            .child(
                text(sentence_lines(t(lang, empty_tab_message(s.tab))))
                    .font(TextStyle::new(13.0, 440.0).lh(20.0))
                    .color(p.muted())
                    .max_w(320.0)
                    .wrap()
                    .align(Align::Center),
            )
    }
}

fn list_column(
    s: &State,
    vis: &[&Project],
    p: Paint,
    lang: Lang,
    auth_issue: bool,
    now: i64,
) -> El {
    let all_selected = !vis.is_empty() && vis.iter().all(|p| s.selection.contains(&p.id));
    let some_selected = !all_selected && vis.iter().any(|p| s.selection.contains(&p.id));

    let content = if vis.is_empty() {
        empty_list(s, p, lang, auth_issue)
    } else {
        let mut rows = col()
            .key("project-list")
            .role("list")
            .w_full()
            .gap(2.0)
            .px(10.0)
            .pb(16.0)
            .pt(4.0);
        for project in vis.iter().copied() {
            let selected = s.selection.contains(&project.id);
            let focused = s.focused == Some(project.id);
            rows = rows.child(project_row(s, project, p, lang, selected, focused, now));
        }
        rows
    };

    let has_projects = !vis.is_empty();
    let column = col().key("list-column").w(LIST_W).h_full().min_h(0.0);
    let column = if !has_projects {
        column
    } else {
        column.child(
            row()
                .key("list-toolbar")
                .w_full()
                .h(36.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .child(checkbox(
                    p,
                    "select-all",
                    all_selected,
                    some_selected,
                    t(lang, "selection.select_all"),
                    |s: &mut State, tx: &mut Tx| s.toggle_select_all(tx),
                ))
                .child(
                    text(t(lang, "selection.select_all"))
                        .key("select-all-label")
                        .font(DESCRIPTION)
                        .color(p.muted()),
                )
                .child(el().grow(1.0))
                .child(
                    text(format!("{} / {}", vis.len(), s.tab_count(s.tab)))
                        .font(p.tabular(META))
                        .color(p.faint()),
                ),
        )
    };
    column.child(
        col()
            .key("list-scroll")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .scroll(ScrollSpec::default())
            .child(content)
            .scroll_bar_styled(scroll_style(p)),
    )
}

// ---------------------------------------------------------------------- detail pane

fn format_number(n: u64) -> String {
    if n < 1_000 {
        n.to_string()
    } else if n < 1_000_000 {
        let v = n as f64 / 1_000.0;
        if v >= 10.0 {
            format!("{v:.0}k")
        } else {
            format!("{v:.1}k")
        }
    } else {
        let v = n as f64 / 1_000_000.0;
        if v >= 10.0 {
            format!("{v:.0}M")
        } else {
            format!("{v:.1}M")
        }
    }
}

fn fact_row(p: Paint, label: &str, value: &str, tabular: bool) -> El {
    let value_style = if tabular {
        p.tabular(p.k.ty.ui)
    } else {
        p.k.ty.ui
    };
    row()
        .w_full()
        .py(7.0)
        .gap(12.0)
        .items_start()
        .child(
            text(label.to_string())
                .font(DESCRIPTION)
                .color(p.muted())
                .w(112.0),
        )
        .child(
            text(value.to_string())
                .font(value_style)
                .color(p.text())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .wrap(),
        )
}

fn stat_col(p: Paint, value: String, label: String) -> El {
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .gap(2.0)
        .child(
            text(value)
                .font(p.tabular(TextStyle::new(16.0, 600.0).lh(20.0)))
                .color(p.text()),
        )
        .child(text(label).font(META).color(p.muted()).truncate())
}

fn detail_placeholder(id: u64, p: Paint) -> El {
    let (c1, c2, glyph) = placeholder_gradient(id, p);
    el().key("detail-thumb")
        .w_full()
        .h(176.0)
        .radius(p.k.radius.lg)
        .linear_gradient(2.2, [(0.0, c1), (1.0, c2)])
        .border(p.hair, p.k.c.border_muted)
        .center()
        .child(rune::icon(ic::FOLDER, 26.0).color(glyph))
}

fn detail_pane(s: &State, p: Paint, lang: Lang) -> El {
    let mut pane = col()
        .key("detail-pane")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0);

    if let Some(project) = s.focused_project() {
        let id = project.id;
        let badge = Badge::of(project, s.tab);
        let badge_label = t(lang, badge.label_key()).to_string();

        let hero = if let Some(px) = s.thumbs.get(&id) {
            el().key("detail-thumb")
                .w_full()
                .h(176.0)
                .radius(p.k.radius.lg)
                .fill(p.k.c.layer_02)
                .border(p.hair, p.k.c.border_muted)
                .pixels_fit(px, SurfaceFit::Fit)
        } else {
            detail_placeholder(id, p)
        };

        let mut meta = row()
            .w_full()
            .gap(6.0)
            .center_y()
            .child(tone_tag(
                p,
                "detail-badge",
                badge_label.clone(),
                badge_tone(badge),
            ))
            .child(
                text(format!("#{}", id))
                    .font(p.tabular(META))
                    .color(p.faint())
                    .shrink(),
            );
        if !project.author.trim().is_empty() {
            meta = meta
                .child(text("·").font(DESCRIPTION).color(p.faint()).shrink())
                .child(
                    text(project.author.trim().to_string())
                        .font(DESCRIPTION)
                        .color(p.muted())
                        .shrink()
                        .truncate(),
                );
        }

        let desc_text = {
            let trimmed = project.description.trim();
            if trimmed.is_empty() {
                text(t(lang, "detail.no_description").to_string())
                    .font(BODY)
                    .color(p.faint())
                    .wrap()
            } else {
                text(trimmed.to_string()).font(BODY).color(p.text()).wrap()
            }
        };

        let mut fact_items: Vec<(String, String, bool)> = vec![(
            t(lang, "detail.status").to_string(),
            t(lang, badge.label_key()).to_string(),
            false,
        )];
        if !project.author.trim().is_empty() {
            fact_items.push((
                t(lang, "detail.author").to_string(),
                project.author.trim().to_string(),
                false,
            ));
        }
        fact_items.push((t(lang, "detail.id").to_string(), format!("#{}", id), true));
        let date_or_dash =
            |v: Option<&str>| v.map(format_iso_short).unwrap_or_else(|| "—".to_string());
        fact_items.push((
            t(lang, "detail.created").to_string(),
            date_or_dash(project.created_at.as_deref()),
            false,
        ));
        fact_items.push((
            t(lang, "detail.modified").to_string(),
            date_or_dash(project.modified_at.as_deref()),
            false,
        ));
        fact_items.push((
            t(lang, "detail.shared_at").to_string(),
            date_or_dash(project.shared_at.as_deref()),
            false,
        ));

        let mut facts = col()
            .key("detail-facts")
            .w_full()
            .gap(0.0)
            .child(hairline(p, "detail-fact-top"));
        for (i, (label, value, tabular)) in fact_items.iter().enumerate() {
            facts = facts
                .child(fact_row(p, label, value, *tabular))
                .child(hairline(p, &format!("detail-fact-rule-{i}")));
        }

        let stats = col()
            .key("detail-stats")
            .w_full()
            .gap(0.0)
            .child(
                row()
                    .w_full()
                    .py(10.0)
                    .gap(0.0)
                    .child(stat_col(
                        p,
                        format_number(project.view_count),
                        t(lang, "detail.views").to_string(),
                    ))
                    .child(stat_col(
                        p,
                        format_number(project.love_count),
                        t(lang, "detail.loves").to_string(),
                    ))
                    .child(stat_col(
                        p,
                        format_number(project.favorite_count),
                        t(lang, "detail.favorites").to_string(),
                    ))
                    .child(stat_col(
                        p,
                        format_number(project.remix_count),
                        t(lang, "detail.remixes").to_string(),
                    )),
            )
            .child(hairline(p, "detail-stats-rule"));

        let body = col()
            .key("detail-body")
            .w_full()
            .pl(24.0)
            .pr(16.0)
            .pt(14.0)
            .pb(12.0)
            .gap(12.0)
            .child(hero)
            .child(
                text(project.title.clone())
                    .key("detail-title")
                    .role("heading")
                    .level(2)
                    .font(HEADLINE)
                    .color(p.text())
                    .wrap(),
            )
            .child(meta)
            .child(
                col()
                    .w_full()
                    .gap(4.0)
                    .child(section_label(
                        p,
                        "detail-desc-label",
                        t(lang, "detail.description"),
                    ))
                    .child(desc_text),
            )
            .child(facts)
            .child(stats);

        let footer = col()
            .key("detail-footer")
            .w_full()
            .shrink()
            .px(16.0)
            .py(12.0)
            .gap(8.0)
            .child(
                row().w_full().child(
                    button(
                        p,
                        "detail-download",
                        t(lang, "detail.download"),
                        ButtonKind::Secondary,
                        Some(ic::DOWNLOAD),
                        move |s: &mut State, tx: &mut Tx| s.download_single(id, tx),
                    )
                    .grow(1.0),
                ),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        button(
                            p,
                            "detail-open-scratch",
                            t(lang, "detail.open_scratch"),
                            ButtonKind::Secondary,
                            Some(ic::EXTERNAL),
                            move |s: &mut State, tx: &mut Tx| s.open_in_scratch(id, tx),
                        )
                        .grow(1.0)
                        .w(0.0),
                    )
                    .child(
                        button(
                            p,
                            "detail-edit",
                            t(lang, "detail.edit"),
                            ButtonKind::Secondary,
                            Some(ic::PENCIL),
                            move |s: &mut State, tx: &mut Tx| s.open_edit_modal(id, tx),
                        )
                        .grow(1.0)
                        .w(0.0),
                    ),
            );

        pane = pane
            .child(
                col()
                    .key("detail-scroll")
                    .grow(1.0)
                    .shrink()
                    .min_h(0.0)
                    .min_w(0.0)
                    .w_full()
                    .scroll(ScrollSpec::default())
                    .child(body)
                    .scroll_bar_styled(scroll_style(p)),
            )
            .child(hairline(p, "detail-footer-rule").w_full())
            .child(footer);
    } else if s.visible().is_empty() {
        // Nothing in the list to pick: the list side already explains why, so stay blank.
        pane = pane.child(el().key("detail-empty").grow(1.0));
    } else {
        let (c1, c2) = (p.k.c.layer_03, p.k.c.layer_01);
        pane = pane.child(
            col()
                .key("detail-empty")
                .grow(1.0)
                .shrink()
                .min_h(0.0)
                .w_full()
                .center()
                .gap(10.0)
                .padding(24.0)
                .child(
                    el().size(44.0, 44.0)
                        .radius(p.k.radius.xl)
                        .linear_gradient(2.0, [(0.0, c1), (1.0, c2)])
                        .border(p.hair, p.k.c.border_muted)
                        .center()
                        .child(rune::icon(ic::FOLDER, 18.0).color(p.muted())),
                )
                .child(
                    text(t(lang, "detail.select_hint"))
                        .font(TextStyle::new(13.0, 440.0).lh(20.0))
                        .color(p.muted())
                        .max_w(240.0)
                        .wrap()
                        .align(Align::Center),
                ),
        );
    }

    pane
}

// ---------------------------------------------------------------------- status bar

fn status_bar(s: &State, p: Paint, lang: Lang) -> El {
    let (left_text, left_color) = if let Some(op) = s.op_text(lang) {
        (op, p.accent())
    } else {
        (s.status_text(lang).unwrap_or_default(), p.faint())
    };

    row()
        .key("status-bar")
        .w_full()
        .shrink()
        .h(28.0)
        .px(16.0)
        .gap(8.0)
        .center_y()
        .child(
            text(left_text)
                .font(META)
                .color(left_color)
                .grow(1.0)
                .shrink()
                .truncate(),
        )
        .child(
            text(t(lang, "status.keys_hint"))
                .font(META)
                .color(p.faint())
                .shrink()
                .truncate(),
        )
}
