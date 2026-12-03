//! The `MediaSession` seam from "OS media integration": Rejive's own small interface, with
//! souvlaki behind it. Only this file knows souvlaki exists.

use std::ffi::c_void;
use std::time::Duration;

use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig};

/// What the OS asked Rejive to do.
#[derive(Clone, Debug)]
pub enum Command {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    Other(String),
}

pub struct NowPlaying<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: &'a str,
    pub duration: Duration,
    pub cover: Option<&'a std::path::Path>,
}

pub struct MediaSession {
    controls: MediaControls,
}

impl MediaSession {
    /// `window` is the native window (an HWND on Windows; ignored on macOS).
    pub fn new(window: Option<*mut c_void>, on_command: impl Fn(Command) + Send + 'static) -> Result<Self, String> {
        let config = PlatformConfig { display_name: "Rejive Spike", dbus_name: "rejive_spike", hwnd: window };
        let mut controls = MediaControls::new(config).map_err(|e| format!("MediaControls::new: {e:?}"))?;
        controls
            .attach(move |event| {
                on_command(match event {
                    MediaControlEvent::Play => Command::Play,
                    MediaControlEvent::Pause => Command::Pause,
                    MediaControlEvent::Toggle => Command::Toggle,
                    MediaControlEvent::Next => Command::Next,
                    MediaControlEvent::Previous => Command::Previous,
                    MediaControlEvent::Stop => Command::Stop,
                    other => Command::Other(format!("{other:?}")),
                })
            })
            .map_err(|e| format!("attach: {e:?}"))?;
        Ok(Self { controls })
    }

    pub fn set_track(&mut self, t: &NowPlaying) -> Result<(), String> {
        let cover = t.cover.map(|p| format!("file://{}", p.display()));
        self.controls
            .set_metadata(MediaMetadata {
                title: Some(t.title),
                artist: Some(t.artist),
                album: Some(t.album),
                duration: Some(t.duration),
                cover_url: cover.as_deref(),
            })
            .map_err(|e| format!("set_metadata: {e:?}"))
    }

    pub fn set_state(&mut self, playing: bool, position: Duration) -> Result<(), String> {
        let progress = Some(MediaPosition(position));
        let playback = if playing { MediaPlayback::Playing { progress } } else { MediaPlayback::Paused { progress } };
        self.controls.set_playback(playback).map_err(|e| format!("set_playback: {e:?}"))
    }
}
