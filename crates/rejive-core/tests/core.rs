//! The core state machine, driven directly through `Core::handle` with recording
//! stand-ins for the engine and the UI (spec §2.2, §2.3).

use std::path::PathBuf;

use rejive_core::{Core, Message, PlayState, PlayerCommand, PlayerState, StateSink};

/// Records every command the core sends to the engine.
#[derive(Default)]
struct RecordingPlayer(Vec<PlayerCommand>);

impl rejive_core::Player for RecordingPlayer {
    fn send(&mut self, command: PlayerCommand) {
        self.0.push(command);
    }
}

/// Records every Player state the core publishes.
#[derive(Default)]
struct RecordingSink(Vec<PlayerState>);

impl StateSink for RecordingSink {
    fn player_changed(&mut self, state: &PlayerState) {
        self.0.push(state.clone());
    }
}

fn core() -> Core<RecordingPlayer, RecordingSink> {
    Core::new(RecordingPlayer::default(), RecordingSink::default())
}

#[test]
fn enqueuing_onto_an_empty_queue_makes_the_first_track_current_and_paused() {
    let mut core = core();
    core.handle(Message::Enqueue(vec![PathBuf::from(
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

fn core_with_one_track() -> Core<RecordingPlayer, RecordingSink> {
    let mut core = core();
    core.handle(Message::Enqueue(vec![PathBuf::from("/music/a.flac")]));
    core
}

#[test]
fn play_starts_the_current_track_and_reports_playing() {
    let mut core = core_with_one_track();
    core.handle(Message::Play);

    assert_eq!(
        core.player().0,
        vec![PlayerCommand::Play(PathBuf::from("/music/a.flac"))]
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
            PlayerCommand::Play(PathBuf::from("/music/a.flac")),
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

    core.handle(Message::Play);
    assert_eq!(
        core.player().0.last(),
        Some(&PlayerCommand::Play(PathBuf::from("/music/a.flac")))
    );
}
