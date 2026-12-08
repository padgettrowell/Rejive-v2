//! The Rejive binary: starts the threads (see `lib.rs`) and draws the UI with Rune.
//!
//! `rejive some.flac` puts the file in the Queue, paused: Rejive never autoplays.

use std::path::PathBuf;

use rejive::log;
use rejive::ui::{self, UiSink};
use rejive_audio::DeviceOutput;
use rejive_core::Message;

fn main() {
    log::init();
    // Rune takes its own flags (`--snap` and so on in debug builds); the rest
    // are paths to enqueue.
    let paths: Vec<PathBuf> = rune::tooling::extra_args()
        .iter()
        .map(PathBuf::from)
        .collect();

    let window = ui::app(Box::new(rejive::layout::MemoryLayoutStore::default()));
    let output = match DeviceOutput::default_device() {
        Ok(output) => output,
        Err(e) => {
            log::write(&format!("no audio output: {e}"));
            std::process::exit(1);
        }
    };
    let app = rejive::start(Box::new(output), UiSink(window.handle()));
    let commands = app.commands();
    let clock = app.clock();
    window
        .handle()
        .update(move |ui, _| ui.connect(commands, Some(clock)));
    if !paths.is_empty() {
        app.send(Message::Enqueue(paths));
    }

    window.run();
    app.quit();
}
