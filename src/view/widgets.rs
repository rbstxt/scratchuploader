//! Reusable Rune widgets shared by the ScratchUploder screens: buttons, badges,
//! progress bars, styled inputs and segmented options.

use rune::{Color, Cursor, El, TextStyle, el, row, text};

use crate::icons::Icon;
use crate::theme::Palette;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
    DangerGhost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BadgeKind {
    Neutral,
    Accent,
    Success,
    Danger,
    Warning,
    Info,
}

struct ButtonStyle {
    fill: Color,
    hover: Color,
    press: Color,
    ink: Color,
    border: Option<Color>,
}

fn button_style(kind: ButtonKind, pal: &Palette) -> ButtonStyle {
    match kind {
        ButtonKind::Primary => ButtonStyle {
            fill: pal.primary,
            hover: pal.primary_hover,
            press: pal.primary_press,
            ink: pal.on_primary,
            border: None,
        },
        ButtonKind::Secondary => ButtonStyle {
            fill: pal.surface,
            hover: pal.surface_2,
            press: pal.surface_3,
            ink: pal.text,
            border: Some(pal.border),
        },
        ButtonKind::Ghost => ButtonStyle {
            fill: Color::TRANSPARENT,
            hover: pal.surface_2,
            press: pal.surface_3,
            ink: pal.text_2,
            border: None,
        },
        ButtonKind::Danger => ButtonStyle {
            fill: pal.danger,
            hover: pal.danger_hover,
            press: pal.danger_hover,
            ink: Color::WHITE,
            border: None,
        },
        ButtonKind::DangerGhost => ButtonStyle {
            fill: Color::TRANSPARENT,
            hover: pal.danger_soft,
            press: pal.danger_soft,
            ink: pal.danger_text,
            border: None,
        },
    }
}

fn build_button(label: String, kind: ButtonKind, leading: Option<Icon>, pal: &Palette) -> El {
    let st = button_style(kind, pal);
    let mut btn = el()
        .role("button")
        .label(label.clone())
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(34.0)
        .px(12.0)
        .gap(6.0)
        .center()
        .radius(8.0)
        .fill(st.fill);
    if let Some(border) = st.border {
        btn = btn.border(1.0, border);
    }
    btn = btn.hover_fill(st.hover).press_fill(st.press);
    if let Some(glyph) = leading {
        btn = btn.child(crate::icons::icon(glyph, st.ink, 15.0));
    }
    btn.child(text(label).font(TextStyle::new(12.5, 600.0)).color(st.ink))
}

pub fn button(label: impl Into<String>, kind: ButtonKind, pal: &Palette) -> El {
    build_button(label.into(), kind, None, pal)
}

pub fn button_with_icon(
    label: impl Into<String>,
    kind: ButtonKind,
    icon: Icon,
    pal: &Palette,
) -> El {
    build_button(label.into(), kind, Some(icon), pal)
}

pub fn icon_button(icon: Icon, label: &str, pal: &Palette) -> El {
    el().role("button")
        .label(label)
        .help(label)
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .size(34.0, 34.0)
        .center()
        .radius(8.0)
        .fill(Color::TRANSPARENT)
        .hover_fill(pal.surface_2)
        .press_fill(pal.surface_3)
        .child(crate::icons::icon(icon, pal.text_2, 17.0))
}

pub fn badge(label: impl Into<String>, kind: BadgeKind, pal: &Palette) -> El {
    let label: String = label.into();
    let (fill, ink) = match kind {
        BadgeKind::Neutral => (pal.surface_2, pal.text_2),
        BadgeKind::Accent => (pal.accent_soft, pal.accent_text),
        BadgeKind::Success => (pal.success_soft, pal.success_text),
        BadgeKind::Danger => (pal.danger_soft, pal.danger_text),
        BadgeKind::Warning => (pal.warning_soft, pal.warning_text),
        BadgeKind::Info => (pal.info_soft, pal.info_text),
    };
    row()
        .h(20.0)
        .px(7.0)
        .center()
        .radius(6.0)
        .gap(4.0)
        .fill(fill)
        .child(text(label).font(TextStyle::new(10.5, 600.0)).color(ink))
}

pub fn progress_bar(ratio: f32, pal: &Palette) -> El {
    let r = if ratio.is_finite() {
        ratio.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut bar = row().w_full().h(5.0).radius(2.5).fill(pal.surface_3);
    if r > 0.0 {
        bar = bar.child(el().h_full().radius(2.5).fill(pal.accent).grow(r));
    }
    if r < 1.0 {
        let filler = if r > 0.0 { 1.0 - r } else { 1.0 };
        bar = bar.child(el().h_full().grow(filler));
    }
    bar
}

pub fn style_input(el: El, pal: &Palette) -> El {
    el.w_full()
        .h(38.0)
        .px(10.0)
        .radius(9.0)
        .fill(pal.surface)
        .border(1.0, pal.border)
        .focus_border(pal.accent)
        .color(pal.text)
}

pub fn segmented_option(label: impl Into<String>, active: bool, pal: &Palette) -> El {
    let label: String = label.into();
    el().role("button")
        .focusable(true)
        .press_on_return()
        .cursor(Cursor::Pointer)
        .h(30.0)
        .px(11.0)
        .center()
        .radius(7.0)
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
            text(label)
                .font(TextStyle::new(12.0, 600.0))
                .color(if active { pal.text } else { pal.text_2 }),
        )
}
