//! Main explorer: sidebar, toolbar, selection bar, project grid, detail pane and status bar.

use rune::color;
use rune::tok::type_;
use rune::{
    Color, Cursor, El, ScrollSpec, SurfaceFit, TextEdit, TextStyle, Tx, col, el, row, text,
    text_input,
};

use super::widgets::{
    BadgeKind, ButtonKind, badge, button, button_with_icon, icon_button, style_input,
};
use crate::app::State;
use crate::i18n::{t, tf};
use crate::icons::{Icon, brand_mark, icon};
use crate::model::{
    Badge, BulkAction, Lang, PROJECT_KINDS, Project, ProjectKind, format_iso_short,
};
use crate::theme::{Palette, placeholder_hue};

pub fn explorer_view(s: &State, pal: &Palette, lang: Lang) -> El {
    let vis = s.visible();
    let auth_issue = s.lists_auth_error || s.active_account().is_some_and(|a| a.needs_login);

    let sidebar = sidebar_view(s, pal, lang);
    let toolbar = toolbar_view(s, pal, lang);
    let selection = selection_bar(s, &vis, pal, lang);
    let center = center_view(s, &vis, pal, lang, auth_issue);
    let detail = detail_pane(s, pal, lang);
    let status = status_bar(s, &vis, pal, lang, auth_issue);

    row()
        .key("explorer")
        .w_full()
        .h_full()
        .min_h(0.0)
        .fill(pal.bg)
        .child(sidebar)
        .child(el().w(1.0).h_full().fill(pal.border))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .h_full()
                .min_h(0.0)
                .min_w(0.0)
                .child(toolbar)
                .child(selection)
                .child(
                    row()
                        .grow(1.0)
                        .w_full()
                        .min_h(0.0)
                        .child(center)
                        .child(el().w(1.0).h_full().fill(pal.border))
                        .child(detail),
                )
                .child(status),
        )
}

// ---------------------------------------------------------------------- sidebar

fn initial_of(name: &str) -> String {
    match name.chars().next() {
        Some(c) => c.to_uppercase().collect::<String>(),
        None => "?".to_string(),
    }
}

fn tab_icon(kind: ProjectKind) -> Icon {
    match kind {
        ProjectKind::All => Icon::Folder,
        ProjectKind::Shared => Icon::Globe,
        ProjectKind::NotShared => Icon::Lock,
        ProjectKind::Trashed => Icon::Trash,
    }
}

fn tab_label_key(kind: ProjectKind) -> &'static str {
    match kind {
        ProjectKind::All => "tabs.all",
        ProjectKind::Shared => "tabs.shared",
        ProjectKind::NotShared => "tabs.notshared",
        ProjectKind::Trashed => "tabs.trashed",
    }
}

fn sidebar_tab(s: &State, kind: ProjectKind, pal: &Palette, lang: Lang) -> El {
    let active = s.tab == kind;
    let count = s.tab_count(kind).to_string();
    let icon_color = if active { pal.accent_text } else { pal.text_2 };
    let text_color = if active { pal.accent_text } else { pal.text_2 };
    let count_color = if active { pal.accent_text } else { pal.text_3 };
    let label = t(lang, tab_label_key(kind)).to_string();
    row()
        .key(format!("tab-{}", kind.list_segment()))
        .role("tab")
        .label(label.clone())
        .a11y_selected(active)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .fill(if active {
            pal.accent_soft
        } else {
            Color::TRANSPARENT
        })
        .hover_fill(if active {
            pal.accent_soft
        } else {
            pal.surface_2
        })
        .on_press(move |s: &mut State, tx: &mut Tx| s.set_tab(kind, tx))
        .child(icon(tab_icon(kind), icon_color, 16.0))
        .child(
            text(label)
                .font(TextStyle::new(12.5, 600.0))
                .color(text_color)
                .grow(1.0)
                .shrink()
                .truncate(),
        )
        .child(
            text(count)
                .font(TextStyle::new(11.0, 600.0))
                .color(count_color),
        )
}

fn sidebar_link<F>(key: &str, ic: Icon, label: String, pal: &Palette, handler: F) -> El
where
    F: Fn(&mut State, &mut Tx) + 'static,
{
    row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .h(32.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(8.0)
        .hover_fill(pal.surface_2)
        .on_press(handler)
        .child(icon(ic, pal.text_2, 15.0))
        .child(
            text(label)
                .font(TextStyle::new(12.0, 550.0))
                .color(pal.text_2)
                .grow(1.0)
                .shrink()
                .truncate(),
        )
}

fn sidebar_view(s: &State, pal: &Palette, lang: Lang) -> El {
    let (acct_name, acct_initial) = match s.active_account() {
        Some(a) => (a.meta.username.clone(), initial_of(&a.meta.username)),
        None => (t(lang, "error.no_accounts").to_string(), "?".to_string()),
    };

    let header = row()
        .w_full()
        .gap(8.0)
        .center_y()
        .child(brand_mark(28.0, pal.dark))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(1.0)
                .child(
                    text("ScratchUploder")
                        .font(TextStyle::new(14.0, 700.0))
                        .color(pal.text),
                )
                .child(
                    text(t(lang, "app.tagline").to_string())
                        .font(TextStyle::new(10.0, 450.0))
                        .color(pal.text_3)
                        .truncate(),
                ),
        );

    let account_btn = row()
        .key("account-btn")
        .role("button")
        .label(t(lang, "sidebar.accounts").to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(10.0)
        .center_y()
        .radius(10.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .hover_fill(pal.surface_2)
        .on_press(|s: &mut State, tx: &mut Tx| s.open_accounts(tx))
        .child(
            el().size(26.0, 26.0)
                .radius(13.0)
                .fill(pal.accent_soft)
                .center()
                .shrink()
                .child(
                    text(acct_initial)
                        .font(TextStyle::new(11.5, 700.0))
                        .color(pal.accent_text),
                ),
        )
        .child(
            col()
                .grow(1.0)
                .shrink()
                .gap(1.0)
                .child(
                    text(acct_name)
                        .font(TextStyle::new(12.5, 600.0))
                        .color(pal.text)
                        .truncate(),
                )
                .child(
                    text(t(lang, "sidebar.accounts").to_string())
                        .font(TextStyle::new(10.5, 500.0))
                        .color(pal.text_3)
                        .truncate(),
                ),
        )
        .child(icon(Icon::ChevronDown, pal.text_3, 14.0));

    let mut tabs = col().w_full().gap(4.0);
    for kind in PROJECT_KINDS {
        tabs = tabs.child(sidebar_tab(s, kind, pal, lang));
    }

    let mut sidebar = col()
        .key("sidebar")
        .w(232.0)
        .min_w(232.0)
        .h_full()
        .fill(pal.bg_soft)
        .padding(14.0)
        .gap(10.0)
        .child(header)
        .child(account_btn)
        .child(tabs)
        .child(el().grow(1.0));

    if s.active_account().is_some_and(|a| a.needs_login) {
        sidebar = sidebar.child(
            row()
                .key("sidebar-relogin")
                .role("button")
                .label(t(lang, "account.relogin").to_string())
                .focusable(true)
                .press_on_return()
                .cursor(Cursor::Pointer)
                .w_full()
                .h(34.0)
                .px(10.0)
                .gap(8.0)
                .center_y()
                .radius(8.0)
                .fill(pal.danger_soft)
                .hover_fill(pal.danger_soft)
                .on_press(|s: &mut State, tx: &mut Tx| s.relogin_active(tx))
                .child(icon(Icon::Warning, pal.danger_text, 15.0))
                .child(
                    text(t(lang, "account.relogin").to_string())
                        .font(TextStyle::new(12.0, 600.0))
                        .color(pal.danger_text)
                        .grow(1.0)
                        .shrink()
                        .truncate(),
                ),
        );
    }

    sidebar.child(
        col()
            .w_full()
            .gap(2.0)
            .child(sidebar_link(
                "nav-history",
                Icon::History,
                t(lang, "sidebar.history").to_string(),
                pal,
                State::open_history,
            ))
            .child(sidebar_link(
                "nav-settings",
                Icon::Sliders,
                t(lang, "sidebar.settings").to_string(),
                pal,
                State::open_settings,
            )),
    )
}

// ---------------------------------------------------------------------- toolbar

fn search_access(s: &mut State) -> &mut TextEdit {
    &mut s.query
}

fn search_box(s: &State, pal: &Palette, lang: Lang) -> El {
    row()
        .grow(1.0)
        .shrink()
        .max_w(380.0)
        .h(36.0)
        .px(10.0)
        .gap(8.0)
        .center_y()
        .radius(9.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .child(icon(Icon::Search, pal.text_3, 15.0))
        .child(
            style_input(text_input(&s.query, type_::BODY), pal)
                .key("search-input")
                .label(t(lang, "toolbar.search_label").to_string())
                .placeholder(t(lang, "toolbar.search_placeholder"), pal.text_3)
                .single_line()
                .grow(1.0)
                .shrink()
                .h(32.0)
                .px(4.0)
                .color(pal.text)
                .fill(Color::TRANSPARENT)
                .border(0.0, Color::TRANSPARENT)
                .focus_border(Color::TRANSPARENT)
                .on_edit(search_access),
        )
}

fn toolbar_view(s: &State, pal: &Palette, lang: Lang) -> El {
    let mut export_btn = button_with_icon(
        t(lang, "toolbar.export_zip"),
        ButtonKind::Secondary,
        Icon::Archive,
        pal,
    )
    .key("export-btn");
    if s.selection.is_empty() {
        export_btn = export_btn.opacity(0.5).disabled(true);
    } else {
        export_btn = export_btn.on_press(|s: &mut State, tx: &mut Tx| s.export_selected_zip(tx));
    }

    let sort_dir_label = if s.sort_asc { "↑" } else { "↓" };
    let sort_dir_a11y = t(lang, if s.sort_asc { "sort.asc" } else { "sort.desc" }).to_string();

    col()
        .w_full()
        .child(
            row()
                .w_full()
                .h(58.0)
                .px(16.0)
                .gap(8.0)
                .center_y()
                .fill(pal.bg)
                .child(search_box(s, pal, lang))
                .child(
                    button_with_icon(
                        t(lang, s.sort.label_key()),
                        ButtonKind::Secondary,
                        Icon::Sort,
                        pal,
                    )
                    .key("sort-key")
                    .on_press(|s: &mut State, tx: &mut Tx| s.cycle_sort(tx)),
                )
                .child(
                    button(sort_dir_label, ButtonKind::Secondary, pal)
                        .key("sort-dir")
                        .label(sort_dir_a11y)
                        .on_press(|s: &mut State, tx: &mut Tx| s.toggle_sort_dir(tx)),
                )
                .child(el().grow(1.0))
                .child(
                    icon_button(Icon::Refresh, t(lang, "toolbar.refresh"), pal)
                        .key("refresh-btn")
                        .on_press(|s: &mut State, tx: &mut Tx| s.refresh(tx)),
                )
                .child(
                    button_with_icon(
                        t(lang, "toolbar.upload"),
                        ButtonKind::Primary,
                        Icon::Upload,
                        pal,
                    )
                    .key("upload-btn")
                    .on_press(|s: &mut State, tx: &mut Tx| s.start_upload_dialog(tx)),
                )
                .child(export_btn),
        )
        .child(el().w_full().h(1.0).fill(pal.border))
}

// ---------------------------------------------------------------------- selection bar

fn selection_bar(s: &State, vis: &[&Project], pal: &Palette, lang: Lang) -> El {
    let all_selected = !vis.is_empty() && vis.iter().all(|p| s.selection.contains(&p.id));
    let some_selected = !all_selected && vis.iter().any(|p| s.selection.contains(&p.id));

    let mut sel_box = el()
        .size(18.0, 18.0)
        .radius(5.0)
        .center()
        .shrink()
        .fill(if all_selected || some_selected {
            pal.accent
        } else {
            Color::TRANSPARENT
        })
        .border(
            1.5,
            if all_selected || some_selected {
                pal.accent
            } else {
                pal.border_strong
            },
        );
    if all_selected {
        sel_box = sel_box.child(icon(Icon::Check, Color::WHITE, 12.0));
    } else if some_selected {
        sel_box = sel_box.child(el().w(9.0).h(2.0).radius(1.0).fill(Color::WHITE));
    }

    let mut select_all = row()
        .key("select-all")
        .role("checkbox")
        .label(t(lang, "selection.select_all").to_string())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .gap(6.0)
        .center_y()
        .on_press(|s: &mut State, tx: &mut Tx| s.toggle_select_all(tx))
        .child(sel_box)
        .child(
            text(t(lang, "selection.select_all").to_string())
                .font(TextStyle::new(12.0, 550.0))
                .color(pal.text_2),
        );
    select_all = if all_selected {
        select_all.checked(true)
    } else if some_selected {
        select_all.checked_mixed()
    } else {
        select_all.checked(false)
    };

    let mut bar = row()
        .w_full()
        .h(42.0)
        .px(16.0)
        .gap(8.0)
        .center_y()
        .fill(pal.bg_soft)
        .child(select_all);

    if s.selection.is_empty() {
        bar = bar.child(el().grow(1.0)).child(
            text(format!("{} / {}", vis.len(), s.tab_count(s.tab)))
                .font(TextStyle::new(11.5, 500.0))
                .color(pal.text_3),
        );
    } else {
        let n = s.selection.len().to_string();
        bar = bar
            .child(
                text(tf(lang, "selection.count", &[("n", n.as_str())]))
                    .font(TextStyle::new(12.0, 600.0))
                    .color(pal.accent_text),
            )
            .child(
                button(t(lang, "selection.clear"), ButtonKind::Ghost, pal)
                    .key("selection-clear")
                    .on_press(|s: &mut State, tx: &mut Tx| s.clear_selection(tx)),
            )
            .child(el().grow(1.0));
        if s.tab == ProjectKind::Trashed {
            bar = bar
                .child(
                    button_with_icon(
                        t(lang, "bulk.restore"),
                        ButtonKind::Secondary,
                        Icon::Restore,
                        pal,
                    )
                    .key("bulk-restore")
                    .on_press(|s: &mut State, tx: &mut Tx| s.request_bulk(BulkAction::Restore, tx)),
                )
                .child(
                    button_with_icon(
                        t(lang, "bulk.delete"),
                        ButtonKind::DangerGhost,
                        Icon::Trash,
                        pal,
                    )
                    .key("bulk-delete")
                    .on_press(|s: &mut State, tx: &mut Tx| {
                        s.request_bulk(BulkAction::DeleteForever, tx)
                    }),
                );
        } else {
            bar = bar
                .child(
                    button_with_icon(
                        t(lang, "bulk.share"),
                        ButtonKind::Secondary,
                        Icon::Globe,
                        pal,
                    )
                    .key("bulk-share")
                    .on_press(|s: &mut State, tx: &mut Tx| s.request_bulk(BulkAction::Share, tx)),
                )
                .child(
                    button_with_icon(
                        t(lang, "bulk.unshare"),
                        ButtonKind::Secondary,
                        Icon::Lock,
                        pal,
                    )
                    .key("bulk-unshare")
                    .on_press(|s: &mut State, tx: &mut Tx| s.request_bulk(BulkAction::Unshare, tx)),
                )
                .child(
                    button_with_icon(t(lang, "bulk.trash"), ButtonKind::Ghost, Icon::Trash, pal)
                        .key("bulk-trash")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.request_bulk(BulkAction::Trash, tx)
                        }),
                );
        }
    }

    col()
        .w_full()
        .child(bar)
        .child(el().w_full().h(1.0).fill(pal.border))
}

// ---------------------------------------------------------------------- center / grid

fn badge_kind_for(b: Badge) -> BadgeKind {
    match b {
        Badge::Shared => BadgeKind::Success,
        Badge::Unshared => BadgeKind::Neutral,
        Badge::Trash => BadgeKind::Danger,
    }
}

fn placeholder_tile(id: u64, pal: &Palette, height: f32, radius: f32) -> El {
    let hue = placeholder_hue(id);
    let top = color::oklch(0.68, 0.10, hue);
    let bottom = color::oklch(0.52, 0.12, hue + 35.0);
    col()
        .w_full()
        .h(height)
        .radius(radius)
        .linear_gradient(2.0, [(0.0, top), (1.0, bottom)])
        .center()
        .child(icon(
            Icon::Upload,
            Color::WHITE.alpha(0.85),
            (height * 0.22).max(18.0),
        ))
        .opacity(if pal.dark { 0.9 } else { 1.0 })
}

fn thumbnail_tile(s: &State, p: &Project, pal: &Palette, height: f32, radius: f32) -> El {
    if let Some(px) = s.thumbs.get(&p.id) {
        el().w_full()
            .h(height)
            .radius(radius)
            .pixels_fit(px, SurfaceFit::Fill)
    } else {
        placeholder_tile(p.id, pal, height, radius)
    }
}

fn project_card(s: &State, p: &Project, pal: &Palette, lang: Lang) -> El {
    let id = p.id;
    let selected = s.selection.contains(&id);
    let badge_kind = Badge::of(p, s.tab);
    let badge_label = t(lang, badge_kind.label_key()).to_string();
    let selected_fill = if pal.dark {
        pal.surface_2
    } else {
        pal.accent_soft
    };

    let mut check = el()
        .key(format!("check-{id}"))
        .role("checkbox")
        .label(p.title.clone())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .absolute(14.0, 14.0)
        .size(18.0, 18.0)
        .radius(5.0)
        .center()
        .checked(selected)
        .fill(if selected { pal.accent } else { pal.surface })
        .border(
            1.5,
            if selected {
                pal.accent
            } else {
                pal.border_strong
            },
        )
        .on_press(move |s: &mut State, tx: &mut Tx| s.toggle_project(id, tx));
    if selected {
        check = check.child(icon(Icon::Check, Color::WHITE, 12.0));
    }

    col()
        .key(format!("project-{id}"))
        .role("listitem")
        .w(196.0)
        .radius(12.0)
        .fill(if selected { selected_fill } else { pal.surface })
        .border(
            if selected { 1.5 } else { 1.0 },
            if selected { pal.accent } else { pal.border },
        )
        .hover_fill(if selected {
            selected_fill
        } else {
            pal.surface_2
        })
        .cursor(Cursor::Pointer)
        .on_press(move |s: &mut State, tx: &mut Tx| s.click_project(id, tx))
        .padding(8.0)
        .gap(8.0)
        .child(thumbnail_tile(s, p, pal, 122.0, 8.0))
        .child(check)
        .child(
            text(p.title.clone())
                .font(TextStyle::new(12.5, 600.0))
                .color(pal.text)
                .truncate(),
        )
        .child(
            row()
                .w_full()
                .center_y()
                .gap(6.0)
                .child(badge(badge_label, badge_kind_for(badge_kind), pal))
                .child(el().grow(1.0))
                .child(
                    text(format!("#{}", p.id))
                        .font(TextStyle::new(10.5, 500.0))
                        .color(pal.text_3),
                ),
        )
}

fn banners(s: &State, pal: &Palette, lang: Lang, auth_issue: bool) -> Option<El> {
    if auth_issue {
        let msg = t(lang, "error.auth_expired").to_string();
        let banner = row()
            .key("banner-auth")
            .w_full()
            .h(38.0)
            .px(16.0)
            .gap(8.0)
            .center_y()
            .fill(pal.danger_soft)
            .child(icon(Icon::Warning, pal.danger_text, 15.0))
            .child(
                text(msg)
                    .font(TextStyle::new(12.0, 550.0))
                    .color(pal.danger_text)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(
                button(t(lang, "account.relogin"), ButtonKind::Secondary, pal)
                    .key("banner-relogin")
                    .on_press(|s: &mut State, tx: &mut Tx| s.relogin_active(tx)),
            );
        Some(banner)
    } else if s.lists_offline {
        let banner = row()
            .key("banner-offline")
            .w_full()
            .h(38.0)
            .px(16.0)
            .gap(8.0)
            .center_y()
            .fill(pal.warning_soft)
            .child(icon(Icon::Info, pal.warning_text, 15.0))
            .child(
                text(t(lang, "status.offline").to_string())
                    .font(TextStyle::new(12.0, 550.0))
                    .color(pal.warning_text)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(
                button(t(lang, "action.retry"), ButtonKind::Ghost, pal)
                    .key("banner-retry")
                    .on_press(|s: &mut State, tx: &mut Tx| s.refresh(tx)),
            );
        Some(banner)
    } else if let Some(err) = &s.lists_error {
        let banner = row()
            .key("banner-error")
            .w_full()
            .h(38.0)
            .px(16.0)
            .gap(8.0)
            .center_y()
            .fill(pal.warning_soft)
            .child(icon(Icon::Warning, pal.warning_text, 15.0))
            .child(
                text(err.clone())
                    .font(TextStyle::new(12.0, 550.0))
                    .color(pal.warning_text)
                    .grow(1.0)
                    .shrink()
                    .truncate(),
            )
            .child(
                button(t(lang, "action.retry"), ButtonKind::Ghost, pal)
                    .key("banner-retry")
                    .on_press(|s: &mut State, tx: &mut Tx| s.refresh(tx)),
            );
        Some(banner)
    } else {
        None
    }
}

fn empty_tab_message(tab: ProjectKind) -> &'static str {
    match tab {
        ProjectKind::All => "empty.all",
        ProjectKind::Shared => "empty.shared",
        ProjectKind::NotShared => "empty.notshared",
        ProjectKind::Trashed => "empty.trashed",
    }
}

fn center_view(s: &State, vis: &[&Project], pal: &Palette, lang: Lang, auth_issue: bool) -> El {
    let content: El = if vis.is_empty() {
        if s.lists_loading && s.tab_projects().is_empty() {
            col()
                .key("grid-loading")
                .w_full()
                .padding(56.0)
                .gap(10.0)
                .center()
                .child(icon(Icon::Refresh, pal.text_3, 28.0))
                .child(
                    text(t(lang, "status.loading").to_string())
                        .font(TextStyle::new(12.5, 500.0))
                        .color(pal.text_2),
                )
        } else if auth_issue && s.tab_projects().is_empty() {
            col()
                .key("grid-auth-error")
                .w_full()
                .padding(56.0)
                .gap(10.0)
                .center()
                .child(icon(Icon::Warning, pal.danger_text, 28.0))
                .child(
                    text(t(lang, "error.auth_expired").to_string())
                        .font(TextStyle::new(12.5, 500.0))
                        .color(pal.text_2)
                        .max_w(380.0)
                        .wrap(),
                )
                .child(
                    button(t(lang, "account.relogin"), ButtonKind::Primary, pal)
                        .key("grid-relogin")
                        .on_press(|s: &mut State, tx: &mut Tx| s.relogin_active(tx)),
                )
        } else if s.lists_error.is_some() && s.tab_projects().is_empty() {
            let err = s
                .lists_error
                .clone()
                .unwrap_or_else(|| t(lang, "error.load").to_string());
            col()
                .key("grid-error")
                .w_full()
                .padding(56.0)
                .gap(10.0)
                .center()
                .child(icon(Icon::Warning, pal.danger_text, 28.0))
                .child(
                    text(err)
                        .font(TextStyle::new(12.5, 500.0))
                        .color(pal.text_2)
                        .max_w(380.0)
                        .wrap(),
                )
                .child(
                    button(t(lang, "action.retry"), ButtonKind::Primary, pal)
                        .key("grid-retry")
                        .on_press(|s: &mut State, tx: &mut Tx| s.refresh(tx)),
                )
        } else if !s.query.text.trim().is_empty() {
            let q = s.query.text.trim().to_string();
            col()
                .key("grid-search-empty")
                .w_full()
                .padding(56.0)
                .gap(10.0)
                .center()
                .child(icon(Icon::Search, pal.text_3, 28.0))
                .child(
                    text(tf(lang, "empty.search", &[("q", q.as_str())]))
                        .font(TextStyle::new(12.5, 500.0))
                        .color(pal.text_2)
                        .max_w(380.0)
                        .wrap(),
                )
                .child(
                    button(t(lang, "action.cancel"), ButtonKind::Ghost, pal)
                        .key("grid-search-clear")
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.query.replace_text("");
                            tx.instant();
                        }),
                )
        } else {
            col()
                .key("grid-empty")
                .w_full()
                .padding(56.0)
                .gap(10.0)
                .center()
                .child(icon(Icon::Folder, pal.text_3, 32.0))
                .child(
                    text(t(lang, empty_tab_message(s.tab)).to_string())
                        .font(TextStyle::new(12.5, 500.0))
                        .color(pal.text_2)
                        .max_w(380.0)
                        .wrap(),
                )
        }
    } else {
        let mut grid = row().w_full().flex_wrap().gap(12.0);
        for p in vis.iter().copied() {
            grid = grid.child(project_card(s, p, pal, lang));
        }
        col()
            .w_full()
            .padding(16.0)
            .gap(12.0)
            .child(grid)
            .child(el().h(8.0))
    };

    let mut center = col()
        .key("center")
        .grow(1.0)
        .shrink()
        .h_full()
        .min_h(0.0)
        .min_w(0.0)
        .fill(pal.bg);
    if let Some(banner) = banners(s, pal, lang, auth_issue) {
        center = center.child(banner);
    }
    center.child(
        col()
            .key("grid-scroll")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .scroll(ScrollSpec::default())
            .child(content),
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

fn meta_row(label: String, value: String, pal: &Palette) -> El {
    row()
        .w_full()
        .gap(8.0)
        .child(
            text(label)
                .font(TextStyle::new(11.5, 450.0))
                .color(pal.text_2)
                .w(76.0),
        )
        .child(
            text(value)
                .font(TextStyle::new(11.5, 500.0))
                .color(pal.text)
                .grow(1.0)
                .shrink()
                .truncate(),
        )
}

fn stat_card(value: String, label: String, pal: &Palette) -> El {
    col()
        .grow(1.0)
        .shrink()
        .min_w(0.0)
        .px(4.0)
        .py(7.0)
        .gap(2.0)
        .radius(8.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .child(
            text(value)
                .font(TextStyle::new(13.5, 650.0))
                .color(pal.text),
        )
        .child(
            text(label)
                .font(TextStyle::new(9.0, 500.0))
                .color(pal.text_3)
                .truncate(),
        )
}

fn detail_pane(s: &State, pal: &Palette, lang: Lang) -> El {
    let mut pane = col()
        .key("detail-pane")
        .w(292.0)
        .min_w(292.0)
        .h_full()
        .min_h(0.0)
        .fill(pal.bg_soft)
        .child(
            row().w_full().h(42.0).px(16.0).center_y().child(
                text(t(lang, "detail.title").to_string())
                    .font(TextStyle::new(11.5, 600.0))
                    .color(pal.text_2),
            ),
        )
        .child(el().w_full().h(1.0).fill(pal.border));

    if let Some(p) = s.focused_project() {
        let id = p.id;
        let badge_kind = Badge::of(p, s.tab);
        let badge_label = t(lang, badge_kind.label_key()).to_string();

        let body = col()
            .key("detail-scroll")
            .grow(1.0)
            .min_h(0.0)
            .w_full()
            .padding(16.0)
            .gap(10.0)
            .scroll(ScrollSpec::default())
            .child(thumbnail_tile(s, p, pal, 150.0, 10.0))
            .child(
                text(p.title.clone())
                    .font(TextStyle::new(16.5, 650.0))
                    .color(pal.text)
                    .wrap(),
            )
            .child(
                row()
                    .w_full()
                    .gap(6.0)
                    .center_y()
                    .child(badge(badge_label, badge_kind_for(badge_kind), pal))
                    .child(
                        text(format!("#{}", p.id))
                            .font(TextStyle::new(11.0, 500.0))
                            .color(pal.text_3),
                    ),
            )
            .child(
                col()
                    .w_full()
                    .gap(4.0)
                    .child(
                        text(t(lang, "detail.description").to_string())
                            .font(type_::SECTION)
                            .color(pal.text_3),
                    )
                    .child({
                        let trimmed = p.description.trim();
                        if trimmed.is_empty() {
                            text(t(lang, "detail.no_description").to_string())
                                .font(TextStyle::new(12.0, 450.0))
                                .color(pal.text_3)
                                .wrap()
                        } else {
                            text(trimmed.to_string())
                                .font(TextStyle::new(12.0, 450.0))
                                .color(pal.text_2)
                                .wrap()
                        }
                    }),
            )
            .child(
                col()
                    .w_full()
                    .gap(5.0)
                    .child(meta_row(
                        t(lang, "detail.id").to_string(),
                        format!("#{}", p.id),
                        pal,
                    ))
                    .child(meta_row(
                        t(lang, "detail.status").to_string(),
                        t(lang, badge_kind.label_key()).to_string(),
                        pal,
                    ))
                    .child(meta_row(
                        t(lang, "detail.author").to_string(),
                        if p.author.trim().is_empty() {
                            "—".to_string()
                        } else {
                            p.author.clone()
                        },
                        pal,
                    ))
                    .child(meta_row(
                        t(lang, "detail.created").to_string(),
                        p.created_at
                            .as_deref()
                            .map(format_iso_short)
                            .unwrap_or_else(|| "—".to_string()),
                        pal,
                    ))
                    .child(meta_row(
                        t(lang, "detail.modified").to_string(),
                        p.modified_at
                            .as_deref()
                            .map(format_iso_short)
                            .unwrap_or_else(|| "—".to_string()),
                        pal,
                    ))
                    .child(meta_row(
                        t(lang, "detail.shared_at").to_string(),
                        p.shared_at
                            .as_deref()
                            .map(format_iso_short)
                            .unwrap_or_else(|| "—".to_string()),
                        pal,
                    )),
            )
            .child(
                col()
                    .w_full()
                    .gap(6.0)
                    .child(
                        text(t(lang, "detail.stats").to_string())
                            .font(type_::SECTION)
                            .color(pal.text_3),
                    )
                    .child(
                        row()
                            .w_full()
                            .gap(5.0)
                            .child(stat_card(
                                format_number(p.view_count),
                                t(lang, "detail.views").to_string(),
                                pal,
                            ))
                            .child(stat_card(
                                format_number(p.love_count),
                                t(lang, "detail.loves").to_string(),
                                pal,
                            ))
                            .child(stat_card(
                                format_number(p.favorite_count),
                                t(lang, "detail.favorites").to_string(),
                                pal,
                            ))
                            .child(stat_card(
                                format_number(p.remix_count),
                                t(lang, "detail.remixes").to_string(),
                                pal,
                            )),
                    ),
            );

        let footer = col()
            .key("detail-footer")
            .w_full()
            .padding(14.0)
            .gap(8.0)
            .child(
                button_with_icon(
                    t(lang, "detail.download"),
                    ButtonKind::Primary,
                    Icon::Download,
                    pal,
                )
                .key("detail-download")
                .w_full()
                .on_press(move |s: &mut State, tx: &mut Tx| s.download_single(id, tx)),
            )
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(
                        button_with_icon(
                            t(lang, "detail.open_scratch"),
                            ButtonKind::Secondary,
                            Icon::External,
                            pal,
                        )
                        .key("detail-open-scratch")
                        .grow(1.0)
                        .on_press(move |s: &mut State, tx: &mut Tx| s.open_in_scratch(id, tx)),
                    )
                    .child(
                        icon_button(Icon::Pencil, t(lang, "detail.edit"), pal)
                            .label(t(lang, "detail.edit").to_string())
                            .key("detail-edit")
                            .on_press(move |s: &mut State, tx: &mut Tx| s.open_edit_modal(id, tx)),
                    ),
            );

        pane = pane
            .child(body)
            .child(el().w_full().h(1.0).fill(pal.border))
            .child(footer);
    } else {
        pane = pane.child(
            col()
                .key("detail-empty-wrap")
                .grow(1.0)
                .min_h(0.0)
                .w_full()
                .center()
                .padding(16.0)
                .child(
                    col()
                        .key("detail-empty")
                        .max_w(230.0)
                        .gap(10.0)
                        .center()
                        .child(icon(Icon::Info, pal.text_3, 24.0))
                        .child(
                            text(t(lang, "detail.select_hint").to_string())
                                .font(TextStyle::new(12.0, 450.0))
                                .color(pal.text_2)
                                .wrap(),
                        ),
                ),
        );
    }

    pane
}

// ---------------------------------------------------------------------- status bar

fn status_bar(s: &State, vis: &[&Project], pal: &Palette, lang: Lang, auth_issue: bool) -> El {
    let (left_text, left_color) = if let Some(op) = s.op_text(lang) {
        (op, pal.accent_text)
    } else {
        let color = if auth_issue {
            pal.danger_text
        } else if s.lists_offline {
            pal.warning_text
        } else {
            pal.text_2
        };
        (s.status_text(lang).unwrap_or_default(), color)
    };

    col()
        .w_full()
        .child(el().w_full().h(1.0).fill(pal.border))
        .child(
            row()
                .key("status-bar")
                .w_full()
                .h(28.0)
                .px(14.0)
                .gap(8.0)
                .center_y()
                .fill(pal.bg_soft)
                .child(
                    text(left_text)
                        .font(TextStyle::new(11.0, 500.0))
                        .color(left_color)
                        .shrink()
                        .truncate(),
                )
                .child(el().grow(1.0))
                .child(
                    text(format!("{} / {}", vis.len(), s.tab_count(s.tab)))
                        .font(TextStyle::new(11.0, 500.0))
                        .color(pal.text_3),
                ),
        )
}
