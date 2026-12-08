//! The core's [`Persistence`], kept in the database: the Queue in
//! `queue_entry`, the Player in `setting` rows (spec §5.3), and read back once
//! at launch (spec §5.5).

use std::collections::HashMap;
use std::time::Duration;

use rejive_core::{Persistence, QueueEntry, Saved, SavedEntry, SavedPlayer};
use rejive_library::{Database, Saver};

const CURRENT: &str = "player.current";
const POSITION: &str = "player.position";
const VOLUME: &str = "player.volume";
const RANDOM: &str = "player.random";

/// Saves through the database writer; the core never waits.
pub struct DatabaseStore(Saver);

impl DatabaseStore {
    pub fn new(saver: Saver) -> Self {
        DatabaseStore(saver)
    }
}

impl Persistence for DatabaseStore {
    fn save_queue(&mut self, queue: &[QueueEntry]) {
        self.0.save_queue(
            queue
                .iter()
                .map(|e| SavedEntry {
                    path: e.path.clone(),
                    title: e.title.clone(),
                })
                .collect(),
        );
    }

    fn save_player(&mut self, player: &SavedPlayer) {
        let current = player.current.map_or(String::new(), |i| i.to_string());
        let position = player.position.as_millis().to_string();
        let volume = player.volume.to_string();
        let random = player.random.to_string();
        self.0.set_settings([
            (CURRENT, current.as_str()),
            (POSITION, position.as_str()),
            (VOLUME, volume.as_str()),
            (RANDOM, random.as_str()),
        ]);
    }
}

/// Saves nothing: for running without a database.
pub struct Forget;

impl Persistence for Forget {
    fn save_queue(&mut self, _: &[QueueEntry]) {}
    fn save_player(&mut self, _: &SavedPlayer) {}
}

/// What was saved last time, read at launch. Anything unreadable falls back
/// to its default rather than stopping Rejive.
pub fn saved(database: &Database) -> Saved {
    let queue = database.queue().unwrap_or_else(|e| {
        crate::log::write(&format!("couldn't read the Queue: {e}"));
        Vec::new()
    });
    let settings = database.settings().unwrap_or_else(|e| {
        crate::log::write(&format!("couldn't read settings: {e}"));
        HashMap::new()
    });
    Saved {
        queue,
        player: player_from(&settings),
    }
}

fn player_from(settings: &HashMap<String, String>) -> SavedPlayer {
    let read = |key: &str| settings.get(key).map(String::as_str);
    let defaults = SavedPlayer::default();
    SavedPlayer {
        current: read(CURRENT).and_then(|v| v.parse().ok()),
        position: read(POSITION)
            .and_then(|v| v.parse().ok())
            .map_or(Duration::ZERO, Duration::from_millis),
        volume: read(VOLUME)
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.volume),
        random: read(RANDOM)
            .and_then(|v| v.parse().ok())
            .unwrap_or(defaults.random),
    }
}
