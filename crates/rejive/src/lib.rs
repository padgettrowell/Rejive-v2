//! Rejive's runtime wiring: the threads of spec §2.3 and the channels between
//! them, and the window (`ui`). `main.rs` puts them together.

pub mod layout;
pub mod log;
pub mod persistence;
pub mod ui;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
    imports: Option<Sender<Vec<PathBuf>>>,
    import_thread: thread::JoinHandle<()>,
    quitting: Arc<AtomicBool>,
}

/// How many Tracks the import thread reads before handing them to the core,
/// so a big folder fills the Queue as it goes.
const IMPORT_BATCH: usize = 100;

/// The import thread: turns dropped and command-line paths into Tracks, off
/// the UI and core threads (spec §2.3), and enqueues them in order.
fn spawn_importer(
    core: Sender<CoreInput>,
    quitting: Arc<AtomicBool>,
) -> (Sender<Vec<PathBuf>>, thread::JoinHandle<()>) {
    let (tx, rx) = crossbeam_channel::unbounded::<Vec<PathBuf>>();
    let thread = thread::Builder::new()
        .name("import".into())
        .spawn(move || {
            for paths in rx {
                let files = rejive_library::expand(&paths);
                for batch in files.chunks(IMPORT_BATCH) {
                    let mut tracks = Vec::with_capacity(batch.len());
                    for file in batch {
                        if quitting.load(Ordering::Relaxed) {
                            return;
                        }
                        tracks.push(rejive_library::read_track(file));
                    }
                    let _ = core.send(CoreInput::Message(Message::Enqueue(tracks)));
                }
            }
        })
        .expect("the import thread starts");
    (tx, thread)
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
    let quitting = Arc::new(AtomicBool::new(false));
    let (imports, import_thread) = spawn_importer(tx.clone(), quitting.clone());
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
        imports: Some(imports),
        import_thread,
        quitting,
    }
}

/// What the UI asks of the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    /// A message for the core.
    Core(Message),
    /// Files and folders to read and append to the Queue.
    Import(Vec<PathBuf>),
}

/// A cloneable way to send commands to the app, for the UI to hold.
#[derive(Clone)]
pub struct Commands(Arc<dyn Fn(Command) + Send + Sync>);

impl Commands {
    /// Commands that go to `send`: the app, or a test.
    pub fn new(send: impl Fn(Command) + Send + Sync + 'static) -> Self {
        Commands(Arc::new(send))
    }

    pub fn send(&self, message: Message) {
        (self.0)(Command::Core(message));
    }

    pub fn import(&self, paths: Vec<PathBuf>) {
        (self.0)(Command::Import(paths));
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

    /// Read these files and folders and append them to the Queue, in order.
    pub fn import(&self, paths: Vec<PathBuf>) {
        if let Some(imports) = &self.imports {
            let _ = imports.send(paths);
        }
    }

    pub fn commands(&self) -> Commands {
        let core = self.core.clone();
        let imports = self.imports.clone();
        Commands::new(move |command| match command {
            Command::Core(m) => {
                let _ = core.send(CoreInput::Message(m));
            }
            Command::Import(paths) => {
                if let Some(imports) = &imports {
                    let _ = imports.send(paths);
                }
            }
        })
    }

    /// Stop every thread and wait for them to finish. An import under way
    /// stops at its next file.
    pub fn quit(mut self) {
        self.quitting.store(true, Ordering::Relaxed);
        drop(self.imports.take());
        let _ = self.import_thread.join();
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
