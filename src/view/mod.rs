//! Root view: boot / login / explorer, plus modal, toast and drop overlays.

pub mod explorer;
pub mod login;
pub mod modals;
pub mod widgets;

use rune::{Cursor, Cx, El, TextStyle, Tx, col, el, row, text};

use crate::app::{Phase, State, Toast, ToastKind};
use crate::i18n::t;
use crate::icons::{Icon, brand_mark, icon};
use crate::model::{Lang, ThemePref};
use crate::theme::Palette;

pub fn view(s: &State, cx: &mut Cx<State>) -> El {
    let dark = match s.theme_pref {
        ThemePref::System => cx.system_dark(),
        ThemePref::Light => false,
        ThemePref::Dark => true,
    };
    let pal = Palette::new(dark);

    let content = match s.phase {
        Phase::Boot => boot_view(s, &pal),
        Phase::Login => login::login_view(s, &pal, s.lang),
        Phase::Explorer => explorer::explorer_view(s, &pal, s.lang),
    };

    let mut root = el()
        .key("root")
        .w_full()
        .h_full()
        .fill(pal.bg)
        .child(content);

    if s.modal.is_some() {
        root = root.child(modals::modal_view(s, &pal, s.lang));
    }
    if let Some(toast) = &s.toast {
        root = root.child(toast_view(toast, &pal));
    }
    if s.drop_hover && s.phase == Phase::Explorer && s.modal.is_none() {
        root = root.child(drop_overlay(&pal, s.lang));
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

fn boot_view(s: &State, pal: &Palette) -> El {
    col()
        .key("boot")
        .w_full()
        .h_full()
        .center()
        .gap(12.0)
        .fill(pal.bg)
        .child(brand_mark(48.0, pal.dark))
        .child(
            text("ScratchUploder")
                .font(TextStyle::new(18.0, 700.0))
                .color(pal.text),
        )
        .child(
            text(t(s.lang, "status.loading").to_string())
                .font(TextStyle::new(12.0, 500.0))
                .color(pal.text_3),
        )
}

fn toast_view(toast: &Toast, pal: &Palette) -> El {
    let (icon_kind, icon_color) = match toast.kind {
        ToastKind::Info => (Icon::Info, pal.info_text),
        ToastKind::Success => (Icon::Check, pal.success_text),
        ToastKind::Error => (Icon::Warning, pal.danger_text),
    };
    let pill = row()
        .key("toast")
        .role("status")
        .gap(8.0)
        .center_y()
        .px(14.0)
        .py(9.0)
        .radius(999.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .shadow(10.0, 24.0, pal.shadow)
        .cursor(Cursor::Pointer)
        .on_press(|s: &mut State, tx: &mut Tx| s.dismiss_toast(tx))
        .child(icon(icon_kind, icon_color, 15.0))
        .child(
            text(toast.text.clone())
                .font(TextStyle::new(12.5, 550.0))
                .color(pal.text),
        );

    row()
        .key("toast-layer")
        .pin(Some(0.0), None, Some(0.0), Some(22.0))
        .justify_center()
        .child(pill)
}

fn drop_overlay(pal: &Palette, lang: Lang) -> El {
    let card = col()
        .gap(8.0)
        .center()
        .padding(28.0)
        .radius(16.0)
        .fill(pal.surface)
        .border(1.5, pal.accent)
        .shadow(16.0, 36.0, pal.shadow)
        .child(icon(Icon::Upload, pal.accent, 34.0))
        .child(
            text(t(lang, "drop.overlay").to_string())
                .font(TextStyle::new(17.0, 650.0))
                .color(pal.text),
        )
        .child(
            text(t(lang, "drop.overlay_sub").to_string())
                .font(TextStyle::new(12.0, 500.0))
                .color(pal.text_2),
        );

    el().key("drop-overlay")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .center()
        .fill(pal.overlay)
        .inert()
        .child(card)
}
