//! Turning dropped or command-line paths into Tracks for the Queue (spec §6.5,
//! §7.3): folders walked recursively, tags read with the untagged fallback
//! (spec §4.2). On real temp folders and the committed test audio.

use std::fs;
use std::path::{Path, PathBuf};

use std::time::Duration;

use rejive_library::{expand, read_track};

fn touch(root: &Path, rel: &str) -> PathBuf {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, b"").unwrap();
    path
}

#[test]
fn folders_are_walked_in_name_order_keeping_only_music_and_dropped_items_keep_their_order() {
    let root = tempfile::tempdir().unwrap();
    let r = root.path();
    touch(r, "Album/02 Two.flac");
    touch(r, "Album/01 One.MP3");
    touch(r, "Album/cover.jpg");
    touch(r, "Album/notes.txt");
    touch(r, "Album/._01 One.MP3"); // macOS metadata on a network share
    touch(r, "Album/CD2/01 Three.ogg");
    touch(r, "Album/CD2/02 Four.m4a");
    touch(r, "Album/Bonus.wav");
    let single = touch(r, "Elsewhere/song.aiff");
    let unsupported = touch(r, "Elsewhere/readme.txt");

    let found = expand(&[
        single.clone(),
        r.join("Album"),
        unsupported,
        r.join("Not there"),
    ]);
    let rel: Vec<_> = found
        .iter()
        .map(|p| p.strip_prefix(r).unwrap().to_path_buf())
        .collect();
    assert_eq!(
        rel,
        [
            "Elsewhere/song.aiff",
            "Album/01 One.MP3",
            "Album/02 Two.flac",
            "Album/Bonus.wav",
            "Album/CD2/01 Three.ogg",
            "Album/CD2/02 Four.m4a",
        ]
        .map(PathBuf::from)
    );
}

fn audio(rel: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/audio")
        .join(rel)
}

#[test]
fn a_tagged_track_reads_its_title_artist_album_and_duration() {
    let track = read_track(&audio("ramp-16-44100-stereo.flac"));
    assert_eq!(track.path, audio("ramp-16-44100-stereo.flac"));
    assert_eq!(track.title, "Ramp 16/44.1 FLAC");
    assert_eq!(track.artist, "Rejive Test Artist");
    assert_eq!(track.album, "Rejive Fixtures");
    assert_eq!(track.duration, Some(Duration::from_millis(500)));

    let mp3 = read_track(&audio("sine-44100-stereo.mp3"));
    assert_eq!(
        (mp3.title.as_str(), mp3.artist.as_str()),
        ("Sine MP3", "Rejive Test Artist")
    );
    let ms = mp3.duration.expect("a duration").as_millis();
    assert!((450..=600).contains(&ms), "{ms} ms");
}

#[test]
fn an_untagged_track_is_named_from_its_file_and_folders() {
    let track = read_track(&audio(
        "untagged/Fallback Artist/Fallback Album/Untagged Track.flac",
    ));
    assert_eq!(
        (
            track.title.as_str(),
            track.artist.as_str(),
            track.album.as_str()
        ),
        ("Untagged Track", "Fallback Artist", "Fallback Album")
    );
    assert_eq!(track.duration, Some(Duration::from_millis(500)));
}

#[test]
fn a_file_that_cannot_be_read_still_gets_a_name() {
    let root = tempfile::tempdir().unwrap();
    let broken = touch(root.path(), "Some Artist/Some Album/Broken.flac");
    let track = read_track(&broken);
    assert_eq!(
        (
            track.title.as_str(),
            track.artist.as_str(),
            track.album.as_str(),
            track.duration
        ),
        ("Broken", "Some Artist", "Some Album", None)
    );
}

#[test]
fn a_track_with_no_folders_above_it_is_by_unknown() {
    let track = read_track(Path::new("/lonely.flac"));
    assert_eq!(
        (track.artist.as_str(), track.album.as_str()),
        ("Unknown", "Unknown")
    );
}
