//! ScratchUploader's icon set: OpenCode's vector catalog plus a few custom 16 pt glyphs, and the
//! monochrome gradient brand mark.

use rune::{El, Icon, el};

use crate::theme::Paint;

pub static SEARCH: &Icon = &rune_theme_opencode::icons::MAGNIFYING_GLASS;
pub static REFRESH: &Icon = &rune_theme_opencode::icons::REFRESH;
pub static DOWNLOAD: &Icon = &rune_theme_opencode::icons::DOWNLOAD;
pub static ARCHIVE: &Icon = &rune_theme_opencode::icons::ARCHIVE;
pub static TRASH: &Icon = &rune_theme_opencode::icons::TRASH;
pub static RESTORE: &Icon = &rune_theme_opencode::icons::RESET;
pub static EXTERNAL: &Icon = &rune_theme_opencode::icons::ARROW_UP_RIGHT;
pub static GLOBE: &Icon = &rune_theme_opencode::icons::GLOBE;
pub static LOCK: &Icon = &rune_theme_opencode::icons::LOCK;
pub static SETTINGS: &Icon = &rune_theme_opencode::icons::SETTINGS_GEAR;
pub static PLUS: &Icon = &rune_theme_opencode::icons::PLUS;
pub static CLOSE: &Icon = &rune_theme_opencode::icons::CLOSE;
pub static CHECK: &Icon = &rune_theme_opencode::icons::CHECK;
pub static CHEVRON_DOWN: &Icon = &rune_theme_opencode::icons::CHEVRON_DOWN;
pub static CHEVRON_RIGHT: &Icon = &rune_theme_opencode::icons::CHEVRON_RIGHT;
pub static FOLDER: &Icon = &rune_theme_opencode::icons::FOLDER;
pub static INFO: &Icon = &rune_theme_opencode::icons::INFO;
pub static WARNING: &Icon = &rune_theme_opencode::icons::WARNING;
pub static EYE: &Icon = &rune_theme_opencode::icons::EYE;
pub static EYE_OFF: &Icon = &rune_theme_opencode::icons::OUTLINE_EYE_SLASH;
pub static PENCIL: &Icon = &rune_theme_opencode::icons::EDIT;
pub static MORE: &Icon = &rune_theme_opencode::icons::OUTLINE_DOTS;

static UPLOAD_GLYPH: Icon = Icon {
    name: "su-upload",
    view: 16.0,
    body: r#"<path d="M8 10.5V2.5M4.75 5.75L8 2.5L11.25 5.75M2.5 10.5V12.5C2.5 13.0523 2.94772 13.5 3.5 13.5H12.5C13.0523 13.5 13.5 13.0523 13.5 12.5V10.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static UPLOAD: &Icon = &UPLOAD_GLYPH;

static HISTORY_GLYPH: Icon = Icon {
    name: "su-history",
    view: 16.0,
    body: r#"<path d="M2.5 8A5.5 5.5 0 1 0 4.11 4.11L2.5 5.5M2.5 2.75V5.5H5.25M8 5.25V8.25L10.25 9.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static HISTORY: &Icon = &HISTORY_GLYPH;

static USER_GLYPH: Icon = Icon {
    name: "su-user",
    view: 16.0,
    body: r#"<path d="M8 7.5A2.75 2.75 0 1 0 8 2A2.75 2.75 0 0 0 8 7.5ZM2.75 13.75C2.75 11.1 5.1 9.5 8 9.5C10.9 9.5 13.25 11.1 13.25 13.75" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static USER: &Icon = &USER_GLYPH;

static HEART_GLYPH: Icon = Icon {
    name: "su-heart",
    view: 16.0,
    body: r#"<path d="M8 13.5C8 13.5 2.25 10.1 2.25 6.35C2.25 4.45 3.7 3 5.5 3C6.55 3 7.45 3.5 8 4.25C8.55 3.5 9.45 3 10.5 3C12.3 3 13.75 4.45 13.75 6.35C13.75 10.1 8 13.5 8 13.5Z" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static HEART: &Icon = &HEART_GLYPH;

static REMIX_GLYPH: Icon = Icon {
    name: "su-remix",
    view: 16.0,
    body: r#"<path d="M2 4.5H5L11 11.5H14M11 9.5L14 11.5L11 13.5M2 11.5H5L11 4.5H14M11 2.5L14 4.5L11 6.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static REMIX: &Icon = &REMIX_GLYPH;

static SORT_GLYPH: Icon = Icon {
    name: "su-sort",
    view: 16.0,
    body: r#"<path d="M5 13V3M2.5 5.5L5 3L7.5 5.5M11 3V13M8.5 10.5L11 13L13.5 10.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static SORT: &Icon = &SORT_GLYPH;

static SORT_ASC_GLYPH: Icon = Icon {
    name: "su-sort-asc",
    view: 16.0,
    body: r#"<path d="M8 13V3M4.5 6.5L8 3L11.5 6.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
/// Ascending sort direction (arrow up).
pub static SORT_ASC: &Icon = &SORT_ASC_GLYPH;

static SORT_DESC_GLYPH: Icon = Icon {
    name: "su-sort-desc",
    view: 16.0,
    body: r#"<path d="M8 3V13M4.5 9.5L8 13L11.5 9.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
/// Descending sort direction (arrow down).
pub static SORT_DESC: &Icon = &SORT_DESC_GLYPH;

static LOGOUT_GLYPH: Icon = Icon {
    name: "su-logout",
    view: 16.0,
    body: r#"<path d="M6 2.5H3.5C2.94772 2.5 2.5 2.94772 2.5 3.5V12.5C2.5 13.0523 2.94772 13.5 3.5 13.5H6M10 11L13.5 8L10 5M6.5 8H13.5" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>"#,
};
pub static LOGOUT: &Icon = &LOGOUT_GLYPH;

/// The ScratchUploader brand mark: a rounded monochrome gradient tile with an upload glyph.
/// Dark uses a silver gradient with a deep-ink glyph; light uses an ink gradient with a
/// surface-coloured glyph.
pub fn brand_mark(size: f32, p: Paint) -> El {
    let c = &p.k.c;
    let (top, bottom) = (c.text_base, c.text_muted);
    let glyph = if p.dark { c.bg_base } else { c.surface_base };
    let extent = if size.is_finite() && size > 0.0 {
        size
    } else {
        24.0
    };
    el().size(extent, extent)
        .radius((extent * 0.26).round())
        .fill(top)
        .linear_gradient(0.9, [(0.0, top), (1.0, bottom)])
        .center()
        .child(
            rune::icon(UPLOAD, (extent * 0.52).round())
                .color(glyph)
                .a11y_hidden(),
        )
        .a11y_hidden()
}
