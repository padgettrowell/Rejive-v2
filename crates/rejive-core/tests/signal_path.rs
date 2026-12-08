//! The Signal path line under the Player (spec §3.4).

use rejive_core::{Quality, SignalPath};

fn path(format: &str, quality: Quality, rate: u32, output_rate: u32) -> String {
    SignalPath {
        format: format.into(),
        quality,
        rate,
        output_rate,
    }
    .to_string()
}

#[test]
fn a_lossless_track_at_the_devices_rate_shows_its_bits_and_rate() {
    let bits = Quality::Lossless { bits: Some(24) };
    assert_eq!(path("FLAC", bits, 96_000, 96_000), "FLAC 24/96 → 96 kHz");
}

#[test]
fn a_lossy_track_shows_its_bitrate_and_whether_it_was_resampled() {
    let kbps = Quality::Lossy { kbps: Some(320) };
    assert_eq!(
        path("MP3", kbps, 44_100, 48_000),
        "MP3 320 → 48 kHz (resampled)"
    );
}

#[test]
fn rates_that_are_not_whole_kilohertz_keep_their_decimals() {
    let bits = Quality::Lossless { bits: Some(16) };
    assert_eq!(
        path("WAV", bits, 44_100, 48_000),
        "WAV 16/44.1 → 48 kHz (resampled)"
    );
    assert_eq!(
        path("AIFF", bits, 88_200, 88_200),
        "AIFF 16/88.2 → 88.2 kHz"
    );
}

#[test]
fn what_the_file_does_not_say_is_left_out() {
    let lossy = Quality::Lossy { kbps: None };
    assert_eq!(path("AAC", lossy, 44_100, 44_100), "AAC → 44.1 kHz");
    let lossless = Quality::Lossless { bits: None };
    assert_eq!(
        path("ALAC", lossless, 96_000, 48_000),
        "ALAC 96 → 48 kHz (resampled)"
    );
}
