//! ScratchUploder's own visual language: warm neutral surfaces, a Scratch-orange accent for
//! selection and identity, and high-contrast monochrome primary actions.

use rune::Color;
use rune::color;

fn hx(hex: &str) -> Color {
    color::hex(hex).expect("palette colours are valid hex literals")
}

/// Every colour the views use, resolved for light or dark appearance.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    /// Window background.
    pub bg: Color,
    /// Sidebar / secondary surfaces.
    pub bg_soft: Color,
    /// Cards, inputs, modals.
    pub surface: Color,
    /// Hovered rows, secondary buttons, wells.
    pub surface_2: Color,
    /// Pressed fills.
    pub surface_3: Color,
    pub border: Color,
    pub border_strong: Color,
    pub text: Color,
    pub text_2: Color,
    pub text_3: Color,
    /// Brand accent used for fills, rings and icons.
    pub accent: Color,
    pub accent_hover: Color,
    /// Accent colour that is readable as small text on soft accents.
    pub accent_text: Color,
    pub accent_soft: Color,
    /// Primary button fill and its ink.
    pub primary: Color,
    pub primary_hover: Color,
    pub primary_press: Color,
    pub on_primary: Color,
    pub danger: Color,
    pub danger_hover: Color,
    pub danger_text: Color,
    pub danger_soft: Color,
    pub success: Color,
    pub success_text: Color,
    pub success_soft: Color,
    pub warning: Color,
    pub warning_text: Color,
    pub warning_soft: Color,
    pub info: Color,
    pub info_text: Color,
    pub info_soft: Color,
    pub overlay: Color,
    pub shadow: Color,
    pub dark: bool,
}

impl Palette {
    pub fn new(dark: bool) -> Self {
        if dark {
            Self {
                bg: hx("#111317"),
                bg_soft: hx("#16191E"),
                surface: hx("#1B1F25"),
                surface_2: hx("#232830"),
                surface_3: hx("#2C323C"),
                border: hx("#2A3039"),
                border_strong: hx("#3B4450"),
                text: hx("#F2F4F7"),
                text_2: hx("#A5AEBB"),
                text_3: hx("#727D8C"),
                accent: hx("#FF8A3D"),
                accent_hover: hx("#FF9D5C"),
                accent_text: hx("#FFB27D"),
                accent_soft: hx("#33231A"),
                primary: hx("#F2F4F7"),
                primary_hover: hx("#FFFFFF"),
                primary_press: hx("#D8DEE6"),
                on_primary: hx("#14171B"),
                danger: hx("#F06A6A"),
                danger_hover: hx("#F58585"),
                danger_text: hx("#FF9B9B"),
                danger_soft: hx("#34201F"),
                success: hx("#3DBE7E"),
                success_text: hx("#7ADFA9"),
                success_soft: hx("#172B21"),
                warning: hx("#E5A83B"),
                warning_text: hx("#F3C574"),
                warning_soft: hx("#302616"),
                info: hx("#6FA2FF"),
                info_text: hx("#9DBEFF"),
                info_soft: hx("#1A2438"),
                overlay: Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.62,
                },
                shadow: Color {
                    r: 0.0,
                    g: 0.0,
                    b: 0.0,
                    a: 0.55,
                },
                dark: true,
            }
        } else {
            Self {
                bg: hx("#F4F5F7"),
                bg_soft: hx("#FAFAFB"),
                surface: hx("#FFFFFF"),
                surface_2: hx("#F0F2F5"),
                surface_3: hx("#E5E8ED"),
                border: hx("#E2E5EA"),
                border_strong: hx("#CBD1D9"),
                text: hx("#191C20"),
                text_2: hx("#59616D"),
                text_3: hx("#8A929E"),
                accent: hx("#F26A1B"),
                accent_hover: hx("#DC5A0F"),
                accent_text: hx("#B4490A"),
                accent_soft: hx("#FFF1E7"),
                primary: hx("#1B1F24"),
                primary_hover: hx("#2C333B"),
                primary_press: hx("#0F1215"),
                on_primary: hx("#FFFFFF"),
                danger: hx("#D93A3A"),
                danger_hover: hx("#BF2E2E"),
                danger_text: hx("#B62A2A"),
                danger_soft: hx("#FDECEC"),
                success: hx("#1F8A52"),
                success_text: hx("#176B3F"),
                success_soft: hx("#E7F6EE"),
                warning: hx("#B7791F"),
                warning_text: hx("#8E5C12"),
                warning_soft: hx("#FFF6E5"),
                info: hx("#2F6FED"),
                info_text: hx("#2356BF"),
                info_soft: hx("#EAF1FE"),
                overlay: Color {
                    r: 0.05,
                    g: 0.07,
                    b: 0.09,
                    a: 0.42,
                },
                shadow: Color {
                    r: 0.05,
                    g: 0.07,
                    b: 0.09,
                    a: 0.18,
                },
                dark: false,
            }
        }
    }
}

/// Colour for a project card's placeholder tile, stable per project id.
pub fn placeholder_hue(id: u64) -> f32 {
    ((id.wrapping_mul(47) + 18) % 360) as f32
}
