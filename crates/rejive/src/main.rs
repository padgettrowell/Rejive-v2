//! The Rejive binary: opens the database, starts the threads (see `lib.rs`) and
//! draws the UI with Rune.
//!
//! `rejive some.flac` puts the file in the Queue, paused: Rejive never autoplays.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

use rejive::layout::SettingsLayoutStore;
use rejive::persistence::DatabaseStore;
use rejive::ui::{self, UiSink};
use rejive::{Commands, log};
use rejive_audio::DeviceOutput;
use rejive_core::Message;
use rejive_library::{Database, Notice, Os, locations};
use rune::MessageDialog;

fn main() {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(PathBuf::from));
    let places = locations(
        Os::current(),
        |key| std::env::var_os(key),
        exe_dir.as_deref(),
    );
    log::init(places.as_ref().map(|p| p.data.clone()));
    rejive_audio::log_to(log::write);
    let Some(places) = places else {
        fail("Rejive couldn't find your user folders to keep its database in.");
    };
    let opened = match Database::open(&places.data) {
        Ok(opened) => opened,
        Err(e) => fail(&format!("Rejive couldn't open its database.\n\n{e}")),
    };
    if let Some(Notice::Corrupt { kept_as }) = &opened.notice {
        log::write(&format!(
            "database unreadable; kept as {}",
            kept_as.display()
        ));
        MessageDialog::warning("Rejive's database couldn't be read")
            .detail(format!(
                "It was kept as {} and a fresh one was started.",
                kept_as.display()
            ))
            .show();
    }
    let saved = rejive::persistence::saved(&opened.database);
    let settings = opened.database.settings().unwrap_or_else(|e| {
        log::write(&format!("couldn't read settings: {e}"));
        Default::default()
    });
    // A failed write goes to the core (spec §2.3), once the core is running.
    let core: Arc<OnceLock<Commands>> = Arc::default();
    let writer = opened.database.into_writer({
        let core = core.clone();
        move |e| {
            log::write(&format!("save failed: {e}"));
            if let Some(core) = core.get() {
                core.send(Message::SaveFailed(e));
            }
        }
    });

    // Rune takes its own flags (`--snap` and so on in debug builds); the rest
    // are paths to enqueue.
    let paths: Vec<PathBuf> = rune::tooling::extra_args()
        .iter()
        .map(PathBuf::from)
        .collect();

    let window = ui::app(Box::new(SettingsLayoutStore::new(
        &settings,
        writer.saver(),
    )));
    let output = match DeviceOutput::default_device() {
        Ok(output) => output,
        Err(e) => {
            log::write(&format!("no audio output: {e}"));
            std::process::exit(1);
        }
    };
    let app = rejive::start(
        Box::new(output),
        UiSink(window.handle()),
        DatabaseStore::new(writer.saver()),
        saved,
    );
    let commands = app.commands();
    let _ = core.set(commands.clone());
    let clock = app.clock();
    window
        .handle()
        .update(move |ui, _| ui.connect(commands, Some(clock)));
    if !paths.is_empty() {
        app.import(paths);
    }

    window.run();
    app.quit();
    // Every change already sent is saved before the database closes.
    drop(writer);
}

/// Tell the user why Rejive can't start, then stop.
fn fail(message: &str) -> ! {
    log::write(message);
    MessageDialog::error("Rejive can't start")
        .detail(message)
        .show();
    std::process::exit(1);
}
