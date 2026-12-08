//! The domain: Queue, Playlists, Library model and Player state, plus the
//! interfaces the other crates implement. Plain Rust with no I/O crates.
//!
//! [`Core`] is a synchronous state machine: [`Core::handle`] takes one
//! [`Message`], updates the state, and calls the interfaces it owns. It never
//! creates threads; the `rejive` binary runs it on the core thread (spec §2.3).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

/// Identifies one entry in the Queue. The same file can be queued twice, so the
/// core and the engine name entries, not paths. Ids start at 1, in enqueue order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntryId(pub u64);

/// A Track: its file and the tags shown for it, as read when it was queued
/// (spec §4.2), or as cached in the Queue and Playlists (spec §5.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    /// `None` when the file couldn't be read.
    pub duration: Option<Duration>,
}

impl Track {
    /// A Track whose tags haven't been read: titled by its file name.
    pub fn from_path(path: PathBuf) -> Self {
        Track {
            title: title_from_path(&path),
            path,
            artist: String::new(),
            album: String::new(),
            duration: None,
        }
    }
}

/// A Track lined up in the Queue.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueEntry {
    pub id: EntryId,
    pub path: PathBuf,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration: Option<Duration>,
    /// The file has gone: the entry stays in the Queue but is skipped.
    pub missing: bool,
}

impl QueueEntry {
    pub fn new(id: EntryId, track: Track) -> Self {
        QueueEntry {
            id,
            path: track.path,
            title: track.title,
            artist: track.artist,
            album: track.album,
            duration: track.duration,
            missing: false,
        }
    }

    /// An entry for a file whose tags haven't been read: titled by its file name.
    pub fn from_path(id: EntryId, path: PathBuf) -> Self {
        QueueEntry::new(id, Track::from_path(path))
    }

    /// The Track this entry plays.
    pub fn track(&self) -> Track {
        Track {
            path: self.path.clone(),
            title: self.title.clone(),
            artist: self.artist.clone(),
            album: self.album.clone(),
            duration: self.duration,
        }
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
#[derive(Clone, Debug, PartialEq)]
pub struct PlayerState {
    pub current: Option<QueueEntry>,
    pub play_state: PlayState,
    /// The volume slider's setting, 0.0 to 1.0.
    pub volume: f32,
    pub random: bool,
}

/// What happens to the Current Track's audio on its way to the device: the
/// line under the Player (spec §3.4), such as `MP3 320 → 48 kHz (resampled)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalPath {
    /// The codec, or for uncompressed audio the file type: FLAC, MP3, WAV…
    pub format: String,
    pub quality: Quality,
    /// The Track's sample rate.
    pub rate: u32,
    /// The rate the device plays at.
    pub output_rate: u32,
}

/// How much of the original a Track's file keeps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    /// Every sample, at this bit depth if the file says.
    Lossless { bits: Option<u32> },
    /// Compressed, at this average bitrate in kbit/s if known.
    Lossy { kbps: Option<u32> },
}

impl std::fmt::Display for SignalPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.format)?;
        match self.quality {
            Quality::Lossless { bits: Some(bits) } => write!(f, " {bits}/{}", khz(self.rate))?,
            Quality::Lossless { bits: None } => write!(f, " {}", khz(self.rate))?,
            Quality::Lossy { kbps: Some(kbps) } => write!(f, " {kbps}")?,
            Quality::Lossy { kbps: None } => {}
        }
        write!(f, " → {} kHz", khz(self.output_rate))?;
        if self.rate != self.output_rate {
            write!(f, " (resampled)")?;
        }
        Ok(())
    }
}

/// A rate in kHz, with only the decimals it needs: 48, 44.1, 22.05.
fn khz(rate: u32) -> String {
    let text = format!("{:.2}", f64::from(rate) / 1000.0);
    text.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Everything that can happen to the core, in the order it arrived.
#[derive(Clone, Debug, PartialEq)]
pub enum Message {
    /// Append these Tracks to the Queue.
    Enqueue(Vec<Track>),
    /// Start or resume the Current Track.
    Play,
    /// Pause the Current Track where it is.
    Pause,
    /// Go to the next Track; after the last one, stop back at the first.
    Next,
    /// Restart the Current Track if more than 5 seconds have played, else go
    /// back to the previous Track.
    Previous,
    /// Move to this point in the Current Track.
    Seek(Duration),
    /// Set the volume slider, 0.0 to 1.0.
    SetVolume(f32),
    /// Turn Random on or off.
    SetRandom(bool),
    /// Reorder the Queue at random, once: the Current Track first.
    Shuffle,
    /// From the engine: this entry is now audible, following the last one
    /// without a gap.
    TrackStarted(EntryId),
    /// From the engine: how the Track being heard reaches the device. Sent
    /// when a Track is first heard and whenever the output reopens.
    SignalPath(SignalPath),
    /// From the engine: playback reached the end with nothing to follow.
    TrackEnded,
    /// From the engine, about once a second of audio played: the position in
    /// the Track being heard.
    Position(Duration),
    /// From the engine: this entry's file has gone, so it's Missing.
    TrackMissing(EntryId),
    /// From the engine: the Current Track couldn't be played.
    PlaybackError(String),
    /// From the database writer: a change wasn't saved. Logged where it
    /// happened; shown to the user once the panels can show errors.
    SaveFailed(String),
    /// Make this entry the Current Track and play it from the top.
    PlayEntry(EntryId),
    /// Take these entries out of the Queue. Removing the Current Track moves
    /// on to the next one left, playing it if Rejive was playing.
    Remove(Vec<EntryId>),
    /// Move these entries, keeping their Queue order, to just before
    /// `before` (or the end, for `None`).
    Move {
        entries: Vec<EntryId>,
        before: Option<EntryId>,
    },
    /// Rejive is quitting: save the final position (spec §2.3).
    Quit,
}

/// A command for the player engine.
#[derive(Clone, Debug, PartialEq)]
pub enum PlayerCommand {
    /// Start playing this entry from the beginning, replacing whatever plays.
    Play { entry: EntryId, path: PathBuf },
    /// The Track to follow the one being decoded, gaplessly; `None` for nothing.
    SetNext(Option<NextTrack>),
    /// Pause output, keeping the position.
    Pause,
    /// Carry on from where Pause left off.
    Resume,
    /// Move to this point in the Track being heard.
    Seek(Duration),
    /// The volume slider's setting, 0.0 to 1.0. The engine maps it onto a
    /// perceptual (cubic) curve.
    SetVolume(f32),
}

/// A Track for the engine to play next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NextTrack {
    pub entry: EntryId,
    pub path: PathBuf,
}

/// The player engine, as the core sees it.
pub trait Player {
    fn send(&mut self, command: PlayerCommand);
}

/// Where the core publishes state changes (the UI, later the media session).
pub trait StateSink {
    fn player_changed(&mut self, state: &PlayerState);
    fn queue_changed(&mut self, queue: &QueueView);
    /// The Signal path of the Track being heard; `None` when nothing is.
    fn signal_path_changed(&mut self, path: Option<&SignalPath>);
}

/// The Queue as published: shared, so sending it copies nothing, with a
/// version that rises on every change, for the UI's virtual rows (spec §2.3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QueueView {
    pub entries: Arc<[QueueEntry]>,
    pub version: u64,
}

/// Where the core saves what must survive a restart (spec §5.4). Calls return
/// at once; the saving happens elsewhere.
pub trait Persistence {
    /// The whole Queue, in order, replacing what was saved.
    fn save_queue(&mut self, queue: &[QueueEntry]);
    fn save_player(&mut self, player: &SavedPlayer);
}

/// The Player settings saved between launches (spec §5.3).
#[derive(Clone, Debug, PartialEq)]
pub struct SavedPlayer {
    /// The Current Track's position in the Queue.
    pub current: Option<usize>,
    /// How far into the Current Track it was.
    pub position: Duration,
    pub volume: f32,
    pub random: bool,
}

impl Default for SavedPlayer {
    fn default() -> Self {
        SavedPlayer {
            current: None,
            position: Duration::ZERO,
            volume: 1.0,
            random: false,
        }
    }
}

/// Everything restored at launch (spec §5.5).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    pub queue: Vec<Track>,
    pub player: SavedPlayer,
}

/// While playing, the position is saved after this much play (spec §5.4).
const SAVE_POSITION_EVERY: Duration = Duration::from_secs(5);

/// Previous restarts the Current Track once more than this has played.
const PREVIOUS_RESTARTS_AFTER: Duration = Duration::from_secs(5);

pub struct Core<P, S, D> {
    player: P,
    sink: S,
    store: D,
    queue: Vec<QueueEntry>,
    next_id: u64,
    current: Option<usize>,
    play_state: PlayState,
    /// Whether the engine has the Current Track open, so Play resumes it.
    engine_has_track: bool,
    /// How far into the Current Track playback is, to the engine's last report.
    position: Duration,
    /// The entry the engine was last told follows, if it still holds it.
    lined_up: Option<Option<EntryId>>,
    volume: f32,
    /// Present while Random is on.
    random: Option<RandomOrder>,
    rng: Rng,
    /// The state last published, so an unchanged one isn't sent again.
    published: Option<PlayerState>,
    /// The Signal path the engine last reported for the Track it holds.
    signal_path: Option<SignalPath>,
    /// The Signal path as last published.
    published_path: Option<Option<SignalPath>>,
    /// The Player settings last saved, so an unchanged one isn't saved again.
    saved: SavedPlayer,
    /// The Queue's version as last published.
    queue_version: u64,
    /// The Queue changed since it was last published.
    queue_changed: bool,
}

/// Random's state: the pick to follow the Current Track, and the Tracks
/// played before it, for Previous to go back through.
#[derive(Default)]
struct RandomOrder {
    pick: Option<EntryId>,
    history: Vec<EntryId>,
}

/// A small seeded random number generator (SplitMix64), so Random is
/// repeatable in tests and the core needs no dependencies.
struct Rng(u64);

impl Rng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n`, for `n > 0`.
    fn below(&mut self, n: usize) -> usize {
        (self.next_u64() % n as u64) as usize
    }
}

impl<P: Player, S: StateSink, D: Persistence> Core<P, S, D> {
    /// `seed` drives Random: the same seed gives the same picks.
    pub fn new(player: P, sink: S, store: D, seed: u64) -> Self {
        Core {
            player,
            sink,
            store,
            queue: Vec::new(),
            next_id: 1,
            current: None,
            play_state: PlayState::Stopped,
            engine_has_track: false,
            position: Duration::ZERO,
            lined_up: None,
            volume: 1.0,
            random: None,
            rng: Rng(seed),
            published: None,
            signal_path: None,
            published_path: None,
            saved: SavedPlayer::default(),
            queue_version: 0,
            queue_changed: false,
        }
    }

    /// Pick up where the last launch left off: the Queue, and the Current
    /// Track at its position, paused. Rejive never autoplays (spec §5.5).
    pub fn restore(&mut self, saved: Saved) {
        for track in saved.queue {
            let id = EntryId(self.next_id);
            self.next_id += 1;
            self.queue.push(QueueEntry::new(id, track));
        }
        self.queue_changed = true;
        let player = saved.player;
        self.current = player.current.filter(|&i| i < self.queue.len());
        if self.current.is_none() && !self.queue.is_empty() {
            self.current = Some(0);
        }
        if self.current.is_some() {
            self.play_state = PlayState::Paused;
            self.position = player.position;
        }
        self.random = player.random.then(RandomOrder::default);
        self.volume = player.volume.clamp(0.0, 1.0);
        self.player.send(PlayerCommand::SetVolume(self.volume));
        self.saved = self.saved_player();
        self.publish();
    }

    pub fn handle(&mut self, message: Message) {
        // These save the position whatever else changed.
        let position_matters = matches!(
            message,
            Message::Seek(_)
                | Message::Pause
                | Message::TrackStarted(_)
                | Message::PlayEntry(_)
                | Message::Quit
        );
        match message {
            Message::Enqueue(tracks) => {
                let was_empty = self.queue.is_empty();
                for track in tracks {
                    let id = EntryId(self.next_id);
                    self.next_id += 1;
                    self.queue.push(QueueEntry::new(id, track));
                }
                self.queue_changed = true;
                if was_empty && !self.queue.is_empty() {
                    self.current = Some(0);
                    self.play_state = PlayState::Paused;
                }
                self.store.save_queue(&self.queue);
                if self.engine_has_track {
                    self.send_next();
                }
            }
            Message::Play => {
                if self.current.is_some() {
                    if self.engine_has_track {
                        self.player.send(PlayerCommand::Resume);
                    } else {
                        self.start_current();
                    }
                    self.play_state = PlayState::Playing;
                }
            }
            Message::SignalPath(path) => self.signal_path = Some(path),
            Message::TrackStarted(entry) => {
                if let Some(i) = self.index_of(entry) {
                    self.move_current(i, true);
                    // The engine has moved on to it, so holds no next Track.
                    self.lined_up = None;
                    self.send_next();
                }
            }
            Message::Position(position) => self.position = position,
            Message::TrackMissing(entry) => self.mark_missing(entry),
            Message::Previous => {
                let Some(i) = self.current else {
                    return self.publish();
                };
                let previous = match self.random.as_mut() {
                    // Random goes back through the Tracks it played.
                    Some(random) => random.history.last().copied(),
                    None => (0..i)
                        .rev()
                        .find(|&j| !self.queue[j].missing)
                        .map(|j| self.queue[j].id),
                };
                let previous = previous.and_then(|id| self.index_of(id));
                match previous {
                    Some(j) if self.position <= PREVIOUS_RESTARTS_AFTER => {
                        if let Some(random) = self.random.as_mut() {
                            random.history.pop();
                        }
                        self.change_track(j, false);
                    }
                    _ => self.seek(Duration::ZERO),
                }
            }
            Message::Seek(to) => self.seek(to),
            Message::SetRandom(on) => {
                if on != self.random.is_some() {
                    self.random = on.then(RandomOrder::default);
                    if self.engine_has_track {
                        self.send_next();
                    }
                }
            }
            Message::Shuffle => self.shuffle(),
            Message::PlayEntry(id) => {
                if let Some(i) = self.index_of(id) {
                    self.move_current(i, true);
                    self.play_state = PlayState::Playing;
                    self.start_current();
                }
            }
            Message::Remove(ids) => self.remove(&ids),
            Message::Move { entries, before } => self.move_entries(&entries, before),
            Message::SetVolume(volume) => {
                self.volume = volume.clamp(0.0, 1.0);
                self.player.send(PlayerCommand::SetVolume(self.volume));
            }
            Message::TrackEnded => {
                // The engine has already stopped.
                self.engine_has_track = false;
                self.stop_at_the_top();
            }
            Message::Next => match self.current.map(|i| self.following(i)) {
                Some(Some(j)) => self.go_to(j),
                Some(None) => self.stop_at_the_top(),
                None => {}
            },
            Message::PlaybackError(_) => {
                self.engine_has_track = false;
                self.play_state = PlayState::Stopped;
            }
            Message::SaveFailed(_) | Message::Quit => {}
            Message::Pause => {
                if self.play_state == PlayState::Playing {
                    self.player.send(PlayerCommand::Pause);
                    self.play_state = PlayState::Paused;
                }
            }
        }
        self.save_player(position_matters);
        self.publish();
    }

    pub fn player(&self) -> &P {
        &self.player
    }

    pub fn player_mut(&mut self) -> &mut P {
        &mut self.player
    }

    /// The Queue, in order.
    pub fn queue(&self) -> &[QueueEntry] {
        &self.queue
    }

    pub fn sink(&self) -> &S {
        &self.sink
    }

    pub fn store(&self) -> &D {
        &self.store
    }

    /// Make this the Current Track, playing it if the player was playing.
    fn go_to(&mut self, index: usize) {
        self.change_track(index, true);
    }

    /// As [`Self::go_to`]; `remember` is as for [`Self::move_current`].
    fn change_track(&mut self, index: usize, remember: bool) {
        self.move_current(index, remember);
        if self.play_state == PlayState::Playing {
            self.start_current();
        } else {
            self.engine_has_track = false;
        }
    }

    /// Reorder the Queue: the Current Track first, the rest in random order
    /// (a Fisher–Yates shuffle from the seeded source).
    fn shuffle(&mut self) {
        let Some(i) = self.current else {
            return;
        };
        let current = self.queue.remove(i);
        for j in (1..self.queue.len()).rev() {
            let k = self.rng.below(j + 1);
            self.queue.swap(j, k);
        }
        self.queue.insert(0, current);
        self.current = Some(0);
        self.queue_changed = true;
        self.store.save_queue(&self.queue);
        if self.engine_has_track {
            self.send_next();
        }
    }

    fn move_entries(&mut self, ids: &[EntryId], before: Option<EntryId>) {
        let current = self.current.map(|i| self.queue[i].id);
        // Before one of those moving: before the first that stays after it.
        let anchor = before.and_then(|b| {
            let at = self.index_of(b)?;
            self.queue[at..]
                .iter()
                .find(|e| !ids.contains(&e.id))
                .map(|e| e.id)
        });
        let (moving, mut staying): (Vec<QueueEntry>, Vec<QueueEntry>) = self
            .queue
            .iter()
            .cloned()
            .partition(|e| ids.contains(&e.id));
        let at = anchor
            .and_then(|a| staying.iter().position(|e| e.id == a))
            .unwrap_or(staying.len());
        staying.splice(at..at, moving);
        if staying == self.queue {
            return;
        }
        self.queue = staying;
        self.current = current.and_then(|c| self.index_of(c));
        self.queue_changed = true;
        self.store.save_queue(&self.queue);
        if self.engine_has_track {
            self.send_next();
        }
    }

    fn remove(&mut self, ids: &[EntryId]) {
        let gone = |e: &QueueEntry| ids.contains(&e.id);
        let current = self.current.map(|i| self.queue[i].id);
        let removing_current = current.is_some_and(|c| ids.contains(&c));
        // The first playable Track after the Current one that stays.
        let successor = self.current.and_then(|i| {
            self.queue[i + 1..]
                .iter()
                .find(|e| !gone(e) && !e.missing)
                .map(|e| e.id)
        });
        let before = self.queue.len();
        self.queue.retain(|e| !gone(e));
        if self.queue.len() == before {
            return;
        }
        self.queue_changed = true;
        self.store.save_queue(&self.queue);
        if let Some(random) = self.random.as_mut() {
            random.history.retain(|id| !ids.contains(id));
            random.pick = random.pick.filter(|id| !ids.contains(id));
        }
        if !removing_current {
            self.current = current.and_then(|c| self.index_of(c));
            if self.engine_has_track {
                self.send_next();
            }
            return;
        }
        self.current = None;
        match successor.and_then(|id| self.index_of(id)) {
            Some(j) => self.change_track(j, false),
            None => self.stop_at_the_top(),
        }
    }

    /// Change the Current Track. Random remembers the one left behind, unless
    /// this is Previous going back through that history.
    fn move_current(&mut self, index: usize, remember: bool) {
        let left = self.current.map(|i| self.queue[i].id);
        self.current = Some(index);
        self.position = Duration::ZERO;
        if let Some(random) = self.random.as_mut() {
            random.pick = None;
            if remember && let Some(left) = left.filter(|&id| id != self.queue[index].id) {
                random.history.push(left);
            }
        }
    }

    /// Start the Current Track from the core's position: the top, unless it
    /// was sought to before playing.
    fn start_current(&mut self) {
        let Some(i) = self.current else {
            return;
        };
        let entry = &self.queue[i];
        self.player.send(PlayerCommand::Play {
            entry: entry.id,
            path: entry.path.clone(),
        });
        self.engine_has_track = true;
        if !self.position.is_zero() {
            self.player.send(PlayerCommand::Seek(self.position));
        }
        // Play clears the engine's next Track.
        self.lined_up = None;
        self.send_next();
    }

    fn seek(&mut self, to: Duration) {
        if self.engine_has_track {
            self.player.send(PlayerCommand::Seek(to));
        }
        self.position = to;
    }

    /// The end of the Queue: stop, back at the first Track.
    fn stop_at_the_top(&mut self) {
        if self.play_state == PlayState::Playing && self.engine_has_track {
            self.player.send(PlayerCommand::Pause);
        }
        self.engine_has_track = false;
        self.play_state = PlayState::Stopped;
        self.position = Duration::ZERO;
        let first = self.queue.iter().position(|e| !e.missing);
        self.current = first.or((!self.queue.is_empty()).then_some(0));
    }

    /// The Track to play after the one at `index`, passing over Missing ones.
    /// With Random on, it's a random pick, made once and kept until it's played.
    fn following(&mut self, index: usize) -> Option<usize> {
        if self.random.is_none() {
            return (index + 1..self.queue.len()).find(|&j| !self.queue[j].missing);
        }
        let kept = self.random.as_ref().and_then(|r| r.pick);
        if let Some(j) = kept.and_then(|id| self.index_of(id))
            && !self.queue[j].missing
            && j != index
        {
            return Some(j);
        }
        // Any other playable Track; the Current one only if it's all there is.
        let others: Vec<usize> = (0..self.queue.len())
            .filter(|&j| j != index && !self.queue[j].missing)
            .collect();
        let pick = if others.is_empty() {
            (!self.queue[index].missing).then_some(index)
        } else {
            Some(others[self.rng.below(others.len())])
        };
        if let Some(r) = self.random.as_mut() {
            r.pick = pick.map(|j| self.queue[j].id);
        }
        pick
    }

    /// The engine found this entry's file gone: mark it, and move past it.
    fn mark_missing(&mut self, entry: EntryId) {
        let Some(i) = self.index_of(entry) else {
            return;
        };
        self.queue[i].missing = true;
        self.queue_changed = true;
        if self.current != Some(i) {
            // It was lined up to follow: line up the one after instead.
            self.lined_up = None;
            self.send_next();
            return;
        }
        self.engine_has_track = false;
        match self.following(i) {
            Some(j) => self.go_to(j),
            None => self.stop_at_the_top(),
        }
    }

    fn index_of(&self, entry: EntryId) -> Option<usize> {
        self.queue.iter().position(|e| e.id == entry)
    }

    /// Tell the engine which Track follows the Current Track, if that's changed.
    fn send_next(&mut self) {
        let next = self
            .current
            .and_then(|i| self.following(i))
            .map(|j| &self.queue[j])
            .map(|e| NextTrack {
                entry: e.id,
                path: e.path.clone(),
            });
        let entry = next.as_ref().map(|n| n.entry);
        if self.lined_up != Some(entry) {
            self.lined_up = Some(entry);
            self.player.send(PlayerCommand::SetNext(next));
        }
    }

    fn saved_player(&self) -> SavedPlayer {
        SavedPlayer {
            current: self.current,
            position: self.position,
            volume: self.volume,
            random: self.random.is_some(),
        }
    }

    /// Save the Player if it changed. While playing, the position is saved
    /// only every 5 s of play, unless `position_matters` (spec §5.4).
    fn save_player(&mut self, position_matters: bool) {
        let now = self.saved_player();
        let last = &self.saved;
        let settings_changed =
            (now.current, now.volume, now.random) != (last.current, last.volume, last.random);
        let moved = now.position != last.position
            && (position_matters
                || self.play_state != PlayState::Playing
                || now.position.abs_diff(last.position) >= SAVE_POSITION_EVERY);
        if settings_changed || moved {
            self.store.save_player(&now);
            self.saved = now;
        }
    }

    fn publish(&mut self) {
        if std::mem::take(&mut self.queue_changed) {
            self.queue_version += 1;
            self.sink.queue_changed(&QueueView {
                entries: self.queue.as_slice().into(),
                version: self.queue_version,
            });
        }
        let state = PlayerState {
            current: self.current.map(|i| self.queue[i].clone()),
            play_state: self.play_state,
            volume: self.volume,
            random: self.random.is_some(),
        };
        if self.published.as_ref() != Some(&state) {
            self.sink.player_changed(&state);
            self.published = Some(state);
        }
        // Only the Track the engine holds has a Signal path.
        if !self.engine_has_track {
            self.signal_path = None;
        }
        if self.published_path.as_ref() != Some(&self.signal_path) {
            self.sink.signal_path_changed(self.signal_path.as_ref());
            self.published_path = Some(self.signal_path.clone());
        }
    }
}
