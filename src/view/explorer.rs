//! Main explorer: sidebar, pane header, list toolbar, selection bar, project grid or list,
//! detail inspector and status bar.

use rune::{
    Align, Color, Cursor, El, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, text,
    text_input,
};
use rune_kit::{ScrollBar, ScrollBarStyle};

use crate::app::{GRID_CARD_MIN, GRID_GAP, GRID_PAD, State};
use crate::i18n::{t, tf};
use crate::icons as ic;
use crate::model::{
    Badge, BulkAction, Lang, PROJECT_KINDS, Project, ProjectKind, SORT_KEYS, SortKey, ViewMode,
    format_iso_short, now_ms, relative_time,
};
use crate::theme::{
    BODY, DESCRIPTION, DISPLAY, FIELD_TEXT, HEADER_H, INSPECTOR_W, META, NAV_H, PANEL_INSET, Paint,
    SECTION, SIDEBAR_W, STRONG, Tone, placeholder_hue, tone_colors,
};
use crate::view::widgets::{
    ButtonKind, button, checkbox, hairline, icon_button_ghost, panel, quiet_button, section_label,
    tone_tag,
};

/// Height of the row above the list with search, sort and view controls.
const TOOLBAR_H: f32 = 48.0;
/// Height of a row in the list view.
const LIST_ROW_H: f32 = 44.0;
/// Below this list width the list view drops its ID and view-count columns.
const LIST_NARROW_W: f32 = 620.0;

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
        .child(pane_header(s, &vis, p, lang))
        .child(hairline(p, "header-rule").w_full());

    // Where the in-app sort menu drops down from: just under the list toolbar.
    let mut toolbar_top = HEADER_H + p.hair;
    if let Some(banner) = banners(s, p, lang, auth_issue) {
        inner = inner.child(banner);
        toolbar_top += 34.0;
    }
    inner = inner
        .child(list_toolbar(s, &vis, p, lang))
        .child(hairline(p, "toolbar-rule").w_full());
    if !selected.is_empty() {
        inner = inner.child(selection_bar(s, selected.len(), p, lang));
    }

    let mut body = row()
        .key("body-split")
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .w_full()
        .child(list_area(s, &vis, p, lang, auth_issue, now));
    if let Some(project) = s.focused_project() {
        body = body
            .child(
                el().key("split-rule")
                    .w(p.hair)
                    .h_full()
                    .fill(p.k.c.border_muted)
                    .a11y_hidden(),
            )
            .child(detail_pane(s, project, p, lang));
    }

    inner = inner
        .child(body)
        .child(hairline(p, "status-rule").w_full())
        .child(status_bar(s, p, lang));

    if s.sort_menu_open {
        inner = inner
            .child(
                el().key("sort-menu-dismiss")
                    .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                    .on_press(|s: &mut State, tx: &mut Tx| s.close_sort_menu(tx))
                    .a11y_hidden(),
            )
            .child(sort_menu_panel(s, p, lang, toolbar_top + TOOLBAR_H - 4.0));
    }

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
                .pl(2.0)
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

fn account_switcher(s: &State, p: Paint, lang: Lang) -> El {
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

    let avatar = el()
        .size(24.0, 24.0)
        .radius(12.0)
        .fill(p.k.c.layer_03)
        .border(p.hair, p.k.c.border_muted)
        .center()
        .child(
            text(acct_initial)
                .font(TextStyle::new(11.0, 600.0).lh(14.0))
                .color(p.text()),
        );

    let mut btn = row()
        .key("account-switcher")
        .role("button")
        .label(t(lang, "sidebar.accounts").to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(40.0)
        .px(8.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.md)
        .hover_fill(p.k.c.hover)
        .on_press(|s: &mut State, tx: &mut Tx| s.open_accounts(tx))
        .child(avatar)
        .child(
            text(acct_name)
                .font(STRONG)
                .color(p.text())
                .grow(1.0)
                .shrink()
                .truncate(),
        );
    if needs_relogin {
        btn = btn.child(rune::icon(ic::WARNING, 14.0).color(p.warning()));
    }
    btn.child(rune::icon(ic::SELECTOR, 16.0).color(p.muted()))
}

fn sidebar_view(s: &State, p: Paint, lang: Lang) -> El {
    let needs_relogin = s.active_account().is_some_and(|a| a.needs_login);

    let mut tabs = col().key("tabs").role("tablist").w_full().gap(2.0);
    for kind in PROJECT_KINDS {
        tabs = tabs.child(sidebar_tab(s, kind, p, lang));
    }

    // The first tab lines up with the top of the content panel, or sits under the traffic
    // lights where the window draws them over the content.
    let top = if p.top_inset > 0.0 { 2.0 } else { PANEL_INSET };
    let mut main = col()
        .key("sidebar-main")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .pt(top)
        .pl(10.0)
        .pr(10.0)
        .pb(6.0)
        .gap(4.0)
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
        .pl(10.0)
        .pr(10.0)
        .pt(6.0)
        .pb(PANEL_INSET)
        .gap(2.0)
        .child(sidebar_link(
            p,
            "nav-from-url",
            rune::icon(ic::DOWNLOAD, 16.0).color(p.k.c.icon_muted),
            t(lang, "sidebar.from_url").to_string(),
            |s: &mut State, tx: &mut Tx| s.open_from_url(tx),
        ))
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
        ))
        .child(el().h(6.0))
        .child(hairline(p, "sidebar-account-rule").w_full())
        .child(el().h(6.0))
        .child(account_switcher(s, p, lang));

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
                .h(p.top_inset)
                .window_drag()
                .a11y_hidden(),
        );
    }
    sidebar.child(main).child(footer)
}

// ---------------------------------------------------------------------- header

fn search_access(s: &mut State) -> &mut TextEdit {
    &mut s.query
}

fn search_box(s: &State, p: Paint, lang: Lang) -> El {
    let mut b = row()
        .key("search-box")
        .w(360.0)
        .shrink()
        .min_w(160.0)
        .h(32.0)
        .pl(10.0)
        .pr(4.0)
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
                .h(30.0)
                .py(6.0)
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
        );
    if !s.query.text.is_empty() {
        b = b.child(
            row()
                .key("search-clear")
                .role("button")
                .label(t(lang, "action.clear_search"))
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .size(24.0, 24.0)
                .radius(p.k.radius.sm)
                .center()
                .hover_fill(p.k.c.hover)
                .on_press(|s: &mut State, tx: &mut Tx| {
                    s.query.replace_text("");
                    tx.instant();
                })
                .child(rune::icon(ic::CLOSE, 12.0).color(p.muted())),
        );
    }
    b
}

fn pane_header(s: &State, vis: &[&Project], p: Paint, lang: Lang) -> El {
    let title = t(lang, tab_label_key(s.tab)).to_string();
    let total = s.tab_count(s.tab);
    let count = if s.query.text.trim().is_empty() {
        total.to_string()
    } else {
        format!("{} / {}", vis.len(), total)
    };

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
        .gap(8.0)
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
            text(count)
                .key("pane-count")
                .font(p.tabular(DESCRIPTION))
                .color(p.muted())
                .shrink(),
        )
        .child(el().grow(1.0))
        .child(refresh)
        .child(button(
            p,
            "upload-btn",
            t(lang, "toolbar.upload"),
            ButtonKind::Primary,
            Some(ic::UPLOAD),
            |s: &mut State, tx: &mut Tx| s.start_upload_dialog(tx),
        ))
}

// ---------------------------------------------------------------------- list toolbar

/// The sort dropdown's button: what the list is sorted by and which way, in words.
fn sort_button(s: &State, p: Paint, lang: Lang) -> El {
    let key_label = t(lang, s.sort.label_key()).to_string();
    let dir_label = t(lang, s.sort.dir_label_key(s.sort_asc)).to_string();
    let a11y = tf(
        lang,
        "toolbar.sort_label",
        &[("key", key_label.as_str()), ("dir", dir_label.as_str())],
    );
    row()
        .key("sort-menu-btn")
        .role("button")
        .label(a11y)
        .expanded(s.sort_menu_open)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(32.0)
        .pl(10.0)
        .pr(6.0)
        .gap(6.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(if s.sort_menu_open {
            p.selection()
        } else {
            Color::TRANSPARENT
        })
        .border(p.hair, p.k.c.border_muted)
        .hover_fill(p.k.c.hover)
        .on_press(|s: &mut State, tx: &mut Tx| s.open_sort_menu(tx))
        .child(rune::icon(ic::SORT, 14.0).color(p.muted()))
        .child(text(key_label).font(STRONG).color(p.text()))
        .child(text(dir_label).font(DESCRIPTION).color(p.muted()))
        .child(rune::icon(ic::SELECTOR, 16.0).color(p.muted()))
}

fn view_choice(p: Paint, lang: Lang, mode: ViewMode, active: bool) -> El {
    let (key, glyph, label) = match mode {
        ViewMode::Grid => ("view-grid", ic::GRID, t(lang, "view.grid")),
        ViewMode::List => ("view-list", ic::LIST, t(lang, "view.list")),
    };
    row()
        .key(key)
        .role("radio")
        .label(label)
        .a11y_selected(active)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(30.0, 26.0)
        .radius(p.k.radius.sm)
        .center()
        .fill(if active {
            p.k.c.layer_04
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(p.k.c.hover)
        .on_press(move |s: &mut State, tx: &mut Tx| s.set_view(mode, tx))
        .child(rune::icon(glyph, 15.0).color(if active { p.text() } else { p.muted() }))
}

fn view_toggle(s: &State, p: Paint, lang: Lang) -> El {
    let view = s.settings.view;
    row()
        .key("view-toggle")
        .role("radiogroup")
        .h(32.0)
        .px(2.0)
        .gap(2.0)
        .center_y()
        .radius(p.k.radius.md)
        .border(p.hair, p.k.c.border_muted)
        .child(view_choice(p, lang, ViewMode::Grid, view == ViewMode::Grid))
        .child(view_choice(p, lang, ViewMode::List, view == ViewMode::List))
}

fn list_toolbar(s: &State, vis: &[&Project], p: Paint, lang: Lang) -> El {
    let mut bar = row()
        .key("list-toolbar")
        .w_full()
        .h(TOOLBAR_H)
        .px(16.0)
        .gap(10.0)
        .center_y();
    if !vis.is_empty() {
        let all_selected = vis.iter().all(|p| s.selection.contains(&p.id));
        let some_selected = !all_selected && vis.iter().any(|p| s.selection.contains(&p.id));
        bar = bar.child(checkbox(
            p,
            "select-all",
            all_selected,
            some_selected,
            t(lang, "selection.select_all"),
            |s: &mut State, tx: &mut Tx| s.toggle_select_all(tx),
        ));
    }
    bar.child(search_box(s, p, lang))
        .child(el().grow(1.0))
        .child(sort_button(s, p, lang))
        .child(view_toggle(s, p, lang))
}

/// The app's own sort menu, for platforms without native pop-up menus.
fn sort_menu_panel(s: &State, p: Paint, lang: Lang, top: f32) -> El {
    let item = |key: String, label: String, checked: bool, id: String| -> El {
        row()
            .key(key)
            .role("menuitemradio")
            .label(label.clone())
            .a11y_selected(checked)
            .focusable(true)
            .press_on_return()
            .cursor(Cursor::Pointer)
            .w_full()
            .h(30.0)
            .px(8.0)
            .gap(8.0)
            .center_y()
            .radius(p.k.radius.sm)
            .hover_fill(p.k.c.hover)
            .on_press(move |s: &mut State, tx: &mut Tx| s.pick_sort(&id, tx))
            .child(
                el().size(14.0, 14.0)
                    .center()
                    .child(rune::icon(ic::CHECK, 14.0).color(if checked {
                        p.text()
                    } else {
                        Color::TRANSPARENT
                    })),
            )
            .child(
                text(label)
                    .font(if checked { STRONG } else { p.k.ty.ui })
                    .color(p.text())
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
    };

    let mut menu = col()
        .key("sort-menu")
        .role("menu")
        .w(208.0)
        .padding(4.0)
        .gap(1.0)
        .radius(p.k.radius.lg)
        .fill(p.k.c.surface_base)
        .border(p.hair, p.k.c.border_base);
    for shadow in &p.k.elevation.floating {
        menu = menu.box_shadow(*shadow);
    }
    menu = menu.child(
        text(t(lang, "toolbar.sort").to_string())
            .font(SECTION)
            .color(p.faint())
            .px(8.0)
            .pt(4.0)
            .pb(2.0),
    );
    for key in SORT_KEYS {
        menu = menu.child(item(
            format!("sort-item-{}", key.id()),
            t(lang, key.label_key()).to_string(),
            key == s.sort,
            format!("key:{}", key.id()),
        ));
    }
    menu = menu.child(
        el().w_full()
            .h(p.hair)
            .my(4.0)
            .fill(p.k.c.border_muted)
            .a11y_hidden(),
    );
    let first_asc = s.sort.default_asc();
    for asc in [first_asc, !first_asc] {
        menu = menu.child(item(
            format!("sort-dir-{}", if asc { "asc" } else { "desc" }),
            t(lang, s.sort.dir_label_key(asc)).to_string(),
            asc == s.sort_asc,
            if asc { "dir:asc" } else { "dir:desc" }.to_string(),
        ));
    }

    row()
        .key("sort-menu-layer")
        .pin(Some(0.0), Some(top), Some(0.0), None)
        .justify_end()
        .pr(16.0 + 32.0 * 2.0 + 10.0)
        .child(menu)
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
    let busy = s.op_busy();
    let mut actions = row()
        .gap(4.0)
        .center_y()
        .child(crate::view::widgets::button_enabled(
            p,
            "export-btn",
            t(lang, "toolbar.export_zip"),
            ButtonKind::Ghost,
            Some(ic::ARCHIVE),
            !busy,
            |s: &mut State, tx: &mut Tx| s.export_selected_zip(tx),
        ));
    actions = actions.child(
        el().w(p.hair)
            .h(18.0)
            .mx(4.0)
            .fill(p.k.c.border_muted)
            .a11y_hidden(),
    );
    if s.tab == ProjectKind::Trashed {
        actions = actions
            .child(button(
                p,
                "bulk-restore",
                t(lang, "bulk.restore"),
                ButtonKind::Ghost,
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
                ButtonKind::DangerGhost,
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
                .role("toolbar")
                .w_full()
                .h(44.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .fill(p.k.c.layer_01)
                .child(
                    text(tf(lang, "selection.count", &[("n", n.as_str())]))
                        .font(STRONG)
                        .color(p.text()),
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

// ---------------------------------------------------------------------- project grid / list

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

/// A project's thumbnail at `w` × `h`, or its placeholder art until the picture arrives.
fn thumbnail(s: &State, id: u64, p: Paint, key: String, w: f32, h: f32, radius: f32) -> El {
    if let Some(px) = s.thumbs.get(&id) {
        el().key(key)
            .size(w, h)
            .radius(radius)
            .fill(p.k.c.layer_02)
            .pixels_fit(px, SurfaceFit::Fill)
    } else {
        let (c1, c2, glyph) = placeholder_gradient(id, p);
        let glyph_size = (h * 0.28).clamp(12.0, 26.0);
        el().key(key)
            .size(w, h)
            .radius(radius)
            .linear_gradient(2.2, [(0.0, c1), (1.0, c2)])
            .border(p.hair, p.k.c.border_muted)
            .center()
            .child(rune::icon(ic::FOLDER, glyph_size).color(glyph))
    }
}

/// When a project last changed, short: "3 日前" or a date.
fn time_label(project: &Project, now: i64, lang: Lang) -> String {
    project
        .modified_at
        .as_deref()
        .map(|iso| relative_time(iso, now, lang))
        .unwrap_or_else(|| "—".to_string())
}

/// The width of one grid card for a list area `w` points wide.
fn card_width(w: f32, cols: usize) -> f32 {
    let w = if w > 0.0 { w } else { 4.0 * GRID_CARD_MIN };
    let inner = (w - GRID_PAD * 2.0).max(GRID_CARD_MIN);
    let cols = cols.max(1) as f32;
    ((inner - GRID_GAP * (cols - 1.0)) / cols).floor()
}

fn project_card(s: &State, project: &Project, p: Paint, lang: Lang, w: f32, now: i64) -> El {
    let id = project.id;
    let ticked = s.selection.contains(&id);
    let focused = s.focused == Some(id);
    let badge = Badge::of(project, s.tab);
    let pad = 6.0;
    let thumb_w = w - pad * 2.0;
    let thumb_h = (thumb_w * 0.75).round();

    // The tick box shows on hover, and stays while anything is ticked so a multi-pick can go on
    // without hunting for it.
    let reveal = if ticked || !s.selection.is_empty() {
        1.0
    } else {
        0.0
    };
    let tick = row()
        .key("card-tick")
        .pin(Some(6.0), Some(6.0), None, None)
        .size(24.0, 24.0)
        .radius(p.k.radius.sm)
        .fill(p.k.c.surface_base.alpha(0.92))
        .center()
        .group_opacity(reveal, 1.0)
        .child(checkbox(
            p,
            &format!("check-{id}"),
            ticked,
            false,
            &project.title,
            move |s: &mut State, tx: &mut Tx| s.toggle_project(id, tx),
        ));

    let art = el()
        .key("card-art")
        .size(thumb_w, thumb_h)
        .child(thumbnail(
            s,
            id,
            p,
            format!("thumb-{id}"),
            thumb_w,
            thumb_h,
            p.k.radius.md,
        ))
        .child(tick);

    let border = if focused {
        p.k.c.text_base
    } else if ticked {
        p.k.c.border_strong
    } else {
        p.k.c.border_muted
    };

    col()
        .key(format!("project-{id}"))
        .role("listitem")
        .label(project.title.clone())
        .a11y_selected(ticked || focused)
        .hover_group()
        .w(w)
        .padding(pad)
        .gap(8.0)
        .radius(p.k.radius.lg)
        .fill(if ticked || focused {
            p.selection()
        } else {
            p.k.c.layer_01
        })
        .border(if focused { p.hair.max(1.0) } else { p.hair }, border)
        .hover_fill(p.k.c.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut Tx| s.click_project(id, tx))
        .child(art)
        .child(
            col()
                .w_full()
                .px(4.0)
                .pb(2.0)
                .gap(4.0)
                .child(
                    text(project.title.clone())
                        .font(p.row_title(focused))
                        .color(p.text())
                        .w_full()
                        .truncate(),
                )
                .child(
                    row()
                        .w_full()
                        .gap(6.0)
                        .center_y()
                        .child(tone_tag(
                            p,
                            "badge",
                            t(lang, badge.label_key()).to_string(),
                            badge_tone(badge),
                        ))
                        .child(el().grow(1.0))
                        .child(
                            text(time_label(project, now, lang))
                                .font(p.tabular(META))
                                .color(p.faint())
                                .shrink()
                                .truncate(),
                        ),
                ),
        )
}

fn project_grid(s: &State, vis: &[&Project], p: Paint, lang: Lang, now: i64) -> El {
    let cols = s.grid_cols();
    let w = card_width(s.grid_w, cols);
    let mut grid = col()
        .key("project-list")
        .role("list")
        .w_full()
        .px(GRID_PAD)
        .pt(12.0)
        .pb(20.0)
        .gap(GRID_GAP);
    for (i, chunk) in vis.chunks(cols).enumerate() {
        let mut line = row()
            .key(format!("grid-row-{i}"))
            .gap(GRID_GAP)
            .items_start();
        for project in chunk {
            line = line.child(project_card(s, project, p, lang, w, now));
        }
        grid = grid.child(line);
    }
    grid
}

/// A list-view column heading; the sortable ones sort by that column when pressed.
fn column_head(
    s: &State,
    p: Paint,
    lang: Lang,
    key: SortKey,
    label_key: &str,
    w: Option<f32>,
    end: bool,
) -> El {
    let active = s.sort == key;
    let mut head = row()
        .key(format!("col-{}", key.id()))
        .role("button")
        .label(t(lang, label_key).to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(24.0)
        .px(4.0)
        .gap(4.0)
        .center_y()
        .radius(p.k.radius.sm)
        .hover_fill(p.k.c.hover)
        .on_press(move |s: &mut State, tx: &mut Tx| s.sort_by_column(key, tx));
    head = match w {
        Some(w) => head.w(w),
        None => head.grow(1.0).shrink().min_w(0.0),
    };
    if end {
        head = head.justify_end();
    }
    head = head.child(
        text(t(lang, label_key).to_string())
            .font(SECTION)
            .color(if active { p.text() } else { p.faint() })
            .shrink()
            .truncate(),
    );
    if active {
        head = head.child(
            rune::icon(
                if s.sort_asc {
                    ic::SORT_ASC
                } else {
                    ic::SORT_DESC
                },
                12.0,
            )
            .color(p.text()),
        );
    }
    head
}

const COL_STATUS_W: f32 = 76.0;
const COL_ID_W: f32 = 96.0;
const COL_TIME_W: f32 = 108.0;
const COL_VIEWS_W: f32 = 72.0;

fn list_header(s: &State, p: Paint, lang: Lang, narrow: bool) -> El {
    let mut head = row()
        .key("list-head")
        .w_full()
        .h(32.0)
        .px(GRID_PAD + 8.0)
        .gap(12.0)
        .center_y()
        // Room for the tick box and the thumbnail in each row.
        .child(el().w(16.0 + 12.0 + 40.0).a11y_hidden())
        .child(column_head(
            s,
            p,
            lang,
            SortKey::Title,
            "sort.title",
            None,
            false,
        ))
        .child(
            text(t(lang, "detail.status").to_string())
                .font(SECTION)
                .color(p.faint())
                .w(COL_STATUS_W)
                .px(4.0),
        );
    if !narrow {
        head = head.child(column_head(
            s,
            p,
            lang,
            SortKey::Id,
            "sort.id",
            Some(COL_ID_W),
            false,
        ));
    }
    head = head.child(column_head(
        s,
        p,
        lang,
        SortKey::Modified,
        "sort.modified",
        Some(COL_TIME_W),
        false,
    ));
    if !narrow {
        head = head.child(column_head(
            s,
            p,
            lang,
            SortKey::Views,
            "sort.views",
            Some(COL_VIEWS_W),
            true,
        ));
    }
    head
}

fn project_row(s: &State, project: &Project, p: Paint, lang: Lang, narrow: bool, now: i64) -> El {
    let id = project.id;
    let ticked = s.selection.contains(&id);
    let focused = s.focused == Some(id);
    let badge = Badge::of(project, s.tab);

    let mut r = row()
        .key(format!("project-{id}"))
        .role("listitem")
        .label(project.title.clone())
        .a11y_selected(ticked || focused)
        .w_full()
        .h(LIST_ROW_H)
        .px(8.0)
        .gap(12.0)
        .center_y()
        .radius(p.k.radius.md)
        .fill(if ticked || focused {
            p.selection()
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(p.k.c.hover)
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut Tx| s.click_project(id, tx))
        .child(checkbox(
            p,
            &format!("check-{id}"),
            ticked,
            false,
            &project.title,
            move |s: &mut State, tx: &mut Tx| s.toggle_project(id, tx),
        ))
        .child(thumbnail(
            s,
            id,
            p,
            format!("thumb-{id}"),
            40.0,
            30.0,
            p.k.radius.sm,
        ))
        .child(
            text(project.title.clone())
                .font(p.row_title(focused))
                .color(p.text())
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .px(4.0)
                .truncate(),
        )
        .child(row().w(COL_STATUS_W).px(4.0).child(tone_tag(
            p,
            "badge",
            t(lang, badge.label_key()).to_string(),
            badge_tone(badge),
        )));
    if !narrow {
        r = r.child(
            text(format!("#{id}"))
                .font(p.tabular(DESCRIPTION))
                .color(p.muted())
                .w(COL_ID_W)
                .px(4.0)
                .truncate(),
        );
    }
    r = r.child(
        text(time_label(project, now, lang))
            .font(p.tabular(DESCRIPTION))
            .color(p.muted())
            .w(COL_TIME_W)
            .px(4.0)
            .truncate(),
    );
    if !narrow {
        r = r.child(
            text(format_number(project.view_count))
                .font(p.tabular(DESCRIPTION))
                .color(p.muted())
                .w(COL_VIEWS_W)
                .px(4.0)
                .align(Align::End)
                .truncate(),
        );
    }
    r
}

fn project_rows(s: &State, vis: &[&Project], p: Paint, lang: Lang, now: i64) -> El {
    let narrow = s.grid_w > 0.0 && s.grid_w < LIST_NARROW_W;
    let mut rows = col()
        .key("project-list")
        .role("list")
        .w_full()
        .px(GRID_PAD)
        .pt(4.0)
        .pb(16.0)
        .gap(2.0);
    for project in vis.iter().copied() {
        rows = rows.child(project_row(s, project, p, lang, narrow, now));
    }
    rows
}

fn list_area(s: &State, vis: &[&Project], p: Paint, lang: Lang, auth_issue: bool, now: i64) -> El {
    let list_view = s.settings.view == ViewMode::List;
    let content = if vis.is_empty() {
        empty_list(s, p, lang, auth_issue)
    } else if list_view {
        project_rows(s, vis, p, lang, now)
    } else {
        project_grid(s, vis, p, lang, now)
    };

    let mut area = col()
        .key("list-area")
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .h_full()
        .min_h(0.0)
        .on_layout_tx(|s: &mut State, r: [f32; 4], tx: &mut Tx| s.set_grid_width(r[2], tx));
    if list_view && !vis.is_empty() {
        let narrow = s.grid_w > 0.0 && s.grid_w < LIST_NARROW_W;
        area = area
            .child(list_header(s, p, lang, narrow))
            .child(hairline(p, "list-head-rule").w_full());
    }
    area.child(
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

// ---------------------------------------------------------------------- detail inspector

fn detail_pane(s: &State, project: &Project, p: Paint, lang: Lang) -> El {
    let id = project.id;
    let badge = Badge::of(project, s.tab);
    let badge_label = t(lang, badge.label_key()).to_string();
    let hero_w = INSPECTOR_W - 32.0;
    let hero_h = (hero_w * 0.75).round();

    let hero = if let Some(px) = s.thumbs.get(&id) {
        el().key("detail-thumb")
            .size(hero_w, hero_h)
            .radius(p.k.radius.lg)
            .fill(p.k.c.layer_02)
            .border(p.hair, p.k.c.border_muted)
            .pixels_fit(px, SurfaceFit::Fill)
    } else {
        thumbnail(
            s,
            id,
            p,
            "detail-thumb".to_string(),
            hero_w,
            hero_h,
            p.k.radius.lg,
        )
    };

    let mut meta = row()
        .w_full()
        .gap(6.0)
        .center_y()
        .child(tone_tag(p, "detail-badge", badge_label, badge_tone(badge)))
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

    let date_or_dash = |v: Option<&str>| v.map(format_iso_short).unwrap_or_else(|| "—".to_string());
    let fact_items: Vec<(String, String, bool)> = vec![
        (
            t(lang, "detail.modified").to_string(),
            date_or_dash(project.modified_at.as_deref()),
            true,
        ),
        (
            t(lang, "detail.created").to_string(),
            date_or_dash(project.created_at.as_deref()),
            true,
        ),
        (
            t(lang, "detail.shared_at").to_string(),
            date_or_dash(project.shared_at.as_deref()),
            true,
        ),
    ];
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

    let stats = row()
        .key("detail-stats")
        .w_full()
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
        ));

    let body = col()
        .key("detail-body")
        .w_full()
        .px(16.0)
        .pt(4.0)
        .pb(16.0)
        .gap(12.0)
        .child(hero)
        .child(
            col()
                .w_full()
                .gap(6.0)
                .child(
                    text(project.title.clone())
                        .key("detail-title")
                        .role("heading")
                        .level(2)
                        .font(DISPLAY)
                        .color(p.text())
                        .wrap(),
                )
                .child(meta),
        )
        .child(stats)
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
        .child(facts);

    let head = row()
        .key("detail-head")
        .w_full()
        .h(40.0)
        .pl(16.0)
        .pr(8.0)
        .center_y()
        .child(
            text(t(lang, "detail.title").to_string())
                .font(SECTION)
                .color(p.faint())
                .grow(1.0),
        )
        .child(icon_button_ghost(
            p,
            "detail-close",
            ic::CLOSE,
            t(lang, "detail.close"),
            |s: &mut State, tx: &mut Tx| s.close_detail(tx),
        ));

    let half = |el: El| el.grow(1.0).w(0.0);
    let footer = col()
        .key("detail-footer")
        .w_full()
        .shrink()
        .px(16.0)
        .py(12.0)
        .gap(8.0)
        .child(
            button(
                p,
                "detail-download",
                t(lang, "detail.download"),
                ButtonKind::Secondary,
                Some(ic::DOWNLOAD),
                move |s: &mut State, tx: &mut Tx| s.download_single(id, tx),
            )
            .w_full(),
        )
        .child(
            row()
                .w_full()
                .gap(8.0)
                .child(half(button(
                    p,
                    "detail-open-scratch",
                    t(lang, "detail.open_scratch"),
                    ButtonKind::Ghost,
                    Some(ic::EXTERNAL),
                    move |s: &mut State, tx: &mut Tx| s.open_in_scratch(id, tx),
                )))
                .child(half(button(
                    p,
                    "detail-edit",
                    t(lang, "detail.edit"),
                    ButtonKind::Ghost,
                    Some(ic::PENCIL),
                    move |s: &mut State, tx: &mut Tx| s.open_edit_modal(id, tx),
                ))),
        );

    col()
        .key("detail-pane")
        .role("complementary")
        .w(INSPECTOR_W)
        .min_w(INSPECTOR_W)
        .h_full()
        .min_h(0.0)
        .child(head)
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
        .child(footer)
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
