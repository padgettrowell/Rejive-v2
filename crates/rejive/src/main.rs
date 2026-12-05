//! The Rejive binary: wires the crates together and draws the UI with Rune.

use rune::tok::{self, type_};
use rune::{AppSpec, Cx, El, col, text};

#[derive(Default)]
struct State;

fn view(_: &State, _: &mut Cx<State>) -> El {
    let t = tok::theme(true);
    col()
        .w_full()
        .h_full()
        .center()
        .fill(t.bg)
        .child(text("Nothing playing").font(type_::TITLE).color(t.text))
}

fn main() {
    rune::run(AppSpec::new("Rejive", (340.0, 480.0), State::default, view));
}
