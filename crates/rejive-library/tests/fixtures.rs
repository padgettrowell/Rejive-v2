//! The committed test audio (`testdata/audio`) matches its hand-written manifest,
//! as Symphonia and lofty see it. Every later engine and Rescan test trusts these
//! files, so they're checked here first (spec §10.2).

use std::fs::File;
use std::path::{Path, PathBuf};

use lofty::file::FileType;
use lofty::prelude::*;
use serde::Deserialize;
use symphonia::core::codecs::audio::AudioCodecId;
use symphonia::core::codecs::audio::well_known::*;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

#[derive(Deserialize)]
struct Manifest {
    tags: CommonTags,
    file: Vec<Fixture>,
}

#[derive(Deserialize)]
struct CommonTags {
    artist: String,
    album_artist: String,
    album: String,
    genre: String,
    year: u16,
    disc: u32,
}

#[derive(Deserialize)]
struct Fixture {
    path: String,
    format: String,
    signal: String,
    sample_rate: u32,
    bit_depth: Option<u8>,
    channels: u8,
    tags: String,
    title: Option<String>,
    track: Option<u32>,
    art: bool,
}

fn audio_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/audio")
}

fn manifest() -> Manifest {
    let text = std::fs::read_to_string(audio_dir().join("manifest.toml")).expect("manifest exists");
    toml::from_str(&text).expect("manifest parses")
}

/// The codec Symphonia finds in the file's default audio track.
fn codec_of(path: &Path) -> AudioCodecId {
    let mss = MediaSourceStream::new(Box::new(File::open(path).unwrap()), Default::default());
    let format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap_or_else(|e| panic!("{}: Symphonia can't open it: {e}", path.display()));
    let track = format
        .default_track(TrackType::Audio)
        .expect("an audio track");
    track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .expect("audio codec parameters")
        .codec
}

fn expected_codecs(fixture: &Fixture) -> (&'static [AudioCodecId], FileType) {
    match fixture.format.as_str() {
        "flac" => (&[CODEC_ID_FLAC], FileType::Flac),
        "wav" => (&[CODEC_ID_PCM_S16LE, CODEC_ID_PCM_S24LE], FileType::Wav),
        "aiff" => (&[CODEC_ID_PCM_S16BE, CODEC_ID_PCM_S24BE], FileType::Aiff),
        "alac" => (&[CODEC_ID_ALAC], FileType::Mp4),
        "aac" => (&[CODEC_ID_AAC], FileType::Mp4),
        "mp3" => (&[CODEC_ID_MP3], FileType::Mpeg),
        "vorbis" => (&[CODEC_ID_VORBIS], FileType::Vorbis),
        other => panic!("unknown format {other} in the manifest"),
    }
}

/// Record a mismatch instead of stopping, so one run reports every bad fixture.
macro_rules! check {
    ($errors:ident, $cond:expr, $($msg:tt)+) => {
        if !$cond {
            $errors.push(format!($($msg)+));
        }
    };
}

macro_rules! check_eq {
    ($errors:ident, $left:expr, $right:expr, $($msg:tt)+) => {
        match (&$left, &$right) {
            (left, right) => {
                if left != right {
                    $errors.push(format!("{}: got {left:?}, expected {right:?}", format!($($msg)+)));
                }
            }
        }
    };
}

#[test]
fn every_fixture_matches_the_manifest() {
    let manifest = manifest();
    let common = &manifest.tags;
    let mut errors = Vec::new();
    for fixture in &manifest.file {
        let path = audio_dir().join(&fixture.path);
        let name = &fixture.path;
        if !path.is_file() {
            errors.push(format!("{name}: missing; run testdata/generate.py"));
            continue;
        }

        let (codecs, file_type) = expected_codecs(fixture);
        let codec = codec_of(&path);
        check!(
            errors,
            codecs.contains(&codec),
            "{name}: Symphonia sees codec {codec:?}"
        );

        let tagged = lofty::read_from_path(&path).unwrap_or_else(|e| panic!("{name}: lofty: {e}"));
        check_eq!(errors, tagged.file_type(), file_type, "{name}: container");

        let props = tagged.properties();
        check_eq!(
            errors,
            props.sample_rate(),
            Some(fixture.sample_rate),
            "{name}: sample rate"
        );
        check_eq!(
            errors,
            props.channels(),
            Some(fixture.channels),
            "{name}: channels"
        );
        if let Some(bits) = fixture.bit_depth {
            check_eq!(errors, props.bit_depth(), Some(bits), "{name}: bit depth");
        }
        // 0.5 s long. Lossy encoders pad by a frame or two, so allow 60 ms either way.
        let tolerance = if fixture.signal == "ramp" { 2 } else { 60 };
        let ms = props.duration().as_millis() as i64;
        check!(
            errors,
            (ms - 500).abs() <= tolerance,
            "{name}: duration {ms} ms, expected 500 ± {tolerance}"
        );

        // A file can carry several tags (WAV: RIFF INFO plus ID3v2), and not every
        // tag type holds every field, so read each field from the first tag that has it.
        let tags = tagged.tags();
        let text = |key: ItemKey| {
            tags.iter()
                .find_map(|t| t.get_string(key).map(str::to_owned))
        };
        let number = |f: fn(&lofty::tag::Tag) -> Option<u32>| tags.iter().find_map(f);
        match fixture.tags.as_str() {
            "none" => {
                // Encoders always leave a vendor/encoder string; "untagged" means no
                // descriptive tags, so the Library's filename fallback applies (§4.2).
                let descriptive = [
                    ItemKey::TrackTitle,
                    ItemKey::TrackArtist,
                    ItemKey::AlbumTitle,
                    ItemKey::AlbumArtist,
                ]
                .into_iter()
                .filter_map(|k| text(k).map(|v| format!("{k:?}={v}")))
                .collect::<Vec<_>>();
                check!(
                    errors,
                    descriptive.is_empty(),
                    "{name}: should carry no tags, has {descriptive:?}"
                );
            }
            "full" => {
                if tags.is_empty() {
                    errors.push(format!("{name}: has no tags"));
                    continue;
                }
                check_eq!(
                    errors,
                    text(ItemKey::TrackTitle),
                    fixture.title.clone(),
                    "{name}: title"
                );
                check_eq!(
                    errors,
                    text(ItemKey::TrackArtist),
                    Some(common.artist.clone()),
                    "{name}: artist"
                );
                check_eq!(
                    errors,
                    text(ItemKey::AlbumArtist),
                    Some(common.album_artist.clone()),
                    "{name}: album artist"
                );
                check_eq!(
                    errors,
                    text(ItemKey::AlbumTitle),
                    Some(common.album.clone()),
                    "{name}: album"
                );
                check_eq!(
                    errors,
                    text(ItemKey::Genre),
                    Some(common.genre.clone()),
                    "{name}: genre"
                );
                check_eq!(
                    errors,
                    number(|t| t.track()),
                    fixture.track,
                    "{name}: track number"
                );
                check_eq!(
                    errors,
                    number(|t| t.disk()),
                    Some(common.disc),
                    "{name}: disc number"
                );
                check_eq!(
                    errors,
                    tags.iter().find_map(|t| t.date()).map(|d| d.year),
                    Some(common.year),
                    "{name}: year"
                );
            }
            other => panic!("{name}: unknown tags value {other}"),
        }

        let has_art = tagged.tags().iter().any(|t| !t.pictures().is_empty());
        check_eq!(errors, has_art, fixture.art, "{name}: embedded art");
    }

    assert!(
        errors.is_empty(),
        "fixtures don't match the manifest:\n{}",
        errors.join("\n")
    );
}

/// The manifest's ramp: sample = wrap_b(n * step + c * 2^(b-2)).
fn ramp(bits: u8, frame: i64, channel: i64) -> i32 {
    let step = match bits {
        16 => 37,
        24 => 9473,
        other => panic!("no ramp defined for {other}-bit"),
    };
    let modulus = 1i64 << bits;
    let half = modulus / 2;
    let raw = frame * step + channel * (1i64 << (bits - 2));
    ((raw + half).rem_euclid(modulus) - half) as i32
}

/// Every sample of the file, interleaved, as Symphonia decodes it to i32.
fn decode_i32(path: &Path) -> Vec<i32> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error;

    let mss = MediaSourceStream::new(Box::new(File::open(path).unwrap()), Default::default());
    let mut format = symphonia::default::get_probe()
        .probe(
            &Hint::new(),
            mss,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .unwrap();
    let track = format.default_track(TrackType::Audio).unwrap();
    let track_id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(
            track.codec_params.as_ref().unwrap().audio().unwrap(),
            &AudioDecoderOptions::default(),
        )
        .unwrap();
    let mut all = Vec::new();
    let mut chunk = Vec::new();
    while let Some(packet) = format.next_packet().unwrap() {
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                chunk.resize(buf.samples_interleaved(), 0i32);
                buf.copy_to_slice_interleaved(&mut chunk);
                all.extend_from_slice(&chunk);
            }
            Err(Error::DecodeError(e)) => panic!("{}: decode error {e}", path.display()),
            Err(e) => panic!("{}: {e}", path.display()),
        }
    }
    all
}

#[test]
fn lossless_fixtures_decode_to_the_exact_ramp() {
    let mut errors = Vec::new();
    for fixture in manifest().file.iter().filter(|f| f.signal == "ramp") {
        let name = &fixture.path;
        let bits = fixture
            .bit_depth
            .expect("ramps are lossless, with a bit depth");
        let channels = i64::from(fixture.channels);
        let samples = decode_i32(&audio_dir().join(name));

        let frames = fixture.sample_rate as usize / 2;
        if samples.len() != frames * channels as usize {
            errors.push(format!(
                "{name}: {} samples, expected {} (0.5 s × {channels} channels)",
                samples.len(),
                frames * channels as usize
            ));
            continue;
        }
        // Symphonia scales every integer format to the full i32 range, so a b-bit
        // sample arrives shifted left by 32 - b with the low bits zero.
        let shift = 32 - u32::from(bits);
        let first_bad = samples.iter().enumerate().find_map(|(i, &got)| {
            let (frame, channel) = ((i as i64) / channels, (i as i64) % channels);
            let want = ramp(bits, frame, channel);
            (got >> shift != want || got & ((1 << shift) - 1) != 0).then(|| {
                format!(
                    "{name}: frame {frame} channel {channel}: got {} (raw {got}), expected {want}",
                    got >> shift
                )
            })
        });
        errors.extend(first_bad);
    }
    assert!(
        errors.is_empty(),
        "lossless fixtures aren't bit-exact:\n{}",
        errors.join("\n")
    );
}
