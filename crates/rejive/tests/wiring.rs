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
    let app = rejive::start(Box::new(output.clone()), ChannelSink(tx));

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
