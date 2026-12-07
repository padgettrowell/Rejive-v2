//! The engine, driven through its public API into a recording `AudioOutput`
//! (spec §10.1). The fixtures and their ramp formula are in testdata/audio.

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use rejive_audio::Engine;
use rejive_audio::testing::RecordingOutput;
use rejive_core::{EntryId, Message, NextTrack, Player, PlayerCommand};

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

/// Play this fixture as Queue entry `entry`.
fn play(entry: u64, name: &str) -> PlayerCommand {
    PlayerCommand::Play {
        entry: EntryId(entry),
        path: fixture(name),
    }
}

/// Follow the Track being decoded with this fixture, as Queue entry `entry`.
fn set_next(entry: u64, name: &str) -> PlayerCommand {
    PlayerCommand::SetNext(Some(NextTrack {
        entry: EntryId(entry),
        path: fixture(name),
    }))
}

/// Every report up to and including the end of the Queue.
fn wait_for_end(rx: &mpsc::Receiver<Message>) -> Vec<Message> {
    let mut reports = Vec::new();
    loop {
        let message = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("the engine reports the end of the Track");
        let done = message == Message::TrackEnded;
        reports.push(message);
        if done {
            return reports;
        }
    }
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
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    wait_for_end(&rx);
    assert_exact_ramp(&output.recorded(), 16, 22_050);
}

#[test]
fn a_24_bit_track_at_the_outputs_rate_arrives_sample_exact() {
    let (mut engine, output, rx) = engine(96_000);
    engine.send(play(1, "ramp-24-96000-stereo.flac"));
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
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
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
    engine.send(play(1, "sine-44100-stereo.mp3"));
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
    engine.send(play(1, "ramp-16-44100-stereo.flac"));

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

#[test]
fn the_next_track_follows_without_a_gap_or_a_lost_frame() {
    let (mut engine, output, rx) = engine(44_100);
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    engine.send(set_next(
        2,
        "untagged/Fallback Artist/Fallback Album/Untagged Track.flac",
    ));
    let reports = wait_for_end(&rx);

    assert!(
        reports.contains(&Message::TrackStarted(EntryId(2))),
        "the core hears the next Track start: {reports:?}"
    );
    // Both files hold the same 16-bit ramp, so the output is that ramp twice,
    // back to back.
    let recorded = output.recorded();
    assert_eq!(recorded.len(), 2 * 22_050 * 2);
    assert_exact_ramp(&recorded[..22_050 * 2], 16, 22_050);
    assert_exact_ramp(&recorded[22_050 * 2..], 16, 22_050);
}

/// Pull exactly `frames` frames from a manual output, waiting for the engine.
fn pull_exactly(output: &RecordingOutput, frames: usize) {
    let mut pulled = 0;
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while pulled < frames {
        pulled += output.pull(frames - pulled);
        assert!(std::time::Instant::now() < deadline, "the engine stalled");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn manual_engine(
    rate: u32,
) -> (
    rejive_audio::EngineHandle,
    RecordingOutput,
    mpsc::Receiver<Message>,
) {
    let output = RecordingOutput::manual(rate, 2);
    let (tx, rx) = mpsc::channel();
    let handle = Engine::spawn(Box::new(output.clone()), move |m| {
        let _ = tx.send(m);
    });
    (handle, output, rx)
}

/// Reports that arrive within `wait`.
fn reports_within(rx: &mpsc::Receiver<Message>, wait: Duration) -> Vec<Message> {
    std::thread::sleep(wait);
    rx.try_iter().collect()
}

#[test]
fn the_core_hears_the_next_track_start_when_it_is_heard_not_when_it_is_decoded() {
    let (mut engine, output, rx) = manual_engine(44_100);
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    engine.send(set_next(
        2,
        "untagged/Fallback Artist/Fallback Album/Untagged Track.flac",
    ));

    // Both Tracks fit in the ring and are decoded long before they're heard.
    pull_exactly(&output, 22_049);
    let before = reports_within(&rx, Duration::from_millis(100));
    assert!(
        !before.contains(&Message::TrackStarted(EntryId(2))),
        "one frame before the join, the next Track isn't heard yet: {before:?}"
    );

    pull_exactly(&output, 2);
    let after = reports_within(&rx, Duration::from_millis(100));
    assert!(
        after.contains(&Message::TrackStarted(EntryId(2))),
        "once its first frame is pulled, the next Track has started: {after:?}"
    );
}

#[test]
fn a_resampled_track_hands_over_to_the_next_without_a_gap() {
    let (mut engine, output, rx) = engine(48_000);
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    engine.send(set_next(2, "ramp-24-48000-stereo.wav"));
    wait_for_end(&rx);

    // 0.5 s resamples to exactly 24,000 frames. The second Track is at the
    // output's rate, so it must follow intact from the very next frame.
    let recorded = output.recorded();
    assert_eq!(recorded.len(), 2 * 24_000 * 2, "no frame added or lost");
    assert_exact_ramp(&recorded[24_000 * 2..], 24, 24_000);
}

/// Pull from a manual output until the engine reports the end of the Queue.
fn pull_to_end(output: &RecordingOutput, rx: &mpsc::Receiver<Message>) -> Vec<Message> {
    let mut reports = Vec::new();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        output.pull(4_096);
        for message in rx.try_iter() {
            let done = message == Message::TrackEnded;
            reports.push(message);
            if done {
                return reports;
            }
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the Queue never ended"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn seeking_carries_on_from_exactly_the_frame_sought() {
    let (mut engine, output, rx) = manual_engine(44_100);
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    pull_exactly(&output, 1_000);
    // Let the engine fill the ring ahead, so the seek has audio to discard.
    std::thread::sleep(Duration::from_millis(50));
    engine.send(PlayerCommand::Seek(Duration::from_millis(250)));
    // Give the engine time to act on it before the output pulls again.
    std::thread::sleep(Duration::from_millis(50));
    pull_to_end(&output, &rx);

    // 1,000 frames from the top, then from frame 11,025 (0.25 s) to the end.
    let recorded = output.recorded();
    assert_eq!(recorded.len(), (1_000 + 11_025) * 2);
    for (i, &got) in recorded.iter().enumerate() {
        let (n, channel) = ((i / 2) as i64, (i % 2) as i64);
        let frame = if n < 1_000 { n } else { n - 1_000 + 11_025 };
        let want = ramp_f32(16, frame, channel);
        assert!(
            got == want,
            "output frame {n} channel {channel}: got {got}, expected ramp frame {frame} ({want})"
        );
    }
}

#[test]
fn the_clock_reads_the_position_in_the_track_being_heard() {
    let (mut engine, output, rx) = manual_engine(44_100);
    let clock = engine.clock();
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    engine.send(set_next(
        2,
        "untagged/Fallback Artist/Fallback Album/Untagged Track.flac",
    ));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(clock.elapsed(), Duration::ZERO, "nothing heard yet");

    pull_exactly(&output, 4_410);
    assert_eq!(clock.elapsed(), Duration::from_millis(100));

    engine.send(PlayerCommand::Seek(Duration::from_millis(300)));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(
        clock.elapsed(),
        Duration::from_millis(300),
        "straight after a seek"
    );
    pull_exactly(&output, 4_410);
    assert_eq!(clock.elapsed(), Duration::from_millis(400));

    // Into the next Track: the clock starts again from its beginning.
    pull_exactly(&output, 4_410 + 2_205);
    reports_within(&rx, Duration::from_millis(50));
    assert_eq!(clock.elapsed(), Duration::from_millis(50));
}

#[test]
fn the_core_hears_the_position_once_per_second_of_audio_played() {
    let (mut engine, output, rx) = manual_engine(44_100);
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    // The Track is only 0.5 s long, so play its first quarter-second four
    // times over. Seeking back each time discards audio that wasn't played.
    for _ in 0..3 {
        std::thread::sleep(Duration::from_millis(50));
        pull_exactly(&output, 11_025);
        engine.send(PlayerCommand::Seek(Duration::ZERO));
    }
    std::thread::sleep(Duration::from_millis(50));
    pull_exactly(&output, 11_024);
    let before = reports_within(&rx, Duration::from_millis(50));
    assert!(
        !before.iter().any(|m| matches!(m, Message::Position(_))),
        "a frame short of a second played: {before:?}"
    );

    pull_exactly(&output, 1);
    let after = reports_within(&rx, Duration::from_millis(50));
    assert_eq!(after, [Message::Position(Duration::from_millis(250))]);
}

#[test]
fn volume_follows_a_cubic_curve() {
    let (mut engine, output, rx) = engine(44_100);
    engine.send(PlayerCommand::SetVolume(0.5));
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    wait_for_end(&rx);

    // Half volume is 0.5³ = 0.125 of full scale: exact in f32.
    let recorded = output.recorded();
    assert_eq!(recorded.len(), 22_050 * 2);
    for (i, &got) in recorded.iter().enumerate() {
        let want = ramp_f32(16, (i / 2) as i64, (i % 2) as i64) * 0.125;
        assert!(got == want, "sample {i}: got {got}, expected {want}");
    }
}

#[test]
fn playing_a_track_whose_file_has_gone_reports_it_missing() {
    let (mut engine, output, rx) = engine(44_100);
    engine.send(play(1, "gone.flac"));
    let reports = reports_within(&rx, Duration::from_millis(100));
    assert_eq!(reports, [Message::TrackMissing(EntryId(1))]);
    assert!(output.recorded().is_empty());
}

#[test]
fn a_missing_next_track_is_reported_in_time_for_the_core_to_choose_another() {
    let (mut engine, output, rx) = manual_engine(44_100);
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    engine.send(set_next(2, "gone.flac"));
    pull_exactly(&output, 1_000);
    let reports = reports_within(&rx, Duration::from_millis(100));
    assert_eq!(reports, [Message::TrackMissing(EntryId(2))]);

    engine.send(set_next(
        3,
        "untagged/Fallback Artist/Fallback Album/Untagged Track.flac",
    ));
    let reports = pull_to_end(&output, &rx);
    assert!(
        reports.contains(&Message::TrackStarted(EntryId(3))),
        "{reports:?}"
    );
    let recorded = output.recorded();
    assert_eq!(recorded.len(), 2 * 22_050 * 2);
    assert_exact_ramp(&recorded[22_050 * 2..], 16, 22_050);
}

#[test]
fn a_next_track_set_after_the_old_one_was_decoded_follows_it() {
    let (mut engine, output, rx) = manual_engine(44_100);
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    engine.send(set_next(2, "ramp-16-44100-stereo.wav"));
    // Both are decoded into the ring well before the first is over, so by the
    // time the core changes its mind, Track 2 is already on its way.
    pull_exactly(&output, 1_000);
    std::thread::sleep(Duration::from_millis(50));
    engine.send(set_next(3, "ramp-16-44100-stereo.aiff"));

    let reports = pull_to_end(&output, &rx);
    let started: Vec<_> = reports
        .iter()
        .filter(|m| matches!(m, Message::TrackStarted(_)))
        .collect();
    assert_eq!(
        started,
        [
            &Message::TrackStarted(EntryId(2)),
            &Message::TrackStarted(EntryId(3))
        ]
    );
    assert_eq!(output.recorded().len(), 3 * 22_050 * 2);
}

#[test]
fn the_clock_knows_how_long_the_track_being_heard_is() {
    let (mut engine, output, rx) = manual_engine(44_100);
    let clock = engine.clock();
    assert_eq!(clock.total(), None, "nothing playing");
    engine.send(play(1, "ramp-16-44100-stereo.flac"));
    engine.send(set_next(2, "ramp-24-96000-stereo.flac"));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(clock.total(), Some(Duration::from_millis(500)));

    pull_exactly(&output, 22_050 + 1);
    reports_within(&rx, Duration::from_millis(50));
    assert_eq!(clock.total(), Some(Duration::from_millis(500)));
}
