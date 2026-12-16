//! Shared Rune widgets for ScratchUploader, themed with the Hex / OpenCode kit tokens.

use rune::{Color, Cursor, El, Tx, col, el, row, text};
use rune_kit::{Button, ButtonVariant, Checkbox, ControlSize, IconButton, IconButtonVariant};

use crate::app::State;
use crate::theme::{Paint, SECTION, Tone, tone_colors};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ButtonKind {
    Primary,
    Secondary,
    Ghost,
    Danger,
    DangerGhost,
}

/// Build a push button at Hex's size, or a quiet ghost-danger action when the kit has no
/// matching variant.
pub fn button(
    p: Paint,
    key: &str,
    label: impl Into<String>,
    kind: ButtonKind,
    icon: Option<&'static rune::Icon>,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    button_enabled(p, key, label, kind, icon, true, press)
}

/// A [`button`] that keeps its place but is inert while `enabled` is false.
pub fn button_enabled(
    p: Paint,
    key: &str,
    label: impl Into<String>,
    kind: ButtonKind,
    icon: Option<&'static rune::Icon>,
    enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let label: String = label.into();
    if kind == ButtonKind::DangerGhost {
        return danger_ghost_button(p, key, label, icon, enabled, press);
    }
    let variant = match kind {
        ButtonKind::Primary => ButtonVariant::Submit,
        ButtonKind::Secondary => ButtonVariant::Neutral,
        ButtonKind::Ghost => ButtonVariant::Ghost,
        ButtonKind::Danger => ButtonVariant::Danger,
        ButtonKind::DangerGhost => unreachable!(),
    };
    let mut button = Button::new(label).variant(variant).disabled(!enabled);
    if let Some(glyph) = icon {
        button = button.icon(glyph);
    }
    button
        .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx))
        .control_size(ControlSize::Large)
        .build(p.k)
        .px(11.0)
        .radius(p.k.radius.md)
        .key(key)
}

fn danger_ghost_button(
    p: Paint,
    key: &str,
    label: String,
    icon: Option<&'static rune::Icon>,
    enabled: bool,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let k = p.k;
    let c = &k.c;
    let ink = c.danger.fg;
    let mut e = row()
        .key(key)
        .role("button")
        .label(label.clone())
        .focusable(enabled)
        .focus_ring(2.0, 0.0, c.border_focus)
        .press_on_return()
        .h(28.0)
        .px(11.0)
        .gap(6.0)
        .center()
        .radius(k.radius.md)
        .fill(Color::TRANSPARENT);
    if enabled {
        e = e
            .cursor(Cursor::Pointer)
            .hover(c.danger.bg)
            .press(c.danger.border)
            .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx));
    } else {
        e = e.opacity(0.5);
    }
    if let Some(glyph) = icon {
        e = e.child(rune::icon(glyph, 16.0).color(ink).a11y_hidden());
    }
    e.child(
        text(label)
            .key("label")
            .font(k.ty.ui_medium)
            .color(ink)
            .a11y_hidden(),
    )
}

/// A quiet small ghost text action.
pub fn quiet_button(
    p: Paint,
    key: &str,
    label: &str,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    Button::new(label)
        .variant(ButtonVariant::Ghost)
        .control_size(ControlSize::Small)
        .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx))
        .build(p.k)
        .key(key)
}

/// A compact neutral (outlined) icon-only button.
pub fn icon_button(
    p: Paint,
    key: &str,
    icon: &'static rune::Icon,
    label: &str,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    IconButton::new(icon)
        .variant(IconButtonVariant::Neutral)
        .control_size(ControlSize::Large)
        .label(label)
        .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx))
        .build(p.k)
        .key(key)
}

/// A quiet icon-only action (transparent until hovered).
pub fn icon_button_ghost(
    p: Paint,
    key: &str,
    icon: &'static rune::Icon,
    label: &str,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    IconButton::new(icon)
        .variant(IconButtonVariant::Ghost)
        .control_size(ControlSize::Regular)
        .label(label)
        .on_press(move |s: &mut State, tx: &mut Tx| press(s, tx))
        .build(p.k)
        .key(key)
}

/// A small tinted status label, never pressable.
pub fn tone_tag(p: Paint, key: &str, label: impl Into<String>, tone: Tone) -> El {
    let label: String = label.into();
    let (fill, border, ink) = tone_colors(p, tone);
    row()
        .key(key)
        .role("status")
        .label(label.clone())
        .h(18.0)
        .px(6.0)
        .gap(4.0)
        .center()
        .radius(p.k.radius.xs)
        .fill(fill)
        .border(0.5, border)
        .child(
            text(label)
                .key("label")
                .font(p.k.ty.small_medium.lh(12.0))
                .color(ink),
        )
}

/// A square checkbox using the kit's checkbox look; supports checked and mixed states,
/// keyboard focus, Space and Return activation.
pub fn checkbox(
    p: Paint,
    key: &str,
    checked: bool,
    mixed: bool,
    label: &str,
    press: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    Checkbox::new(checked)
        .label(label)
        .hide_label()
        .indeterminate(mixed)
        .on_toggle_tx(move |s: &mut State, tx: &mut Tx| press(s, tx))
        .build(p.k)
        // The label is hidden, so drop the gap the kit leaves for it; otherwise the box sits
        // off-centre wherever it is centred in something.
        .gap(0.0)
        .key(key)
        .press_on_return()
        .cursor(Cursor::Pointer)
}

/// Style a Rune text input as a compact Hex field.
pub fn field(el: El, p: Paint) -> El {
    // The editor draws its line at the top of the box, so the padding has to add up with the
    // field's line height (`FIELD_TEXT`, 18 pt) to the 32 pt box for the text to sit centred.
    el.w_full()
        .h(32.0)
        .py(7.0)
        .px(10.0)
        .radius(p.k.radius.md)
        .fill(p.k.c.layer_02)
        .border(p.hair, p.k.c.border_muted)
        .focus_border(p.k.c.border_focus)
        .color(p.k.c.text_base)
}

/// A hairline divider in the muted border tone.
pub fn hairline(p: Paint, key: &str) -> El {
    el().key(key)
        .h(p.hair)
        .fill(p.k.c.border_muted)
        .a11y_hidden()
}

/// A raised rounded content panel: hairline border, surface fill and the theme's raised
/// elevation shadows.
pub fn panel(p: Paint, key: &str, child: El) -> El {
    let k = p.k;
    let mut surface = col()
        .key(key)
        .radius(k.radius.xl)
        .fill(k.c.surface_base)
        .border(p.hair, k.c.border_muted)
        .padding(p.hair)
        .child(child);
    for shadow in &k.elevation.raised {
        surface = surface.box_shadow(*shadow);
    }
    surface
}

/// A small section/group label.
pub fn section_label(p: Paint, key: &str, title: impl Into<String>) -> El {
    let title: String = title.into();
    text(title)
        .key(key)
        .role("heading")
        .level(2)
        .font(SECTION)
        .color(p.muted())
}
