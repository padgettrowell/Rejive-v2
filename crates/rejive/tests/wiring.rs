//! The running threads, wired together without Rune or a real device: commands
//! in, samples out at a recording output, Player states out at a sink (spec §2.3).

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use rejive_audio::testing::RecordingOutput;
use rejive_core::{Message, PlayState, PlayerState, StateSink};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/audio")
        .join(name)
}

/// Forwards every published Player state to the test.
struct ChannelSink(mpsc::Sender<PlayerState>);

impl StateSink for ChannelSink {
    fn player_changed(&mut self, state: &PlayerState) {
        let _ = self.0.send(state.clone());
    }
}

fn next_state(states: &mpsc::Receiver<PlayerState>) -> PlayState {
    states
        .recv_timeout(Duration::from_secs(10))
        .expect("a Player state arrives")
        .play_state
}

#[test]
fn a_track_enqueued_and_played_reaches_the_output_and_quit_stops_every_thread() {
    let output = RecordingOutput::new(44_100, 2);
    let (tx, states) = mpsc::channel();
    let app = rejive::start(
        Box::new(output.clone()),
        ChannelSink(tx),
        rejive::persistence::Forget,
        Default::default(),
    );

    assert_eq!(
        next_state(&states),
        PlayState::Stopped,
        "a first launch starts with nothing"
    );
    app.send(Message::Enqueue(vec![fixture("ramp-16-44100-stereo.flac")]));
    assert_eq!(next_state(&states), PlayState::Paused);
    app.send(Message::Play);
    assert_eq!(next_state(&states), PlayState::Playing);
    assert_eq!(
        next_state(&states),
        PlayState::Stopped,
        "the Track plays to its end"
    );
    assert_eq!(
        output.recorded().len(),
        22_050 * 2,
        "the whole Track reached the output"
    );

    // Quit must return: every thread stops and is joined.
    let (done_tx, done) = mpsc::channel();
    std::thread::spawn(move || {
        app.quit();
        let _ = done_tx.send(());
    });
    done.recv_timeout(Duration::from_secs(5))
        .expect("quit stops and joins every thread");
}

#[test]
fn two_tracks_play_back_to_back_and_the_ui_can_read_the_clock() {
    let output = RecordingOutput::new(44_100, 2);
    let (tx, states) = mpsc::channel();
    let app = rejive::start(
        Box::new(output.clone()),
        ChannelSink(tx),
        rejive::persistence::Forget,
        Default::default(),
    );
    let clock = app.clock();

    app.send(Message::Enqueue(vec![
        fixture("ramp-16-44100-stereo.flac"),
        fixture("ramp-16-44100-stereo.wav"),
    ]));
    app.send(Message::Play);
    let mut seen = Vec::new();
    loop {
        let state = states
            .recv_timeout(Duration::from_secs(10))
            .expect("a Player state arrives");
        let title = state
            .current
            .map(|e| e.path.extension().unwrap().to_owned());
        seen.push((title, state.play_state));
        if state.play_state == PlayState::Stopped && seen.len() > 1 {
            break;
        }
    }
    let flac = Some("flac".into());
    let wav = Some("wav".into());
    assert_eq!(
        seen,
        [
            (None, PlayState::Stopped),
            (flac.clone(), PlayState::Paused),
            (flac.clone(), PlayState::Playing),
            (wav, PlayState::Playing),
            (flac, PlayState::Stopped),
        ]
    );
    assert_eq!(
        output.recorded().len(),
        2 * 22_050 * 2,
        "no gap, nothing lost"
    );
    assert_eq!(clock.total(), Some(Duration::from_millis(500)));
    app.quit();
}

/// Rejive launched on the database in `dir`, as `main` does it.
fn launch(
    dir: &Path,
) -> (
    rejive::App,
    rejive_library::Writer,
    mpsc::Receiver<PlayerState>,
) {
    let database = rejive_library::Database::open(dir).unwrap().database;
    let saved = rejive::persistence::saved(&database);
    let writer = database.into_writer(|e| panic!("save failed: {e}"));
    let (tx, states) = mpsc::channel();
    let app = rejive::start(
        Box::new(RecordingOutput::manual(44_100, 2)),
        ChannelSink(tx),
        rejive::persistence::DatabaseStore::new(writer.saver()),
        saved,
    );
    (app, writer, states)
}

fn settle(states: &mpsc::Receiver<PlayerState>) -> Option<PlayerState> {
    let mut last = None;
    while let Ok(state) = states.recv_timeout(Duration::from_millis(300)) {
        last = Some(state);
    }
    last
}

#[test]
fn relaunched_rejive_has_the_same_queue_paused_where_it_was_left() {
    let dir = tempfile::tempdir().unwrap();
    let (app, writer, states) = launch(dir.path());
    app.send(Message::Enqueue(vec![
        fixture("ramp-16-44100-stereo.flac"),
        fixture("ramp-16-44100-stereo.wav"),
    ]));
    app.send(Message::Next);
    app.send(Message::Seek(Duration::from_millis(200)));
    app.send(Message::SetVolume(0.3));
    app.send(Message::SetRandom(true));
    settle(&states);
    app.quit();
    drop(writer);

    let (app, writer, states) = launch(dir.path());
    let state = settle(&states).expect("the restored state is published");
    let current = state.current.expect("a Current Track");
    assert_eq!(current.path, fixture("ramp-16-44100-stereo.wav"));
    assert_eq!(state.play_state, PlayState::Paused, "never autoplays");
    assert_eq!((state.volume, state.random), (0.3, true));
    app.quit();
    drop(writer);
}
