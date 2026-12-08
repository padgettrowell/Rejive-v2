//! The core state machine, driven directly through `Core::handle` with recording
//! stand-ins for the engine and the UI (spec §2.2, §2.3).

use std::path::PathBuf;
use std::time::Duration;

use rejive_core::{
    Core, EntryId, Message, NextTrack, Persistence, PlayState, PlayerCommand, PlayerState, Quality,
    QueueView, Saved, SavedPlayer, SignalPath, StateSink, Track,
};

/// Records every command the core sends to the engine.
#[derive(Default)]
struct RecordingPlayer(Vec<PlayerCommand>);

impl rejive_core::Player for RecordingPlayer {
    fn send(&mut self, command: PlayerCommand) {
        self.0.push(command);
    }
}

/// Records every Player state, Queue and Signal path the core publishes.
#[derive(Default)]
struct RecordingSink(Vec<PlayerState>, Vec<QueueView>, Vec<Option<SignalPath>>);

impl StateSink for RecordingSink {
    fn player_changed(&mut self, state: &PlayerState) {
        self.0.push(state.clone());
    }

    fn queue_changed(&mut self, queue: &QueueView) {
        self.1.push(queue.clone());
    }

    fn signal_path_changed(&mut self, path: Option<&SignalPath>) {
        self.2.push(path.cloned());
    }
}

/// Enqueue these files, as Tracks named by their files.
fn enqueue(paths: Vec<PathBuf>) -> Message {
    Message::Enqueue(paths.into_iter().map(Track::from_path).collect())
}

fn core() -> Core<RecordingPlayer, RecordingSink, RecordingStore> {
    Core::new(
        RecordingPlayer::default(),
        RecordingSink::default(),
        RecordingStore::default(),
        7,
    )
}

#[test]
fn enqueuing_onto_an_empty_queue_makes_the_first_track_current_and_paused() {
    let mut core = core();
    core.handle(enqueue(vec![PathBuf::from(
        "/music/Artist/Album/01 Song.flac",
    )]));

    let state = core
        .sink()
        .0
        .last()
        .expect("the Player state was published");
    assert_eq!(state.play_state, PlayState::Paused);
    let current = state.current.as_ref().expect("a Current Track");
    assert_eq!(
        current.path,
        PathBuf::from("/music/Artist/Album/01 Song.flac")
    );
    assert_eq!(current.title, "01 Song");
    assert!(
        core.player().0.is_empty(),
        "enqueuing never starts playback"
    );
}

fn core_with_one_track() -> Core<RecordingPlayer, RecordingSink, RecordingStore> {
    let mut core = core();
    core.handle(enqueue(vec![PathBuf::from("/music/a.flac")]));
    core
}

#[test]
fn play_starts_the_current_track_and_reports_playing() {
    let mut core = core_with_one_track();
    core.handle(Message::Play);

    assert_eq!(
        core.player().0,
        vec![
            PlayerCommand::Play {
                entry: EntryId(1),
                path: PathBuf::from("/music/a.flac"),
            },
            PlayerCommand::SetNext(None),
        ]
    );
    assert_eq!(core.sink().0.last().unwrap().play_state, PlayState::Playing);
}

#[test]
fn pause_pauses_the_engine_and_play_then_resumes_rather_than_restarting() {
    let mut core = core_with_one_track();
    core.handle(Message::Play);
    core.handle(Message::Pause);
    assert_eq!(core.sink().0.last().unwrap().play_state, PlayState::Paused);

    core.handle(Message::Play);
    assert_eq!(
        core.player().0,
        vec![
            PlayerCommand::Play {
                entry: EntryId(1),
                path: PathBuf::from("/music/a.flac"),
            },
            PlayerCommand::SetNext(None),
            PlayerCommand::Pause,
            PlayerCommand::Resume,
        ]
    );
    assert_eq!(core.sink().0.last().unwrap().play_state, PlayState::Playing);
}

#[test]
fn when_the_track_ends_the_player_stops_and_play_starts_it_again_from_the_top() {
    let mut core = core_with_one_track();
    core.handle(Message::Play);
    core.handle(Message::TrackEnded);

    let state = core.sink().0.last().unwrap();
    assert_eq!(state.play_state, PlayState::Stopped);
    assert_eq!(
        state.current.as_ref().unwrap().path,
        PathBuf::from("/music/a.flac")
    );

    sent(&mut core);
    core.handle(Message::Play);
    assert_eq!(
        sent(&mut core),
        [
            PlayerCommand::Play {
                entry: EntryId(1),
                path: PathBuf::from("/music/a.flac"),
            },
            PlayerCommand::SetNext(None),
        ]
    );
}

fn track(n: u64) -> PathBuf {
    PathBuf::from(format!("/music/{n}.flac"))
}

/// A core with Tracks 1..=n in the Queue: entry ids match the Track numbers.
fn core_with_tracks(n: u64) -> Core<RecordingPlayer, RecordingSink, RecordingStore> {
    let mut core = core();
    core.handle(enqueue((1..=n).map(track).collect()));
    core
}

fn next(n: u64) -> PlayerCommand {
    PlayerCommand::SetNext(Some(NextTrack {
        entry: EntryId(n),
        path: track(n),
    }))
}

fn play_cmd(n: u64) -> PlayerCommand {
    PlayerCommand::Play {
        entry: EntryId(n),
        path: track(n),
    }
}

/// Commands sent since the last call.
fn sent(core: &mut Core<RecordingPlayer, RecordingSink, RecordingStore>) -> Vec<PlayerCommand> {
    std::mem::take(&mut core.player_mut().0)
}

#[test]
fn play_tells_the_engine_which_track_follows() {
    let mut core = core_with_tracks(3);
    core.handle(Message::Play);
    assert_eq!(sent(&mut core), [play_cmd(1), next(2)]);
}

fn current(core: &Core<RecordingPlayer, RecordingSink, RecordingStore>) -> Option<EntryId> {
    let state = core
        .sink()
        .0
        .last()
        .expect("the Player state was published");
    state.current.as_ref().map(|e| e.id)
}

#[test]
fn when_the_next_track_starts_it_becomes_current_and_the_engine_hears_what_follows() {
    let mut core = core_with_tracks(3);
    core.handle(Message::Play);
    sent(&mut core);

    core.handle(Message::TrackStarted(EntryId(2)));
    assert_eq!(current(&core), Some(EntryId(2)));
    assert_eq!(core.sink().0.last().unwrap().play_state, PlayState::Playing);
    assert_eq!(sent(&mut core), [next(3)]);

    core.handle(Message::TrackStarted(EntryId(3)));
    assert_eq!(current(&core), Some(EntryId(3)));
    assert_eq!(sent(&mut core), [PlayerCommand::SetNext(None)]);
}

#[test]
fn when_the_queue_ends_the_player_stops_back_at_the_first_track() {
    let mut core = core_with_tracks(3);
    core.handle(Message::Play);
    core.handle(Message::TrackStarted(EntryId(2)));
    core.handle(Message::TrackStarted(EntryId(3)));
    sent(&mut core);
    core.handle(Message::TrackEnded);

    assert_eq!(current(&core), Some(EntryId(1)));
    assert_eq!(core.sink().0.last().unwrap().play_state, PlayState::Stopped);
    assert!(sent(&mut core).is_empty(), "the engine has already stopped");
    core.handle(Message::Play);
    assert_eq!(sent(&mut core), [play_cmd(1), next(2)]);
}

fn play_state(core: &Core<RecordingPlayer, RecordingSink, RecordingStore>) -> PlayState {
    core.sink()
        .0
        .last()
        .expect("the Player state was published")
        .play_state
}

#[test]
fn next_plays_the_following_track_and_on_the_last_one_stops_back_at_the_first() {
    let mut core = core_with_tracks(2);
    core.handle(Message::Play);
    sent(&mut core);

    core.handle(Message::Next);
    assert_eq!(sent(&mut core), [play_cmd(2), PlayerCommand::SetNext(None)]);
    assert_eq!(current(&core), Some(EntryId(2)));
    assert_eq!(play_state(&core), PlayState::Playing);

    core.handle(Message::Next);
    assert_eq!(sent(&mut core), [PlayerCommand::Pause]);
    assert_eq!(current(&core), Some(EntryId(1)));
    assert_eq!(play_state(&core), PlayState::Stopped);
}

#[test]
fn next_while_paused_moves_on_without_starting_playback() {
    let mut core = core_with_tracks(2);
    core.handle(Message::Next);
    assert!(sent(&mut core).is_empty());
    assert_eq!(current(&core), Some(EntryId(2)));
    assert_eq!(play_state(&core), PlayState::Paused);

    core.handle(Message::Play);
    assert_eq!(sent(&mut core), [play_cmd(2), PlayerCommand::SetNext(None)]);
}

#[test]
fn previous_restarts_a_track_more_than_5_seconds_in_and_otherwise_goes_back_one() {
    let mut core = core_with_tracks(2);
    core.handle(Message::Play);
    core.handle(Message::TrackStarted(EntryId(2)));
    core.handle(Message::Position(Duration::from_secs(6)));
    sent(&mut core);

    core.handle(Message::Previous);
    assert_eq!(sent(&mut core), [PlayerCommand::Seek(Duration::ZERO)]);
    assert_eq!(current(&core), Some(EntryId(2)));

    core.handle(Message::Position(Duration::from_secs(5)));
    core.handle(Message::Previous);
    assert_eq!(sent(&mut core), [play_cmd(1), next(2)]);
    assert_eq!(current(&core), Some(EntryId(1)));
}

#[test]
fn seeking_moves_the_engine_and_counts_towards_previous_s_5_seconds() {
    let mut core = core_with_tracks(2);
    core.handle(Message::Play);
    core.handle(Message::TrackStarted(EntryId(2)));
    sent(&mut core);

    core.handle(Message::Seek(Duration::from_secs(30)));
    assert_eq!(
        sent(&mut core),
        [PlayerCommand::Seek(Duration::from_secs(30))]
    );
    core.handle(Message::Previous);
    assert_eq!(sent(&mut core), [PlayerCommand::Seek(Duration::ZERO)]);
}

fn missing(core: &Core<RecordingPlayer, RecordingSink, RecordingStore>) -> Vec<EntryId> {
    core.queue()
        .iter()
        .filter(|e| e.missing)
        .map(|e| e.id)
        .collect()
}

#[test]
fn a_missing_current_track_is_marked_and_skipped() {
    let mut core = core_with_tracks(3);
    core.handle(Message::Play);
    sent(&mut core);

    core.handle(Message::TrackMissing(EntryId(1)));
    assert_eq!(missing(&core), [EntryId(1)]);
    assert_eq!(current(&core), Some(EntryId(2)));
    assert_eq!(sent(&mut core), [play_cmd(2), next(3)]);
}

#[test]
fn a_missing_next_track_is_marked_and_the_one_after_follows_instead() {
    let mut core = core_with_tracks(3);
    core.handle(Message::Play);
    sent(&mut core);

    core.handle(Message::TrackMissing(EntryId(2)));
    assert_eq!(missing(&core), [EntryId(2)]);
    assert_eq!(current(&core), Some(EntryId(1)));
    assert_eq!(sent(&mut core), [next(3)]);

    // Once marked, it's passed over without asking the engine again.
    core.handle(Message::Next);
    assert_eq!(sent(&mut core), [play_cmd(3), PlayerCommand::SetNext(None)]);
}

#[test]
fn enqueuing_behind_the_last_track_lines_up_the_new_one_to_follow() {
    let mut core = core_with_tracks(1);
    core.handle(Message::Play);
    sent(&mut core);

    core.handle(enqueue(vec![track(2)]));
    assert_eq!(sent(&mut core), [next(2)]);
}

#[test]
fn volume_reaches_the_engine_and_the_player_state() {
    let mut core = core_with_tracks(1);
    core.handle(Message::SetVolume(0.4));
    assert_eq!(sent(&mut core), [PlayerCommand::SetVolume(0.4)]);
    assert_eq!(core.sink().0.last().unwrap().volume, 0.4);
}

#[test]
fn random_never_repeats_the_current_track_and_never_stops() {
    let mut core = core_with_tracks(4);
    core.handle(Message::SetRandom(true));
    core.handle(Message::Play);
    let mut visited = std::collections::HashSet::new();
    for _ in 0..50 {
        let before = current(&core);
        core.handle(Message::Next);
        let after = current(&core).expect("a Current Track");
        assert_ne!(Some(after), before, "Random repeated the Current Track");
        assert_eq!(play_state(&core), PlayState::Playing, "Random stopped");
        visited.insert(after);
    }
    assert_eq!(visited.len(), 4, "every Track came up: {visited:?}");
}

#[test]
fn with_random_on_next_plays_the_track_the_engine_was_told_would_follow() {
    let mut core = core_with_tracks(5);
    core.handle(Message::SetRandom(true));
    core.handle(Message::Play);
    let lined_up = match sent(&mut core).last() {
        Some(PlayerCommand::SetNext(Some(next))) => next.entry,
        other => panic!("expected the next Track lined up, got {other:?}"),
    };
    core.handle(Message::Next);
    assert_eq!(current(&core), Some(lined_up));
}

#[test]
fn with_random_on_previous_goes_back_through_the_tracks_played() {
    let mut core = core_with_tracks(5);
    core.handle(Message::SetRandom(true));
    core.handle(Message::Play);
    let mut played = vec![current(&core).unwrap()];
    for _ in 0..4 {
        core.handle(Message::Next);
        played.push(current(&core).unwrap());
    }
    for _ in 0..4 {
        played.pop();
        core.handle(Message::Previous);
        assert_eq!(current(&core), played.last().copied());
    }
}

/// The Current Tracks Random plays through with this seed.
fn random_run(seed: u64) -> Vec<Option<EntryId>> {
    let mut core = Core::new(
        RecordingPlayer::default(),
        RecordingSink::default(),
        RecordingStore::default(),
        seed,
    );
    core.handle(enqueue((1..=8).map(track).collect()));
    core.handle(Message::SetRandom(true));
    core.handle(Message::Play);
    (0..20)
        .map(|_| {
            core.handle(Message::Next);
            current(&core)
        })
        .collect()
}

#[test]
fn random_follows_its_seed() {
    assert_eq!(
        random_run(1),
        random_run(1),
        "the same seed, the same order"
    );
    assert_ne!(random_run(1), random_run(2), "another seed, another order");
}

#[test]
fn random_with_a_single_track_plays_it_again() {
    let mut core = core_with_tracks(1);
    core.handle(Message::SetRandom(true));
    core.handle(Message::Play);
    assert_eq!(sent(&mut core), [play_cmd(1), next(1)]);
}

#[test]
fn a_message_that_changes_nothing_the_player_shows_publishes_nothing() {
    let mut core = core_with_tracks(1);
    core.handle(Message::Play);
    let published = core.sink().0.len();
    core.handle(Message::Position(Duration::from_secs(1)));
    assert_eq!(core.sink().0.len(), published);
}

fn queue_ids(core: &Core<RecordingPlayer, RecordingSink, RecordingStore>) -> Vec<u64> {
    core.queue().iter().map(|e| e.id.0).collect()
}

#[test]
fn shuffle_puts_the_current_track_first_and_the_rest_in_a_new_order() {
    let mut core = core_with_tracks(8);
    core.handle(Message::Play);
    core.handle(Message::TrackStarted(EntryId(4)));
    sent(&mut core);

    core.handle(Message::Shuffle);
    let order = queue_ids(&core);
    assert_eq!(order[0], 4, "the Current Track leads: {order:?}");
    assert_eq!(current(&core), Some(EntryId(4)));
    let mut rest = order[1..].to_vec();
    assert_ne!(rest, [1, 2, 3, 5, 6, 7, 8], "the rest is reordered");
    rest.sort();
    assert_eq!(rest, [1, 2, 3, 5, 6, 7, 8], "nothing lost or added");
    assert_eq!(
        sent(&mut core),
        [next(order[1])],
        "the engine hears the new next Track"
    );
}

#[test]
fn play_starts_from_where_the_track_was_sought_to_before_it_played() {
    let mut core = core_with_tracks(2);
    core.handle(Message::Seek(Duration::from_secs(42)));
    assert!(sent(&mut core).is_empty(), "nothing plays yet");

    core.handle(Message::Play);
    assert_eq!(
        sent(&mut core),
        [
            play_cmd(1),
            PlayerCommand::Seek(Duration::from_secs(42)),
            next(2)
        ]
    );
}

/// Records what the core asks to have saved.
#[derive(Default)]
struct RecordingStore {
    queues: Vec<Vec<PathBuf>>,
    players: Vec<SavedPlayer>,
}

impl Persistence for RecordingStore {
    fn save_queue(&mut self, queue: &[rejive_core::QueueEntry]) {
        self.queues
            .push(queue.iter().map(|e| e.path.clone()).collect());
    }

    fn save_player(&mut self, player: &SavedPlayer) {
        self.players.push(player.clone());
    }
}

fn saved(paths: &[&str], current: usize, position: u64) -> Saved {
    Saved {
        queue: paths
            .iter()
            .map(|p| Track {
                title: format!("Title of {p}"),
                ..Track::from_path(PathBuf::from(p))
            })
            .collect(),
        player: SavedPlayer {
            current: Some(current),
            position: Duration::from_secs(position),
            volume: 0.4,
            random: true,
        },
    }
}

fn restored(saved: Saved) -> Core<RecordingPlayer, RecordingSink, RecordingStore> {
    let mut core = core();
    core.restore(saved);
    core
}

#[test]
fn a_restored_queue_opens_paused_at_its_current_track_and_never_plays_on_its_own() {
    let core = restored(saved(&["/m/a.flac", "/m/b.flac", "/m/c.flac"], 1, 90));

    let state = core
        .sink()
        .0
        .last()
        .expect("the restored state is published");
    assert_eq!(state.play_state, PlayState::Paused);
    let current = state.current.as_ref().unwrap();
    assert_eq!(
        (current.path.as_path(), current.title.as_str()),
        (std::path::Path::new("/m/b.flac"), "Title of /m/b.flac")
    );
    assert_eq!((state.volume, state.random), (0.4, true));
    assert_eq!(
        core.player().0,
        [PlayerCommand::SetVolume(0.4)],
        "only the volume, no playback"
    );
    assert!(
        core.store().queues.is_empty() && core.store().players.is_empty(),
        "nothing to save yet"
    );
}

#[test]
fn play_after_a_restore_starts_where_the_track_was_left() {
    let mut core = restored(saved(&["/m/a.flac", "/m/b.flac"], 1, 90));
    core.player_mut().0.clear();
    core.handle(Message::Play);
    assert_eq!(
        core.player().0[..2],
        [
            PlayerCommand::Play {
                entry: EntryId(2),
                path: PathBuf::from("/m/b.flac")
            },
            PlayerCommand::Seek(Duration::from_secs(90)),
        ]
    );
}

#[test]
fn every_change_to_the_queue_saves_it_and_nothing_else_does() {
    let mut core = core();
    core.handle(enqueue(vec![
        PathBuf::from("/m/a.flac"),
        PathBuf::from("/m/b.flac"),
    ]));
    core.handle(enqueue(vec![PathBuf::from("/m/c.flac")]));
    core.handle(Message::Play);
    core.handle(Message::Next);
    assert_eq!(
        core.store().queues,
        [
            vec![PathBuf::from("/m/a.flac"), PathBuf::from("/m/b.flac")],
            vec![
                PathBuf::from("/m/a.flac"),
                PathBuf::from("/m/b.flac"),
                PathBuf::from("/m/c.flac")
            ],
        ]
    );

    core.handle(Message::Shuffle);
    let shuffled = core.store().queues.last().unwrap().clone();
    assert_eq!(shuffled.len(), 3);
    assert_eq!(
        shuffled[0],
        PathBuf::from("/m/b.flac"),
        "the Current Track first"
    );
    assert_eq!(core.store().queues.len(), 3);
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// The Player saves so far, as (current, position in seconds, volume, random).
fn player_saves(
    core: &Core<RecordingPlayer, RecordingSink, RecordingStore>,
) -> Vec<(Option<usize>, u64, f32, bool)> {
    core.store()
        .players
        .iter()
        .map(|p| (p.current, p.position.as_secs(), p.volume, p.random))
        .collect()
}

#[test]
fn the_player_is_saved_as_it_changes_and_the_position_every_five_seconds_of_play() {
    let mut core = core();
    core.handle(enqueue(vec![
        PathBuf::from("/m/a.flac"),
        PathBuf::from("/m/b.flac"),
    ]));
    core.handle(Message::Play);
    for s in 1..=12 {
        core.handle(Message::Position(secs(s)));
    }
    core.handle(Message::Pause);
    core.handle(Message::SetVolume(0.5));
    core.handle(Message::SetRandom(true));
    core.handle(Message::SetRandom(false));
    core.handle(Message::Seek(secs(30)));
    core.handle(Message::Play);
    core.handle(Message::Position(secs(31)));
    core.handle(Message::Seek(secs(60)));
    core.handle(Message::Position(secs(61)));
    core.handle(Message::Next);
    core.handle(Message::Position(secs(3)));
    core.handle(Message::Quit);

    assert_eq!(
        player_saves(&core),
        [
            (Some(0), 0, 1.0, false),  // the first Track became current
            (Some(0), 5, 1.0, false),  // five seconds of play
            (Some(0), 10, 1.0, false), // five more
            (Some(0), 12, 1.0, false), // Pause
            (Some(0), 12, 0.5, false), // volume
            (Some(0), 12, 0.5, true),  // Random on
            (Some(0), 12, 0.5, false), // and off
            (Some(0), 30, 0.5, false), // Seek while paused
            (Some(0), 60, 0.5, false), // Seek while playing
            (Some(1), 0, 0.5, false),  // Next
            (Some(1), 3, 0.5, false),  // Quit
        ]
    );
}

/// The Queues published so far, as (version, titles).
fn published_queues(
    core: &Core<RecordingPlayer, RecordingSink, RecordingStore>,
) -> Vec<(u64, Vec<String>)> {
    core.sink()
        .1
        .iter()
        .map(|q| {
            (
                q.version,
                q.entries.iter().map(|e| e.title.clone()).collect(),
            )
        })
        .collect()
}

#[test]
fn the_queue_is_published_with_a_version_that_rises_on_every_change() {
    let mut core = core();
    core.handle(Message::Enqueue(vec![Track {
        artist: "Artist".into(),
        album: "Album".into(),
        duration: Some(secs(200)),
        ..Track::from_path(PathBuf::from("/m/a.flac"))
    }]));
    core.handle(enqueue(vec![PathBuf::from("/m/b.flac")]));
    core.handle(Message::Play);
    core.handle(Message::SetVolume(0.5));
    core.handle(Message::TrackMissing(EntryId(1)));

    let first = &core.sink().1[0].entries[0];
    assert_eq!(
        (first.artist.as_str(), first.album.as_str(), first.duration),
        ("Artist", "Album", Some(secs(200))),
        "the Track's tags reach the Queue"
    );
    let queues = published_queues(&core);
    assert_eq!(
        queues
            .iter()
            .map(|(v, t)| (*v, t.len()))
            .collect::<Vec<_>>(),
        [(1, 1), (2, 2), (3, 2)],
        "enqueues and the Missing mark change it; Play and volume don't"
    );
    assert!(core.sink().1[2].entries[0].missing);
}

fn abcd() -> Core<RecordingPlayer, RecordingSink, RecordingStore> {
    let mut core = core();
    core.handle(enqueue(
        ["a", "b", "c", "d"]
            .map(|n| PathBuf::from(format!("/m/{n}.flac")))
            .to_vec(),
    ));
    core
}

fn titles(core: &Core<RecordingPlayer, RecordingSink, RecordingStore>) -> Vec<String> {
    core.queue().iter().map(|e| e.title.clone()).collect()
}

fn current_title(
    core: &Core<RecordingPlayer, RecordingSink, RecordingStore>,
) -> Option<(String, PlayState)> {
    let state = core.sink().0.last()?;
    Some((state.current.as_ref()?.title.clone(), state.play_state))
}

#[test]
fn removing_tracks_keeps_the_current_one_playing_and_lines_up_what_now_follows() {
    let mut core = abcd();
    core.handle(Message::Play); // a, with b lined up
    core.player_mut().0.clear();
    core.handle(Message::Remove(vec![EntryId(2), EntryId(4)]));

    assert_eq!(titles(&core), ["a", "c"]);
    assert_eq!(current_title(&core), Some(("a".into(), PlayState::Playing)));
    assert_eq!(
        core.player().0,
        [PlayerCommand::SetNext(Some(NextTrack {
            entry: EntryId(3),
            path: PathBuf::from("/m/c.flac")
        }))]
    );
    assert_eq!(core.store().queues.last().unwrap().len(), 2, "saved");
}

#[test]
fn removing_the_playing_track_plays_the_next_one_left() {
    let mut core = abcd();
    core.handle(Message::Play);
    core.handle(Message::Remove(vec![EntryId(1), EntryId(2)]));
    assert_eq!(titles(&core), ["c", "d"]);
    assert_eq!(current_title(&core), Some(("c".into(), PlayState::Playing)));
    assert!(core.player().0.contains(&PlayerCommand::Play {
        entry: EntryId(3),
        path: PathBuf::from("/m/c.flac")
    }));
}

#[test]
fn removing_the_paused_current_track_makes_the_next_one_current_without_playing() {
    let mut core = abcd();
    core.handle(Message::Remove(vec![EntryId(1)]));
    assert_eq!(current_title(&core), Some(("b".into(), PlayState::Paused)));
    assert!(core.player().0.is_empty());
}

#[test]
fn removing_the_last_track_while_it_plays_stops_back_at_the_top() {
    let mut core = abcd();
    core.handle(Message::Next);
    core.handle(Message::Next);
    core.handle(Message::Next);
    core.handle(Message::Play); // d
    core.handle(Message::Remove(vec![EntryId(4)]));
    assert_eq!(current_title(&core), Some(("a".into(), PlayState::Stopped)));
}

#[test]
fn removing_everything_leaves_nothing_playing() {
    let mut core = abcd();
    core.handle(Message::Play);
    core.handle(Message::Remove((1..=4).map(EntryId).collect()));
    assert!(core.queue().is_empty());
    let state = core.sink().0.last().unwrap();
    assert_eq!(
        (state.current.is_none(), state.play_state),
        (true, PlayState::Stopped)
    );
    assert_eq!(core.store().queues.last().unwrap().len(), 0);
}

#[test]
fn moving_tracks_keeps_their_order_and_the_current_track_and_lines_up_the_new_next() {
    let mut core = abcd();
    core.handle(Message::Play); // a, with b lined up
    core.player_mut().0.clear();
    core.handle(Message::Move {
        entries: vec![EntryId(4), EntryId(2)],
        before: None,
    });
    assert_eq!(
        titles(&core),
        ["a", "c", "b", "d"],
        "b and d to the end, in Queue order"
    );
    assert_eq!(current_title(&core), Some(("a".into(), PlayState::Playing)));
    assert_eq!(
        core.player().0,
        [PlayerCommand::SetNext(Some(NextTrack {
            entry: EntryId(3),
            path: PathBuf::from("/m/c.flac")
        }))]
    );
    assert_eq!(core.store().queues.last().unwrap().len(), 4, "saved");

    core.handle(Message::Move {
        entries: vec![EntryId(4)],
        before: Some(EntryId(1)),
    });
    assert_eq!(titles(&core), ["d", "a", "c", "b"]);
    assert_eq!(current_title(&core), Some(("a".into(), PlayState::Playing)));
}

#[test]
fn moving_tracks_before_one_of_themselves_puts_them_before_the_next_one_that_stays() {
    let mut core = abcd();
    core.handle(Message::Move {
        entries: vec![EntryId(1), EntryId(2)],
        before: Some(EntryId(2)),
    });
    assert_eq!(titles(&core), ["a", "b", "c", "d"]);
    core.handle(Message::Move {
        entries: vec![EntryId(1), EntryId(2)],
        before: Some(EntryId(1)),
    });
    assert_eq!(titles(&core), ["a", "b", "c", "d"]);
    assert_eq!(core.store().queues.len(), 1, "nothing moved, nothing saved");
}

#[test]
fn playing_a_chosen_entry_makes_it_current_and_plays_it_from_the_top() {
    let mut core = abcd();
    core.handle(Message::Seek(secs(30)));
    core.handle(Message::PlayEntry(EntryId(3)));
    assert_eq!(current_title(&core), Some(("c".into(), PlayState::Playing)));
    assert_eq!(
        core.player().0[0],
        PlayerCommand::Play {
            entry: EntryId(3),
            path: PathBuf::from("/m/c.flac")
        },
        "from the top: no Seek"
    );
    assert!(
        !core
            .player()
            .0
            .iter()
            .any(|c| matches!(c, PlayerCommand::Seek(_)))
    );

    core.handle(Message::PlayEntry(EntryId(1)));
    assert_eq!(current_title(&core), Some(("a".into(), PlayState::Playing)));
}

fn mp3_at_48k() -> SignalPath {
    SignalPath {
        format: "MP3".into(),
        quality: Quality::Lossy { kbps: Some(320) },
        rate: 44_100,
        output_rate: 48_000,
    }
}

#[test]
fn the_signal_path_the_engine_reports_is_shown_until_playback_stops() {
    let mut core = core_with_one_track();
    core.handle(Message::Play);
    core.handle(Message::SignalPath(mp3_at_48k()));
    assert_eq!(core.sink().2.last(), Some(&Some(mp3_at_48k())));

    let published = core.sink().2.len();
    core.handle(Message::Position(Duration::from_secs(1)));
    assert_eq!(
        core.sink().2.len(),
        published,
        "published only when it changes"
    );

    core.handle(Message::TrackEnded);
    assert_eq!(core.sink().2.last(), Some(&None));
}
