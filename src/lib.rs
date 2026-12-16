#![forbid(unsafe_code)]

pub mod app;
pub mod archive;
pub mod backend;
pub mod i18n;
pub mod icons;
pub mod model;
pub mod store;
pub mod theme;
pub mod view;

use rune::{App, AppSpec};

static APP_FONTS: [&[u8]; 4] = [
    include_bytes!("../assets/fonts/InterVariable.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
    include_bytes!("../assets/fonts/IBMPlexMono-Medium.ttf"),
    include_bytes!("../assets/fonts/NotoSansJP-VariableFont_wght.ttf"),
];

/// Build the Rune application and run it.
pub fn start() {
    #[cfg(target_os = "macos")]
    rune::prewarm_gpu();

    let spec = AppSpec::<app::State> {
        scenes: app::SCENES,
        poll: Some(app::poll),
        fonts: &APP_FONTS,
        families: ("Inter, Noto Sans JP", "IBM Plex Mono"),
        min_size: Some((980.0, 640.0)),
        ..AppSpec::new(
            "ScratchUploader",
            (1180.0, 760.0),
            || -> app::State { unreachable!() },
            view::view,
        )
    };
    let app = App::new(spec)
        .script_fallback(*b"Hani", "Noto Sans JP")
        .script_fallback(*b"Hrkt", "Noto Sans JP");
    // macOS draws the content under a transparent titlebar. Declaring the band lets the view
    // keep clear of the traffic lights and decide which parts drag the window. Windows and
    // Linux keep their native title bars.
    #[cfg(target_os = "macos")]
    let app = app.titlebar(rune::Titlebar::new(theme::TITLEBAR_H));
    let handle = app.handle();
    let init_handle = handle.clone();
    let ready_handle = handle;
    let app = app.init(move || app::State::new(init_handle));
    let app = app.on_key_capture(app::on_key_capture).on_ready(move |_| {
        ready_handle.update(|s, tx| s.start_bootstrap(tx));
    });
    app.run();
}
