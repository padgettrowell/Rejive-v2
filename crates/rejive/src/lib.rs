//! Rejive's runtime wiring: the threads of spec §2.3 and the channels between
//! them, and the window (`ui`). `main.rs` puts them together.

pub mod layout;
pub mod log;
pub mod persistence;
pub mod ui;

use std::sync::Arc;
use std::thread;

use crossbeam_channel::Sender;
use rejive_audio::{AudioOutput, Engine, PlayClock};
use rejive_core::{Core, Message, Persistence, Saved, StateSink};

/// What the core thread takes: domain messages, plus the order to stop.
enum CoreInput {
    Message(Message),
    Quit,
}

/// The running app. Commands go in with [`App::send`]; [`App::quit`] stops it.
pub struct App {
    core: Sender<CoreInput>,
    clock: PlayClock,
    core_thread: thread::JoinHandle<()>,
}

/// Start the core and engine threads. The engine plays into `output`, Player
/// states are published to `sink` from the core thread, and changes are saved
/// to `store`. The core starts from `saved`: the last launch's Queue, paused.
pub fn start(
    output: Box<dyn AudioOutput>,
    sink: impl StateSink + Send + 'static,
    store: impl Persistence + Send + 'static,
    saved: Saved,
) -> App {
    let (tx, rx) = crossbeam_channel::unbounded();
    let reports = tx.clone();
    // The engine reports into the same channel as everything else, so the core
    // handles every event in the order it arrived.
    let engine = Engine::spawn(output, move |m| {
        if let Message::PlaybackError(e) = &m {
            log::write(&format!("playback error: {e}"));
        }
        let _ = reports.send(CoreInput::Message(m));
    });
    let clock = engine.clock();
    let core_thread = thread::Builder::new()
        .name("core".into())
        .spawn(move || {
            let mut core = Core::new(engine, sink, store, random_seed());
            core.restore(saved);
            for input in rx {
                match input {
                    CoreInput::Message(m) => core.handle(m),
                    CoreInput::Quit => {
                        // The final position is saved before anything stops.
                        core.handle(Message::Quit);
                        break;
                    }
                }
            }
            // Dropping the core drops the engine handle, which stops and joins
            // the engine thread.
        })
        .expect("the core thread starts");
    App {
        core: tx,
        clock,
        core_thread,
    }
}

/// A cloneable way to send messages to the core, for the UI to hold.
#[derive(Clone)]
pub struct Commands(Arc<dyn Fn(Message) + Send + Sync>);

impl Commands {
    /// Commands that go to `send`: the core, or a test.
    pub fn new(send: impl Fn(Message) + Send + Sync + 'static) -> Self {
        Commands(Arc::new(send))
    }

    pub fn send(&self, message: Message) {
        (self.0)(message);
    }
}

impl App {
    pub fn send(&self, message: Message) {
        let _ = self.core.send(CoreInput::Message(message));
    }

    /// The play position, for the UI to read as it draws.
    pub fn clock(&self) -> PlayClock {
        self.clock.clone()
    }

    pub fn commands(&self) -> Commands {
        let core = self.core.clone();
        Commands::new(move |m| {
            let _ = core.send(CoreInput::Message(m));
        })
    }

    /// Stop every thread and wait for them to finish.
    pub fn quit(self) {
        let _ = self.core.send(CoreInput::Quit);
        let _ = self.core_thread.join();
    }
}

/// A different seed each run, so Random differs from one launch to the next.
fn random_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64)
}
