//! Root view: boot / login / explorer, plus ambient backdrop, modal, toast and drop overlays.

pub mod explorer;
pub mod login;
pub mod modals;
pub mod widgets;

use rune::{Color, Cursor, Cx, El, TextStyle, Tx, col, el, row, text};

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
        .fill(p.k.c.bg_base)
        .child(ambient_backdrop(p))
        .child(content);

    if s.modal.is_some() {
        root = root.child(modals::modal_view(s, p, s.lang));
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

/// Full-window pinned decoration behind everything: a warm ember bloom in dark (very faint
/// neutral bloom in light), non-interactive so drops and clicks pass straight to the root.
fn ambient_backdrop(p: Paint) -> El {
    let (glow, max_a, mid_a) = if p.dark {
        (rune_theme_opencode::brand(true), 0.20, 0.07)
    } else {
        (p.k.c.text_base, 0.035, 0.012)
    };
    let mut layer = el()
        .key("ambient")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .fill(p.k.c.bg_base)
        .radial_gradient(
            [0.5, 0.9],
            [900.0, 460.0],
            [
                (0.0, glow.alpha(max_a)),
                (0.55, glow.alpha(mid_a)),
                (1.0, Color::TRANSPARENT),
            ],
        )
        .inert()
        .a11y_hidden();
    if p.dark {
        layer = layer.child(
            el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .radial_gradient(
                    [0.5, 0.0],
                    [680.0, 320.0],
                    [
                        (0.0, p.k.c.text_base.alpha(0.04)),
                        (1.0, Color::TRANSPARENT),
                    ],
                ),
        );
    }
    layer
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
