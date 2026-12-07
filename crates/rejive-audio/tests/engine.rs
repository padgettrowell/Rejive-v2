//! The engine, driven through its public API into a recording `AudioOutput`
//! (spec §10.1). The fixtures and their ramp formula are in testdata/audio.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use rejive_audio::Engine;
use rejive_audio::testing::RecordingOutput;
use rejive_core::{Message, Player, PlayerCommand};

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/audio")
        .join(name)
}

/// The manifest's ramp, as the f32 a b-bit sample converts to (sample / 2^(b-1)).
fn ramp_f32(bits: u32, frame: i64, channel: i64) -> f32 {
    let step = if bits == 16 { 37 } else { 9473 };
    let modulus = 1i64 << bits;
    let half = modulus / 2;
    let raw = frame * step + channel * (1i64 << (bits - 2));
    let sample = (raw + half).rem_euclid(modulus) - half;
    sample as f32 / half as f32
}

/// Start an engine on a recording output; engine reports arrive on the receiver.
fn engine(
    rate: u32,
) -> (
    rejive_audio::EngineHandle,
    RecordingOutput,
    mpsc::Receiver<Message>,
) {
    let output = RecordingOutput::new(rate, 2);
    let (tx, rx) = mpsc::channel();
    let handle = Engine::spawn(Box::new(output.clone()), move |m| {
        let _ = tx.send(m);
    });
    (handle, output, rx)
}

fn wait_for_end(rx: &mpsc::Receiver<Message>) {
    let message = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("the engine reports the end of the Track");
    assert_eq!(message, Message::TrackEnded);
}

fn assert_exact_ramp(recorded: &[f32], bits: u32, frames: usize) {
    assert_eq!(
        recorded.len(),
        frames * 2,
        "every frame arrives, none extra"
    );
    for (i, &got) in recorded.iter().enumerate() {
        let (frame, channel) = ((i / 2) as i64, (i % 2) as i64);
        let want = ramp_f32(bits, frame, channel);
        assert!(
            got == want,
            "frame {frame} channel {channel}: got {got}, expected {want}"
        );
    }
}

#[test]
fn a_16_bit_track_at_the_outputs_rate_arrives_sample_exact() {
    let (mut engine, output, rx) = engine(44_100);
    engine.send(PlayerCommand::Play(fixture("ramp-16-44100-stereo.flac")));
    wait_for_end(&rx);
    assert_exact_ramp(&output.recorded(), 16, 22_050);
}

#[test]
fn a_24_bit_track_at_the_outputs_rate_arrives_sample_exact() {
    let (mut engine, output, rx) = engine(96_000);
    engine.send(PlayerCommand::Play(fixture("ramp-24-96000-stereo.flac")));
    wait_for_end(&rx);
    assert_exact_ramp(&output.recorded(), 24, 48_000);
}

/// The frequency of a recorded stereo signal, from rising zero crossings in its
/// left channel, skipping the first and last 50 ms (encoder and resampler edges).
fn frequency_hz(recorded: &[f32], rate: u32) -> f64 {
    let left: Vec<f32> = recorded.iter().step_by(2).copied().collect();
    let edge = (rate / 20) as usize;
    let middle = &left[edge..left.len() - edge];
    let rising = middle
        .windows(2)
        .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
        .count();
    rising as f64 * f64::from(rate) / middle.len() as f64
}

#[test]
fn a_track_at_another_rate_is_resampled_to_the_outputs_length() {
    let (mut engine, output, rx) = engine(48_000);
    engine.send(PlayerCommand::Play(fixture("ramp-16-44100-stereo.flac")));
    wait_for_end(&rx);
    // Exactly 22,050 frames at 44.1 kHz is 0.5 s: 24,000 frames at 48 kHz.
    let frames = output.recorded().len() as i64 / 2;
    assert!(
        (frames - 24_000).abs() <= 100,
        "{frames} frames, expected about 24,000"
    );
}

#[test]
fn a_track_at_another_rate_keeps_its_pitch() {
    let (mut engine, output, rx) = engine(48_000);
    engine.send(PlayerCommand::Play(fixture("sine-44100-stereo.mp3")));
    wait_for_end(&rx);
    let hz = frequency_hz(&output.recorded(), 48_000);
    assert!(
        (hz - 1000.0).abs() < 10.0,
        "the 1 kHz sine plays at {hz:.1} Hz"
    );
}

#[test]
fn pause_stops_samples_reaching_the_output_and_resume_carries_on_to_the_end() {
    let output = RecordingOutput::manual(44_100, 2);
    let (tx, rx) = mpsc::channel();
    let mut engine = Engine::spawn(Box::new(output.clone()), move |m| {
        let _ = tx.send(m);
    });
    engine.send(PlayerCommand::Play(fixture("ramp-16-44100-stereo.flac")));

    // Play the first 1,000 frames, as the device would.
    let mut played = 0;
    while played < 1_000 {
        played += output.pull(1_000 - played);
        std::thread::sleep(Duration::from_millis(1));
    }
    // Let the engine fill the ring, then pause with audio still waiting in it.
    std::thread::sleep(Duration::from_millis(50));
    engine.send(PlayerCommand::Pause);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        output.pull(4_096),
        0,
        "nothing reaches the output while paused"
    );
    assert!(rx.try_recv().is_err(), "a paused Track hasn't ended");

    engine.send(PlayerCommand::Resume);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        output.pull(4_096);
        if let Ok(message) = rx.try_recv() {
            assert_eq!(message, Message::TrackEnded);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the Track never ended"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_exact_ramp(&output.recorded(), 16, 22_050);
}
