//! The player engine: decoding, output and resampling (spec §3, §2.3).
//!
//! [`Engine::spawn`] starts the engine thread. It takes [`PlayerCommand`]s from
//! the core, decodes the Track with Symphonia, and pushes interleaved `f32`
//! samples into a lock-free ring that the [`AudioOutput`] pulls from.

use std::fs::File;
use std::path::Path;
use std::thread;
use std::time::Duration;

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use rejive_core::{Message, Player, PlayerCommand};
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

mod device;
mod resample;

pub use device::DeviceOutput;
#[cfg(feature = "test-support")]
pub mod testing;

use resample::StreamResampler;

/// Where the engine's samples go: in Normal mode, the shared output device.
///
/// The output pulls interleaved `f32` samples from the ring it's given in
/// [`AudioOutput::start`]. On a real device that pull happens in the real-time
/// callback, which must never allocate, lock or block (spec §2.3).
pub trait AudioOutput: Send {
    /// The rate the output runs at. Normal mode never changes it.
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// Start pulling from `source`. Called once, before the first samples.
    fn start(&mut self, source: rtrb::Consumer<f32>) -> Result<(), String>;
    /// Stop pulling (output silence) until [`AudioOutput::resume`].
    fn pause(&mut self);
    fn resume(&mut self);
}

/// How much audio the ring holds ahead of the output.
const RING_SECONDS: f64 = 2.0;
/// How long the engine waits for a command when it has nothing else to do.
const IDLE_POLL: Duration = Duration::from_millis(5);

pub struct Engine;

impl Engine {
    /// Start the engine thread. Its reports to the core go to `report`.
    pub fn spawn(
        output: Box<dyn AudioOutput>,
        report: impl FnMut(Message) + Send + 'static,
    ) -> EngineHandle {
        let (tx, rx) = crossbeam_channel::unbounded();
        let thread = thread::Builder::new()
            .name("engine".into())
            .spawn(move || EngineThread::new(output, Box::new(report)).run(rx))
            .expect("the engine thread starts");
        EngineHandle {
            commands: tx,
            thread: Some(thread),
        }
    }
}

/// The core's handle on the engine thread. Dropping it stops the engine.
pub struct EngineHandle {
    commands: Sender<PlayerCommand>,
    thread: Option<thread::JoinHandle<()>>,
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

/// A Track being decoded.
struct Decoding {
    format: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    track_id: u32,
    channels: usize,
    /// Present only when the Track's rate differs from the output's.
    resampler: Option<StreamResampler>,
    /// Decoded samples not yet in the ring, already in the output's layout and rate.
    pending: Vec<f32>,
    finished: bool,
}

struct EngineThread {
    output: Box<dyn AudioOutput>,
    report: Box<dyn FnMut(Message) + Send>,
    ring: Option<rtrb::Producer<f32>>,
    track: Option<Decoding>,
    paused: bool,
    scratch: Vec<f32>,
    remixed: Vec<f32>,
}

impl EngineThread {
    fn new(output: Box<dyn AudioOutput>, report: Box<dyn FnMut(Message) + Send>) -> Self {
        EngineThread {
            output,
            report,
            ring: None,
            track: None,
            paused: false,
            scratch: Vec::new(),
            remixed: Vec::new(),
        }
    }

    fn run(mut self, commands: Receiver<PlayerCommand>) {
        loop {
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
            PlayerCommand::Play(path) => match self.open(&path) {
                Ok(track) => {
                    self.ensure_started();
                    self.track = Some(track);
                    self.paused = false;
                    self.output.resume();
                }
                Err(e) => (self.report)(Message::PlaybackError(format!("{}: {e}", path.display()))),
            },
            PlayerCommand::Pause => {
                self.paused = true;
                self.output.pause();
            }
            PlayerCommand::Resume => {
                self.paused = false;
                self.output.resume();
            }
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
        if let Err(e) = self.output.start(consumer) {
            (self.report)(Message::PlaybackError(format!("audio output: {e}")));
            return;
        }
        self.ring = Some(producer);
    }

    fn open(&self, path: &Path) -> Result<Decoding, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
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
        Ok(Decoding {
            track_id: track.id,
            format,
            decoder,
            channels,
            resampler,
            pending: Vec::new(),
            finished: false,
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
            }
            return true;
        }
        if track.finished {
            // Report the end once the output has played everything in the ring.
            if ring.slots() == ring.buffer().capacity() {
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
                        self.remixed.clear();
                        remix(
                            &self.scratch,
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
