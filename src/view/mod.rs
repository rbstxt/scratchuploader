//! Root view: boot / login / explorer, plus ambient backdrop, modal, toast and drop overlays.

pub mod explorer;
pub mod jobs;
pub mod login;
pub mod modals;
pub mod widgets;

use rune::{Cursor, Cx, El, TextStyle, Tx, col, el, row, text};

use crate::app::{Phase, State, Toast, ToastKind};
use crate::i18n::t;
use crate::icons as ic;
use crate::model::{Lang, ThemePref};
use crate::theme::{DESCRIPTION, HEADLINE, Paint};

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = match s.theme_pref {
        ThemePref::System => cx.system_dark(),
        ThemePref::Light => false,
        ThemePref::Dark => true,
    };
    let scale = cx.env().scale;
    let p = Paint::new(dark, scale).with_titlebar(cx.titlebar_inset());

    let content = match s.phase {
        Phase::Boot => boot_view(s, p),
        Phase::Login => login::login_view(s, p, s.lang),
        Phase::Explorer => explorer::explorer_view(s, p, s.lang),
    };

    let mut root = el()
        .key("root")
        .w_full()
        .h_full()
        .fill(p.window_bg())
        .child(window_backdrop(p))
        .child(content);

    if s.modal.is_some() {
        root = root.child(modals::modal_view(s, p, s.lang));
    }
    if s.phase == Phase::Explorer && !s.jobs.is_empty() {
        let now_ms = cx.unix_ms();
        // Rebuild once a second while a job counts down Scratch's create limit.
        if s.jobs
            .iter()
            .any(|j| matches!(j.status, crate::app::JobStatus::Waiting { .. }))
        {
            cx.wake_at_unix(now_ms - now_ms.rem_euclid(1000) + 1000);
        }
        root = root.child(jobs::jobs_view(s, p, s.lang, now_ms));
    }
    if let Some(toast) = &s.toast {
        root = root.child(toast_view(toast, p));
    }
    if s.drop_hover && s.phase == Phase::Explorer && s.modal.is_none() {
        root = root.child(drop_overlay(p, s.lang));
    }

    root.on_drop_files(|s: &mut State, files, tx: &mut Tx| s.files_dropped(files, tx))
        .on_drop_hover_within(|s: &mut State, over, tx: &mut Tx| {
            let hover = over
                && s.phase == Phase::Explorer
                && s.modal.is_none()
                && paths_are_supported(tx.drag_paths());
            if s.drop_hover != hover {
                s.drop_hover = hover;
                tx.instant();
            }
        })
}

fn paths_are_supported(paths: Option<&[std::path::PathBuf]>) -> bool {
    let Some(paths) = paths else {
        return true;
    };
    if paths.is_empty() {
        return true;
    }
    paths.iter().any(|p| {
        p.extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("sb3") || e.eq_ignore_ascii_case("zip"))
    })
}

/// Full-window flat fill behind everything (black in dark), non-interactive so drops and
/// clicks pass straight to the root.
fn window_backdrop(p: Paint) -> El {
    el().key("ambient")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(p.window_bg())
        .inert()
        .a11y_hidden()
}

fn boot_view(s: &State, p: Paint) -> El {
    col()
        .key("boot")
        .w_full()
        .h_full()
        .center()
        .gap(12.0)
        .child(ic::brand_mark(48.0, p))
        .child(text("ScratchUploader").font(HEADLINE).color(p.text()))
        .child(
            text(t(s.lang, "status.loading").to_string())
                .font(DESCRIPTION)
                .color(p.muted()),
        )
}

fn toast_view(toast: &Toast, p: Paint) -> El {
    let (glyph, glyph_color) = match toast.kind {
        ToastKind::Info => (ic::INFO, p.muted()),
        ToastKind::Success => (ic::CHECK, p.success()),
        ToastKind::Error => (ic::WARNING, p.danger()),
    };
    let mut pill = row()
        .key("toast")
        .role("status")
        .h(36.0)
        .px(12.0)
        .gap(8.0)
        .center_y()
        .radius(p.k.radius.lg)
        .fill(p.k.c.surface_base)
        .border(p.hair, p.k.c.border_muted)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut Tx| s.dismiss_toast(tx))
        .child(rune::icon(glyph, 15.0).color(glyph_color))
        .child(
            text(toast.text.clone())
                .font(TextStyle::new(12.5, 440.0))
                .color(p.text()),
        )
        .child(rune::icon(ic::CLOSE, 13.0).color(p.muted()));
    for shadow in &p.k.elevation.floating {
        pill = pill.box_shadow(*shadow);
    }

    row()
        .key("toast-layer")
        .pin(Some(0.0), None, Some(0.0), Some(22.0))
        .justify_center()
        .child(pill)
}

fn drop_overlay(p: Paint, lang: Lang) -> El {
    let mut card = col()
        .w(360.0)
        .padding(28.0)
        .gap(10.0)
        .center()
        .radius(p.k.radius.xl)
        .fill(p.k.c.surface_base)
        .border(p.hair, p.k.c.border_muted)
        .child(ic::brand_mark(48.0, p))
        .child(
            text(t(lang, "drop.overlay").to_string())
                .font(TextStyle::new(14.0, 600.0))
                .color(p.text()),
        )
        .child(
            text(t(lang, "drop.overlay_sub").to_string())
                .font(DESCRIPTION)
                .color(p.muted()),
        );
    for shadow in &p.k.elevation.floating {
        card = card.box_shadow(*shadow);
    }

    el().key("drop-overlay")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(p.k.c.scrim)
        .inert()
        .child(card)
}
