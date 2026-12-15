//! Small stroke icons drawn as vectors (no icon font, no missing-glyph boxes).

use rune::{Color, El, LineCap, Shape, canvas};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Search,
    Refresh,
    Upload,
    Download,
    Archive,
    Trash,
    Restore,
    External,
    Globe,
    Lock,
    History,
    Sliders,
    User,
    Plus,
    Close,
    Check,
    ChevronDown,
    ChevronRight,
    Folder,
    Info,
    Warning,
    Eye,
    Heart,
    Remix,
    Pencil,
    Sort,
    Dot,
}

fn path(icon: Icon) -> &'static str {
    match icon {
        Icon::Search => "M11 4a7 7 0 1 0 0 14a7 7 0 0 0 0-14M20 20l-4.2-4.2",
        Icon::Refresh => "M20 11a8 8 0 0 0-14.6-4.2M4 4v4h4M4 13a8 8 0 0 0 14.6 4.2M20 20v-4h-4",
        Icon::Upload => "M12 16V4M7 9l5-5 5 5M4 17v2a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-2",
        Icon::Download => "M12 4v12M7 11l5 5 5-5M4 17v2a1 1 0 0 0 1 1h14a1 1 0 0 0 1-1v-2",
        Icon::Archive => "M4 5h16v4H4zM6 9v9a1 1 0 0 0 1 1h10a1 1 0 0 0 1-1V9M10 13h4",
        Icon::Trash => {
            "M4 7h16M9 7V5a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2M6 7l1 12a1 1 0 0 0 1 1h8a1 1 0 0 0 1-1l1-12M10 11v5M14 11v5"
        }
        Icon::Restore => "M4 4v5h5M4.6 9A8 8 0 1 1 5 15.2",
        Icon::External => {
            "M8 16 16 8M9 8h7v7M6 5h12a1 1 0 0 1 1 1v12a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V6a1 1 0 0 1 1-1Z"
        }
        Icon::Globe => {
            "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18ZM3 12h18M12 3c2.5 2.5 3.5 5.5 3.5 9s-1 6.5-3.5 9c-2.5-2.5-3.5-5.5-3.5-9s1-6.5 3.5-9Z"
        }
        Icon::Lock => {
            "M7 11V8a5 5 0 0 1 10 0v3M6 11h12a1 1 0 0 1 1 1v7a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1v-7a1 1 0 0 1 1-1Z"
        }
        Icon::History => "M12 7v5l3 2M4 4v5h5M4.7 9A8 8 0 1 1 5 15.3",
        Icon::Sliders => "M4 7h10M18 7h2M4 17h2M10 17h10M16 4v6M8 14v6",
        Icon::User => "M12 12a4 4 0 1 0 0-8a4 4 0 0 0 0 8ZM5 20a7 7 0 0 1 14 0",
        Icon::Plus => "M12 5v14M5 12h14",
        Icon::Close => "M6 6l12 12M18 6 6 18",
        Icon::Check => "M5 12.5l4.5 4.5L19 7",
        Icon::ChevronDown => "M6 9l6 6 6-6",
        Icon::ChevronRight => "M9 6l6 6-6 6",
        Icon::Folder => {
            "M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V7Z"
        }
        Icon::Info => "M12 3a9 9 0 1 0 0 18a9 9 0 0 0 0-18ZM12 11v5M12 8h.01",
        Icon::Warning => "M12 4 2.5 20h19L12 4ZM12 10v4M12 17h.01",
        Icon::Eye => {
            "M2 12s3.5-6 10-6 10 6 10 6-3.5 6-10 6S2 12 2 12ZM12 9a3 3 0 1 0 0 6a3 3 0 0 0 0-6Z"
        }
        Icon::Heart => "M12 20s-7-4.5-7-9.5A4 4 0 0 1 12 7a4 4 0 0 1 7 3.5C19 15.5 12 20 12 20Z",
        Icon::Remix => "M4 7h4l8 10h4M16 3l4 4-4 4M4 17h4l2-2.5M16 13l4 4-4 4",
        Icon::Pencil => "M4 20h4L19 9l-4-4L4 16v4ZM13.5 6.5l4 4",
        Icon::Sort => "M7 4v16M4 7l3-3 3 3M17 20V4M14 17l3 3 3-3",
        Icon::Dot => "M12 12h.01",
    }
}

pub fn icon(icon: Icon, color: Color, size: f32) -> El {
    let shape =
        Shape::new()
            .view_box(24.0, 24.0)
            .stroke_svg(path(icon), 1.9, LineCap::Round, color);
    canvas(shape).size(size, size).shrink()
}

/// Filled rounded brand mark (app icon).
pub fn brand_mark(size: f32, dark: bool) -> El {
    let bg = if dark { "#FF8A3D" } else { "#F26A1B" };
    let fg = "#FFFFFF";
    let bg_c = rune::color::hex(bg).unwrap();
    let fg_c = rune::color::hex(fg).unwrap();
    let inner = size * 0.52;
    rune::el()
        .size(size, size)
        .radius(size * 0.28)
        .linear_gradient(
            2.2,
            [(0.0, bg_c.brightness(1.08)), (1.0, bg_c.brightness(0.9))],
        )
        .center()
        .child(icon(Icon::Upload, fg_c, inner))
}
