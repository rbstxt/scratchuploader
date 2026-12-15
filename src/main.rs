#![forbid(unsafe_code)]

use rune::{AppSpec, Cx, El, col, text};

fn view(_: &(), _: &mut Cx<()>) -> El {
    col().w_full().h_full().child(text("ScratchUploder"))
}

fn main() {
    rune::run(AppSpec::new("ScratchUploder", (1180.0, 760.0), || (), view));
}
