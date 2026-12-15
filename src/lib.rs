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

/// Build the Rune application and run it.
pub fn start() {
    #[cfg(target_os = "macos")]
    rune::prewarm_gpu();

    let spec = AppSpec::<app::State> {
        scenes: app::SCENES,
        poll: Some(app::poll),
        fonts: &[include_bytes!(
            "../assets/fonts/NotoSansJP-VariableFont_wght.ttf"
        )],
        families: ("Noto Sans JP", "ui-monospace"),
        ..AppSpec::new(
            "ScratchUploder",
            (1180.0, 760.0),
            || -> app::State { unreachable!() },
            view::view,
        )
    };
    let app = App::new(spec);
    let handle = app.handle();
    let init_handle = handle.clone();
    let ready_handle = handle;
    let app = app.init(move || app::State::new(init_handle));
    let app = app.on_key_capture(app::on_key_capture).on_ready(move |_| {
        ready_handle.update(|s, tx| s.start_bootstrap(tx));
    });
    app.run();
}
