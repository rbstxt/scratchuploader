//! ScratchUploader's visual language: the Anomaly Hex / OpenCode design system.
//!
//! Colours, type and radii come from `rune_theme_opencode::kit(dark)`; views read them through
//! [`Paint`] and the shared type constants below.

use std::sync::OnceLock;

use rune::{Color, TextStyle};
use rune_kit::{CheckboxColors, Kit};

/// The OpenCode kit with ScratchUploader's few overrides.
///
/// A checked checkbox in the stock kit is a pale grey box with a grey tick, which reads like a
/// disabled control next to a list of rows. Here it is an ink-filled box with an inverted tick,
/// matching the primary button, so a selection is obvious at a glance.
fn app_kit(dark: bool) -> &'static Kit {
    static KITS: [[OnceLock<Kit>; 2]; 2] = [const { [const { OnceLock::new() }; 2] }; 2];
    let srgb = rune::theme::blends_srgb();
    KITS[dark as usize][srgb as usize].get_or_init(|| {
        let mut k = rune_theme_opencode::kit(dark).clone();
        let ink = k.c.text_base;
        k.metrics.checkbox = Some(CheckboxColors {
            fill: ink,
            border: ink,
            mark: k.c.layer_01,
            unchecked_border: Some(k.c.std_border),
            ..CheckboxColors::kit(&k)
        });
        k
    })
}

/// Pane, modal and card titles.
pub const DISPLAY: TextStyle = TextStyle::new(18.0, 600.0).lh(24.0).tracking(-0.3);
/// Detail hero and login titles.
pub const HEADLINE: TextStyle = TextStyle::new(22.0, 600.0).lh(28.0).tracking(-0.3);
/// Body copy.
pub const BODY: TextStyle = TextStyle::new(14.0, 400.0).lh(21.0);
/// Row descriptions and secondary copy.
pub const DESCRIPTION: TextStyle = TextStyle::new(12.0, 440.0).lh(16.0);
/// Timestamps, counts and compact metadata.
pub const META: TextStyle = TextStyle::new(11.0, 440.0).lh(14.0);
/// List row titles.
pub const ROW_TITLE: TextStyle = TextStyle::new(13.0, 440.0).lh(20.0);
/// List row titles when selected.
pub const ROW_TITLE_SELECTED: TextStyle = TextStyle::new(13.0, 530.0).lh(20.0);
/// Section and group labels.
pub const SECTION: TextStyle = TextStyle::new(11.0, 530.0).lh(14.0);
/// Text inside input fields. The line height is fixed so the field's padding can centre it
/// exactly: 32 pt field = 7 + 18 + 7, 28 pt search box = 5 + 18 + 5.
pub const FIELD_TEXT: TextStyle = TextStyle::new(13.0, 400.0).lh(18.0);
/// Labels and strong inline copy.
pub const STRONG: TextStyle = TextStyle::new(13.0, 530.0).lh(20.0);

/// Left sidebar width.
pub const SIDEBAR_W: f32 = 208.0;
/// Sidebar nav row height.
pub const NAV_H: f32 = 32.0;
/// Pane header height.
pub const HEADER_H: f32 = 56.0;
/// Width of the detail inspector beside the project list.
pub const INSPECTOR_W: f32 = 320.0;
/// Two-line list item height.
pub const ITEM_H: f32 = 56.0;
/// Standard field height.
pub const FIELD_H: f32 = 30.0;
/// Inset of the raised content panel from the window edge.
pub const PANEL_INSET: f32 = 8.0;

/// Everything a shared widget needs to paint itself for one appearance.
#[derive(Clone, Copy)]
pub struct Paint {
    pub k: &'static Kit,
    pub dark: bool,
    pub hair: f32,
    /// Height of the band at the top of the window that the macOS traffic lights sit in, or 0
    /// where the window keeps its native title bar.
    pub top_inset: f32,
}

/// Height of the titlebar band the app draws on macOS. The traffic lights sit centred in it.
pub const TITLEBAR_H: f32 = 40.0;

impl Paint {
    pub fn new(dark: bool, scale: f32) -> Self {
        let scale = if scale.is_finite() && scale > 0.0 {
            scale
        } else {
            1.0
        };
        Self {
            k: app_kit(dark),
            dark,
            hair: 1.0 / scale.max(0.25),
            top_inset: 0.0,
        }
    }

    /// Reserve the macOS titlebar band when the traffic lights are drawn over the content.
    pub fn with_titlebar(mut self, traffic_lights_inset: f32) -> Self {
        self.top_inset = if traffic_lights_inset > 0.0 {
            TITLEBAR_H
        } else {
            0.0
        };
        self
    }

    pub fn text(self) -> Color {
        self.k.c.text_base
    }

    /// The window itself, behind the sidebar and the content panel: flat black in dark, the
    /// kit's flat base in light. No gradients.
    pub fn window_bg(self) -> Color {
        if self.dark {
            Color::BLACK
        } else {
            self.k.c.bg_base
        }
    }

    pub fn muted(self) -> Color {
        self.k.c.text_muted
    }

    pub fn faint(self) -> Color {
        self.k.c.text_faint
    }

    /// A persistent selection is one step past hover (Hex's selection tone).
    pub fn selection(self) -> Color {
        self.k.c.pressed
    }

    pub fn danger(self) -> Color {
        self.k.c.danger.fg
    }

    pub fn success(self) -> Color {
        self.k.c.success.fg
    }

    pub fn warning(self) -> Color {
        self.k.c.warning.fg
    }

    pub fn accent(self) -> Color {
        self.k.c.text_accent
    }

    /// Applies tabular numerals (`'tnum' 1`) so stacked or changing digits stay aligned.
    pub fn tabular(self, s: TextStyle) -> TextStyle {
        s.features("'tnum' 1")
    }

    pub fn row_title(self, selected: bool) -> TextStyle {
        if selected {
            ROW_TITLE_SELECTED
        } else {
            ROW_TITLE
        }
    }
}

/// Semantic tint for status tags and small badges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

/// `(fill, border, ink)` for a tone, from the status triples of the active kit.
pub fn tone_colors(p: Paint, tone: Tone) -> (Color, Color, Color) {
    let c = &p.k.c;
    let state = match tone {
        Tone::Neutral => return (c.layer_02, c.border_base, c.text_muted),
        Tone::Accent => &c.info,
        Tone::Success => &c.success,
        Tone::Warning => &c.warning,
        Tone::Danger => &c.danger,
    };
    (state.bg, state.border, state.fg)
}

/// Colour for a project tile's placeholder art, stable per project id.
pub fn placeholder_hue(id: u64) -> f32 {
    ((id.wrapping_mul(47) + 18) % 360) as f32
}
