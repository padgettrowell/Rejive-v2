//! The domain: Queue, Playlists, Library model and Player state, plus the
//! interfaces the other crates implement. Plain Rust with no I/O crates.
//!
//! [`Core`] is a synchronous state machine: [`Core::handle`] takes one
//! [`Message`], updates the state, and calls the interfaces it owns. It never
//! creates threads; the `rejive` binary runs it on the core thread (spec §2.3).

use std::path::{Path, PathBuf};

/// A Track lined up in the Queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueEntry {
    pub path: PathBuf,
    pub title: String,
}

impl QueueEntry {
    /// An entry for a file whose tags haven't been read: titled by its file name.
    pub fn from_path(path: PathBuf) -> Self {
        let title = title_from_path(&path);
        QueueEntry { path, title }
    }
}

fn title_from_path(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlayState {
    Stopped,
    Paused,
    Playing,
}

/// What the UI and media session show about the Player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerState {
    pub current: Option<QueueEntry>,
    pub play_state: PlayState,
}

/// Everything that can happen to the core, in the order it arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Message {
    /// Append these files to the Queue.
    Enqueue(Vec<PathBuf>),
    /// Start or resume the Current Track.
    Play,
    /// Pause the Current Track where it is.
    Pause,
    /// From the engine: the Current Track has played to its end.
    TrackEnded,
    /// From the engine: the Current Track couldn't be played.
    PlaybackError(String),
}

/// A command for the player engine.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayerCommand {
    /// Start playing this file from the beginning.
    Play(PathBuf),
    /// Pause output, keeping the position.
    Pause,
    /// Carry on from where Pause left off.
    Resume,
}

/// The player engine, as the core sees it.
pub trait Player {
    fn send(&mut self, command: PlayerCommand);
}

/// Where the core publishes state changes (the UI, later the media session).
pub trait StateSink {
    fn player_changed(&mut self, state: &PlayerState);
}

pub struct Core<P, S> {
    player: P,
    sink: S,
    queue: Vec<QueueEntry>,
    current: Option<usize>,
    play_state: PlayState,
    /// Whether the engine has the Current Track open, so Play resumes it.
    engine_has_track: bool,
}

impl<P: Player, S: StateSink> Core<P, S> {
    pub fn new(player: P, sink: S) -> Self {
        Core {
            player,
            sink,
            queue: Vec::new(),
            current: None,
            play_state: PlayState::Stopped,
            engine_has_track: false,
        }
    }

    pub fn handle(&mut self, message: Message) {
        match message {
            Message::Enqueue(paths) => {
                let was_empty = self.queue.is_empty();
                self.queue
                    .extend(paths.into_iter().map(QueueEntry::from_path));
                if was_empty && !self.queue.is_empty() {
                    self.current = Some(0);
                    self.play_state = PlayState::Paused;
                }
            }
            Message::Play => {
                if let Some(i) = self.current {
                    if self.engine_has_track {
                        self.player.send(PlayerCommand::Resume);
                    } else {
                        self.player
                            .send(PlayerCommand::Play(self.queue[i].path.clone()));
                        self.engine_has_track = true;
                    }
                    self.play_state = PlayState::Playing;
                }
            }
            Message::TrackEnded | Message::PlaybackError(_) => {
                self.engine_has_track = false;
                self.play_state = PlayState::Stopped;
            }
            Message::Pause => {
                if self.play_state == PlayState::Playing {
                    self.player.send(PlayerCommand::Pause);
                    self.play_state = PlayState::Paused;
                }
            }
        }
        self.publish();
    }

    pub fn player(&self) -> &P {
        &self.player
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    fn publish(&mut self) {
        let state = PlayerState {
            current: self.current.map(|i| self.queue[i].clone()),
            play_state: self.play_state,
        };
        self.sink.player_changed(&state);
    }
}
