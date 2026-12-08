//! The player engine: decoding, output and resampling (spec §3, §2.3).
//!
//! [`Engine::spawn`] starts the engine thread. It takes [`PlayerCommand`]s from
//! the core, decodes the Track with Symphonia, and pushes interleaved `f32`
//! samples into a lock-free ring that the [`AudioOutput`] pulls from.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use rejive_core::{EntryId, Message, NextTrack, Player, PlayerCommand, Quality, SignalPath};
use symphonia::core::codecs::audio::well_known::{
    CODEC_ID_AAC, CODEC_ID_ALAC, CODEC_ID_FLAC, CODEC_ID_MP3, CODEC_ID_OPUS, CODEC_ID_VORBIS,
};
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

mod device;
mod output;
mod resample;

pub use device::DeviceOutput;
pub use output::{DeviceChange, OutputSource, PlayClock};
#[cfg(feature = "test-support")]
pub mod testing;

use output::Shared;
use resample::StreamResampler;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;

/// Where the engine's samples go: in Normal mode, the shared output device.
///
/// The output pulls by calling [`OutputSource::fill`] on the source it's given
/// in [`AudioOutput::start`]. On a real device that happens in the real-time
/// callback (spec §2.3).
pub trait AudioOutput: Send {
    /// The rate the output runs at. Normal mode never changes it.
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// Start pulling from `source`. Called before the first samples, and
    /// again after each [`AudioOutput::reopen`]. Tell `change` whenever the
    /// device changes under the stream: switched, gone, or at a new rate.
    fn start(&mut self, source: OutputSource, change: DeviceChange) -> Result<(), String>;
    /// Look at the device again (the system default device, in Normal mode).
    /// If it's the one the stream runs on, at the same rate and channels,
    /// leave the stream running and return `false`. Otherwise stop the stream,
    /// take up the device's rate and channels, and return `true`: `start`
    /// follows. An error (no device at all) also stops the stream.
    fn reopen(&mut self) -> Result<bool, String>;
}

static LOG: std::sync::OnceLock<fn(&str)> = std::sync::OnceLock::new();

/// Send the engine's log lines (underruns, an output that can't be reopened)
/// to `write`, such as the app's log file. Until then they go to stderr.
pub fn log_to(write: fn(&str)) {
    let _ = LOG.set(write);
}

fn log(message: &str) {
    match LOG.get() {
        Some(write) => write(message),
        None => eprintln!("{message}"),
    }
}

/// How much audio the ring holds ahead of the output.
const RING_SECONDS: f64 = 2.0;
/// How long before the end of the Track being decoded the next one is opened,
/// so a slow disk or a Missing file is found out in good time.
const PRIME_AHEAD: Duration = Duration::from_secs(15);
/// How long the engine waits for a command when it has nothing else to do.
const IDLE_POLL: Duration = Duration::from_millis(5);
/// How often the engine tries again to open an output that isn't there.
const REOPEN_RETRY: Duration = Duration::from_secs(1);

pub struct Engine;

impl Engine {
    /// Start the engine thread. Its reports to the core go to `report`.
    pub fn spawn(
        output: Box<dyn AudioOutput>,
        report: impl FnMut(Message) + Send + 'static,
    ) -> EngineHandle {
        let (tx, rx) = crossbeam_channel::unbounded();
        let shared = Shared::new(output.sample_rate());
        let clock = PlayClock::new(Arc::clone(&shared));
        let thread = thread::Builder::new()
            .name("engine".into())
            .spawn(move || EngineThread::new(output, shared, Box::new(report)).run(rx))
            .expect("the engine thread starts");
        EngineHandle {
            commands: tx,
            clock,
            thread: Some(thread),
        }
    }
}

/// The core's handle on the engine thread. Dropping it stops the engine.
pub struct EngineHandle {
    commands: Sender<PlayerCommand>,
    clock: PlayClock,
    thread: Option<thread::JoinHandle<()>>,
}

impl EngineHandle {
    /// The position in the Track being heard, for the UI to draw.
    pub fn clock(&self) -> PlayClock {
        self.clock.clone()
    }
}

impl Player for EngineHandle {
    fn send(&mut self, command: PlayerCommand) {
        // The engine only stops when the handle is dropped, so this can't fail.
        let _ = self.commands.send(command);
    }
}

impl Drop for EngineHandle {
    fn drop(&mut self) {
        // Closing the channel tells the engine thread to finish.
        let (closed, _) = crossbeam_channel::bounded(0);
        self.commands = closed;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Why a Track couldn't be opened.
enum OpenError {
    /// The file has gone.
    Missing,
    Unplayable(String),
}

impl From<String> for OpenError {
    fn from(e: String) -> Self {
        OpenError::Unplayable(e)
    }
}

impl From<&str> for OpenError {
    fn from(e: &str) -> Self {
        OpenError::Unplayable(e.to_string())
    }
}

/// A Track being decoded.
struct Decoding {
    entry: EntryId,
    path: PathBuf,
    rate: u32,
    time_base: Option<TimeBase>,
    /// After a seek: decoded frames before this timestamp are dropped.
    skip_until: Option<Timestamp>,
    /// The Track's length in frames, when the file says.
    num_frames: Option<u64>,
    /// Frames decoded so far, at the Track's rate.
    decoded: u64,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    channels: usize,
    /// Present only when the Track's rate differs from the output's.
    resampler: Option<StreamResampler>,
    /// Decoded samples not yet in the ring, already in the output's layout and rate.
    pending: Vec<f32>,
    finished: bool,
    /// How it reaches the output.
    signal: SignalPath,
}

/// Where a following Track starts in the ring, and what to tell the core when
/// that frame is heard.
struct Boundary {
    /// The ring frame it starts at.
    at: u64,
    track: NextTrack,
    total: Option<Duration>,
    signal: SignalPath,
}

impl Decoding {
    /// After a seek, how many frames of a packet starting at `pts` come before
    /// the point sought. Clears the seek once a packet reaches it.
    /// The Track's length, if the file says.
    fn total(&self) -> Option<Duration> {
        self.num_frames
            .map(|n| Duration::from_secs_f64(n as f64 / f64::from(self.rate)))
    }

    /// How much of the Track is left to decode; the maximum if the file
    /// doesn't say how long it is.
    fn remaining(&self) -> Duration {
        match self.num_frames {
            Some(n) => Duration::from_secs_f64(
                n.saturating_sub(self.decoded) as f64 / f64::from(self.rate),
            ),
            None => Duration::MAX,
        }
    }

    fn frames_before_seek_point(&mut self, pts: Timestamp) -> usize {
        let Some(until) = self.skip_until else {
            return 0;
        };
        let ahead = until.get() - pts.get();
        if ahead <= 0 {
            self.skip_until = None;
            return 0;
        }
        // Timestamps count in the time base; frames count at the Track's rate.
        let seconds = match self.time_base {
            Some(tb) => ahead as f64 * f64::from(tb.numer.get()) / f64::from(tb.denom.get()),
            None => ahead as f64 / f64::from(self.rate),
        };
        (seconds * f64::from(self.rate)).round() as usize
    }
}

struct EngineThread {
    output: Box<dyn AudioOutput>,
    report: Box<dyn FnMut(Message) + Send>,
    ring: Option<rtrb::Producer<f32>>,
    clock: PlayClock,
    shared: Arc<Shared>,
    /// Frames pushed into the ring so far.
    written: u64,
    /// Where each following Track starts, in ring frames, until it's heard.
    boundaries: VecDeque<Boundary>,
    /// The Track the output is playing now.
    heard: Option<NextTrack>,
    /// Whole seconds of audio played when the core last heard the position.
    seconds_reported: u64,
    /// The underruns counted when they were last logged.
    underruns_logged: u64,
    track: Option<Decoding>,
    /// The Track to follow the one being decoded.
    next: Option<NextTrack>,
    /// That Track, opened ahead of time (see [`PRIME_AHEAD`]).
    primed: Option<(NextTrack, Decoding)>,
    paused: bool,
    /// The output couldn't be reopened: when to try again.
    retry_reopen: Option<Instant>,
    scratch: Vec<f32>,
    remixed: Vec<f32>,
}

impl EngineThread {
    fn new(
        output: Box<dyn AudioOutput>,
        shared: Arc<Shared>,
        report: Box<dyn FnMut(Message) + Send>,
    ) -> Self {
        EngineThread {
            clock: PlayClock::new(Arc::clone(&shared)),
            output,
            report,
            ring: None,
            shared,
            written: 0,
            boundaries: VecDeque::new(),
            heard: None,
            seconds_reported: 0,
            underruns_logged: 0,
            track: None,
            next: None,
            primed: None,
            paused: false,
            retry_reopen: None,
            scratch: Vec::new(),
            remixed: Vec::new(),
        }
    }

    fn run(mut self, commands: Receiver<PlayerCommand>) {
        loop {
            if self.shared.device_changed.swap(false, Ordering::AcqRel)
                || self.retry_reopen.is_some_and(|at| Instant::now() >= at)
            {
                self.reopen_output();
            }
            self.report_progress();
            let busy = self.track.is_some() && !self.paused;
            let command = if busy {
                match commands.try_recv() {
                    Ok(c) => Some(c),
                    Err(crossbeam_channel::TryRecvError::Empty) => None,
                    Err(crossbeam_channel::TryRecvError::Disconnected) => return,
                }
            } else {
                match commands.recv_timeout(IDLE_POLL) {
                    Ok(c) => Some(c),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            };
            if let Some(command) = command {
                self.apply(command);
                continue;
            }
            if busy && !self.fill() {
                // The ring is full, or we're waiting for it to drain.
                if let Ok(c) = commands.recv_timeout(IDLE_POLL) {
                    self.apply(c);
                }
            }
        }
    }

    fn apply(&mut self, command: PlayerCommand) {
        match command {
            PlayerCommand::SetNext(next) => {
                self.next = next;
                self.primed = None;
            }
            PlayerCommand::Play { entry, path } => match self.open(entry, &path) {
                Ok(track) => {
                    (self.report)(Message::SignalPath(track.signal.clone()));
                    self.ensure_started();
                    self.discard_ring();
                    self.shared.set_total(track.total());
                    self.set_position(Duration::ZERO);
                    self.heard = Some(NextTrack { entry, path });
                    self.next = None;
                    self.primed = None;
                    self.track = Some(track);
                    self.paused = false;
                    self.shared.paused.store(false, Ordering::Release);
                }
                Err(e) => self.report_unopened(entry, &path, e),
            },
            PlayerCommand::Pause => {
                self.paused = true;
                self.shared.paused.store(true, Ordering::Release);
            }
            PlayerCommand::Resume => {
                self.paused = false;
                self.shared.paused.store(false, Ordering::Release);
            }
            PlayerCommand::Seek(to) => self.seek(to),
            PlayerCommand::SetVolume(volume) => {
                let volume = volume.clamp(0.0, 1.0);
                let gain = volume * volume * volume;
                self.shared.gain.store(gain.to_bits(), Ordering::Relaxed);
            }
        }
    }

    /// The device changed under the stream: open it again at its current rate
    /// and carry on from what was last heard (spec §3.2).
    fn reopen_output(&mut self) {
        // While there's no device, say so once, not every second.
        let retrying = self.retry_reopen.take().is_some();
        // Stop the old stream first, so the position read next is final.
        match self.output.reopen() {
            Ok(true) => log(&format!(
                "audio output: reopened at {} Hz, {} channels",
                self.output.sample_rate(),
                self.output.channels()
            )),
            Ok(false) => return log("audio output: device notification, nothing changed"),
            Err(e) => {
                if !retrying {
                    log(&format!("audio output: reopening: {e}"));
                }
                self.retry_reopen = Some(Instant::now() + REOPEN_RETRY);
                return;
            }
        }
        let playing = self.track.is_some() || !self.boundaries.is_empty();
        let position = self.clock.next_frame();
        // The Track after the one heard, whether it's in the ring, being
        // decoded, or still to come, is the next one again.
        let after = self.boundaries.front().map(|b| b.track.clone());
        let decoding = self.track.take().map(|t| NextTrack {
            entry: t.entry,
            path: t.path,
        });
        let heard_entry = self.heard.as_ref().map(|h| h.entry);
        if let Some(next) = after.or(decoding.filter(|d| Some(d.entry) != heard_entry)) {
            self.next = Some(next);
        }
        self.primed = None;
        self.boundaries.clear();
        // A new ring, counted from zero, at the new rate.
        self.ring = None;
        self.shared.feeding.store(false, Ordering::Release);
        self.written = 0;
        for counter in [
            &self.shared.consumed,
            &self.shared.played,
            &self.shared.skip_to,
        ] {
            counter.store(0, Ordering::Release);
        }
        self.seconds_reported = 0;
        self.shared
            .rate
            .store(self.output.sample_rate(), Ordering::Release);
        self.ensure_started();
        if self.ring.is_none() {
            self.retry_reopen = Some(Instant::now() + REOPEN_RETRY);
        }
        if !playing {
            return;
        }
        let Some(heard) = self.heard.clone() else {
            return;
        };
        match self.open(heard.entry, &heard.path) {
            Ok(track) => {
                (self.report)(Message::SignalPath(track.signal.clone()));
                self.track = Some(track);
            }
            Err(e) => return self.report_unopened(heard.entry, &heard.path, e),
        }
        self.seek(position);
    }

    /// Everything in the ring is stale: the output drops it unheard.
    fn discard_ring(&mut self) {
        // Until fresh audio is written, an empty ring is expected.
        self.shared.feeding.store(false, Ordering::Release);
        self.shared.skip_to.store(self.written, Ordering::Release);
        self.boundaries.clear();
    }

    /// The Track being heard is at `position` as of the next frame written.
    fn set_position(&self, position: Duration) {
        let offset = (position.as_secs_f64() * f64::from(self.output.sample_rate())).round();
        let origin = self.written as i64 - offset as i64;
        self.shared.origin.store(origin, Ordering::Release);
    }

    fn seek(&mut self, to: Duration) {
        let Some(heard) = self.heard.clone() else {
            return;
        };
        self.discard_ring();
        self.set_position(to);
        // The Track being decoded may be the next one already: go back to the
        // one being heard, and follow it with the next one again.
        if self.track.as_ref().is_none_or(|t| t.entry != heard.entry) {
            if let Some(t) = self.track.take() {
                self.next = Some(NextTrack {
                    entry: t.entry,
                    path: t.path,
                });
                self.primed = None;
            }
            match self.open(heard.entry, &heard.path) {
                Ok(track) => self.track = Some(track),
                Err(e) => {
                    self.report_unopened(heard.entry, &heard.path, e);
                    return;
                }
            }
        }
        let out_rate = self.output.sample_rate();
        let out_channels = usize::from(self.output.channels());
        let Some(track) = self.track.as_mut() else {
            return;
        };
        let Some(time) = Time::try_from_secs_f64(to.as_secs_f64()) else {
            return;
        };
        let target = SeekTo::Time {
            time,
            track_id: Some(track.track_id),
        };
        match track.format.seek(SeekMode::Accurate, target) {
            Ok(seeked) => {
                track.decoder.reset();
                track.skip_until = Some(seeked.required_ts);
                track.decoded = (to.as_secs_f64() * f64::from(track.rate)).round() as u64;
                track.pending.clear();
                track.finished = false;
                if track.resampler.is_some() {
                    track.resampler = StreamResampler::new(track.rate, out_rate, out_channels).ok();
                }
            }
            Err(e) => {
                let message = format!("{}: seeking: {e}", heard.path.display());
                (self.report)(Message::PlaybackError(message));
            }
        }
    }

    /// Tell the core the position each second of audio played, and about every
    /// Track boundary the output has now played past.
    fn report_progress(&mut self) {
        let seconds =
            self.shared.played.load(Ordering::Acquire) / u64::from(self.output.sample_rate());
        if seconds > self.seconds_reported {
            self.seconds_reported = seconds;
            (self.report)(Message::Position(self.clock.elapsed()));
            // At most once a second, so a struggling disk can't flood the log.
            let underruns = self.clock.underruns();
            if underruns > self.underruns_logged {
                self.underruns_logged = underruns;
                log(&format!("audio: {underruns} underruns so far"));
            }
        }
        let consumed = self.shared.consumed.load(Ordering::Acquire);
        while let Some(boundary) = self.boundaries.front() {
            if consumed <= boundary.at {
                break;
            }
            let Boundary {
                at,
                track,
                total,
                signal,
            } = self.boundaries.pop_front().expect("checked above");
            self.shared.origin.store(at as i64, Ordering::Release);
            self.shared.set_total(total);
            (self.report)(Message::SignalPath(signal));
            (self.report)(Message::TrackStarted(track.entry));
            self.heard = Some(track);
        }
    }

    fn ensure_started(&mut self) {
        if self.ring.is_some() {
            return;
        }
        let capacity = (f64::from(self.output.sample_rate())
            * f64::from(self.output.channels())
            * RING_SECONDS) as usize;
        let (producer, consumer) = rtrb::RingBuffer::new(capacity);
        let channels = usize::from(self.output.channels());
        let source = OutputSource::new(consumer, Arc::clone(&self.shared), channels);
        let change = DeviceChange::new(Arc::clone(&self.shared));
        if let Err(e) = self.output.start(source, change) {
            (self.report)(Message::PlaybackError(format!("audio output: {e}")));
            return;
        }
        self.ring = Some(producer);
    }

    /// Report a Track that couldn't be opened.
    fn report_unopened(&mut self, entry: EntryId, path: &Path, error: OpenError) {
        let message = match error {
            OpenError::Missing => Message::TrackMissing(entry),
            OpenError::Unplayable(e) => Message::PlaybackError(format!("{}: {e}", path.display())),
        };
        (self.report)(message);
    }

    fn open(&self, entry: EntryId, path: &Path) -> Result<Decoding, OpenError> {
        let file = File::open(path).map_err(|e| match e.kind() {
            std::io::ErrorKind::NotFound => OpenError::Missing,
            _ => OpenError::Unplayable(e.to_string()),
        })?;
        let mss = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let format = symphonia::default::get_probe()
            .probe(
                &hint,
                mss,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| e.to_string())?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or("no audio track")?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or("no audio codec parameters")?;
        let channels = params.channels.as_ref().map_or(2, |c| c.count());
        let time_base = track.time_base;
        let num_frames = track.num_frames;
        let out_rate = self.output.sample_rate();
        let track_rate = params.sample_rate.unwrap_or(out_rate);
        let resampler = if track_rate == out_rate {
            None
        } else {
            Some(StreamResampler::new(
                track_rate,
                out_rate,
                usize::from(self.output.channels()),
            )?)
        };
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| e.to_string())?;
        let signal = signal_path(
            path,
            params,
            format.format_info().short_name,
            track_rate,
            out_rate,
        );
        Ok(Decoding {
            entry,
            path: path.to_path_buf(),
            rate: track_rate,
            time_base,
            skip_until: None,
            num_frames,
            decoded: 0,
            track_id: track.id,
            format,
            decoder,
            channels,
            resampler,
            pending: Vec::new(),
            finished: false,
            signal,
        })
    }

    /// Move decoded audio into the ring. Returns false when there was nothing to
    /// do right now (ring full, or the Track has finished and the ring is draining).
    fn fill(&mut self) -> bool {
        let (Some(ring), Some(track)) = (self.ring.as_mut(), self.track.as_mut()) else {
            return false;
        };
        if !track.pending.is_empty() {
            let n = ring.slots().min(track.pending.len());
            if n == 0 {
                return false;
            }
            if let Ok(chunk) = ring.write_chunk_uninit(n) {
                chunk.fill_from_iter(track.pending.drain(..n));
                self.written += (n / usize::from(self.output.channels())) as u64;
                self.shared.feeding.store(true, Ordering::Release);
            }
            return true;
        }
        if self.next.is_some() && (track.finished || track.remaining() <= PRIME_AHEAD) {
            let next = self.next.take().expect("checked above");
            match self.open(next.entry, &next.path) {
                Ok(following) => self.primed = Some((next, following)),
                Err(e) => self.report_unopened(next.entry, &next.path, e),
            }
            return true;
        }
        if track.finished
            && let Some((next, following)) = self.primed.take()
        {
            // Carry straight on into the same ring: no gap.
            let boundary = Boundary {
                at: self.written,
                track: next,
                total: following.total(),
                signal: following.signal.clone(),
            };
            self.track = Some(following);
            // Reported once the output pulls this frame: when it's heard.
            self.boundaries.push_back(boundary);
            return true;
        }
        if track.finished {
            // Nothing more is coming: the ring running out now is the end.
            self.shared.feeding.store(false, Ordering::Release);
            // Report the end once the output has played everything in the ring.
            if self.shared.consumed.load(Ordering::Acquire) >= self.written {
                self.track = None;
                (self.report)(Message::TrackEnded);
                return true;
            }
            return false;
        }
        let out_channels = usize::from(self.output.channels());
        match track.format.next_packet() {
            Ok(Some(packet)) if packet.track_id == track.track_id => {
                match track.decoder.decode(&packet) {
                    Ok(buf) => {
                        self.scratch.resize(buf.samples_interleaved(), 0.0);
                        buf.copy_to_slice_interleaved(&mut self.scratch);
                        let skip = track.frames_before_seek_point(packet.pts);
                        let skip = (skip * track.channels).min(self.scratch.len());
                        track.decoded += ((self.scratch.len() - skip) / track.channels) as u64;
                        self.remixed.clear();
                        remix(
                            &self.scratch[skip..],
                            track.channels,
                            out_channels,
                            &mut self.remixed,
                        );
                        match track.resampler.as_mut() {
                            Some(r) => r.push(&self.remixed, &mut track.pending),
                            None => track.pending.extend_from_slice(&self.remixed),
                        }
                    }
                    Err(symphonia::core::errors::Error::DecodeError(_)) => {}
                    Err(e) => {
                        track.finished = true;
                        (self.report)(Message::PlaybackError(e.to_string()));
                    }
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => {
                if let Some(r) = track.resampler.as_mut() {
                    r.finish(&mut track.pending);
                }
                track.finished = true;
            }
            Err(e) => {
                track.finished = true;
                (self.report)(Message::PlaybackError(e.to_string()));
            }
        }
        true
    }
}

/// How a Track reaches an output at `output_rate` (spec §3.4). Compressed
/// codecs are named; uncompressed audio by its file type.
fn signal_path(
    path: &Path,
    params: &AudioCodecParameters,
    container: &str,
    rate: u32,
    output_rate: u32,
) -> SignalPath {
    let lossy = |name: &str| {
        (
            name.to_string(),
            Quality::Lossy {
                kbps: bitrate(path),
            },
        )
    };
    let lossless = |name: &str| {
        let bits = params.bits_per_sample;
        (name.to_string(), Quality::Lossless { bits })
    };
    let (format, quality) = match params.codec {
        CODEC_ID_MP3 => lossy("MP3"),
        CODEC_ID_AAC => lossy("AAC"),
        CODEC_ID_VORBIS => lossy("Vorbis"),
        CODEC_ID_OPUS => lossy("Opus"),
        CODEC_ID_FLAC => lossless("FLAC"),
        CODEC_ID_ALAC => lossless("ALAC"),
        // Everything else Rejive plays is uncompressed PCM.
        _ => lossless(match container {
            "wave" => "WAV",
            "aiff" => "AIFF",
            other => other,
        }),
    };
    SignalPath {
        format,
        quality,
        rate,
        output_rate,
    }
}

/// A compressed file's audio bitrate in kbit/s, from its own headers (an MP3's
/// Xing or frame header, say), so cover art and tags don't skew it.
fn bitrate(path: &Path) -> Option<u32> {
    use lofty::config::ParseOptions;
    use lofty::file::AudioFile;
    let options = ParseOptions::new().read_tags(false).read_cover_art(false);
    let file = lofty::probe::Probe::open(path)
        .ok()?
        .options(options)
        .read()
        .ok()?;
    file.properties().audio_bitrate().filter(|&kbps| kbps > 0)
}

/// Lay interleaved samples out for the output's channel count: mono is copied to
/// every channel, and extra channels beyond the output's are dropped.
fn remix(input: &[f32], in_channels: usize, out_channels: usize, out: &mut Vec<f32>) {
    if in_channels == out_channels {
        out.extend_from_slice(input);
        return;
    }
    for frame in input.chunks_exact(in_channels) {
        for c in 0..out_channels {
            out.push(if in_channels == 1 {
                frame[0]
            } else {
                frame[c.min(in_channels - 1)]
            });
        }
    }
}
