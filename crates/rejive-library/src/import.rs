//! Turning dropped or command-line paths into Tracks (spec §6.5, §7.3).

use std::fs;
use std::path::{Path, PathBuf};

use lofty::prelude::*;
use lofty::tag::ItemKey;
use rejive_core::Track;

/// The file extensions Rejive plays (spec §3.1), lower case.
const MUSIC: &[&str] = &["mp3", "flac", "wav", "aiff", "aif", "m4a", "ogg"];

fn is_music(path: &Path) -> bool {
    let hidden = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('.'));
    let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase());
    !hidden && ext.is_some_and(|e| MUSIC.contains(&e.as_str()))
}

/// The music files in `paths`, in the order given: a folder becomes the music
/// beneath it, walked in name order. Anything else, or anything that can't be
/// read, is left out.
pub fn expand(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for path in paths {
        walk(path, &mut found);
    }
    found
}

fn walk(path: &Path, found: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let Ok(entries) = fs::read_dir(path) else {
            return;
        };
        let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        children.sort_by_key(|p| p.file_name().map(|n| n.to_string_lossy().to_lowercase()));
        for child in children {
            walk(&child, found);
        }
    } else if path.is_file() && is_music(path) {
        found.push(path.to_path_buf());
    }
}

/// The Track at `path`, with its tags (spec §4.2). A tag that's missing falls
/// back to the file and folder names: the title to the file's name, the album
/// to its folder and the artist to the folder above, else "Unknown". A file
/// that can't be read gets those names and no duration.
pub fn read_track(path: &Path) -> Track {
    let named = Track::from_path(path.to_path_buf());
    let folder = |up: usize| {
        path.ancestors()
            .nth(up)
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| UNKNOWN.to_owned())
    };
    let tagged = lofty::read_from_path(path).ok();
    // A file can carry several tags (WAV: RIFF INFO and ID3v2); each field
    // comes from the first that has it.
    let text = |key: ItemKey| {
        tagged.as_ref().and_then(|f| {
            f.tags().iter().find_map(|t| {
                t.get_string(key)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
            })
        })
    };
    Track {
        title: text(ItemKey::TrackTitle).unwrap_or(named.title),
        artist: text(ItemKey::TrackArtist)
            .or_else(|| text(ItemKey::AlbumArtist))
            .unwrap_or_else(|| folder(2)),
        album: text(ItemKey::AlbumTitle).unwrap_or_else(|| folder(1)),
        duration: tagged
            .as_ref()
            .map(|f| f.properties().duration())
            .filter(|d| !d.is_zero()),
        path: named.path,
    }
}

const UNKNOWN: &str = "Unknown";
