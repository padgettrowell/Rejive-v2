//! A recording [`AudioOutput`] for tests (spec §10.1). It keeps every frame
//! [`OutputSource::fill`] supplies, so tests run the device callback's code.
//! Free-running, it pulls as fast as samples arrive; manual, it pulls only when
//! the test calls [`RecordingOutput::pull`], like a device callback.
//! [`RecordingOutput::change_device`] stands in for the device changing under it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::{AudioOutput, DeviceChange, OutputSource};

/// A stand-in output device: which one, and its rate and channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Device {
    id: u64,
    rate: u32,
    channels: u16,
}

/// Cloning shares the recording, so a test can keep one clone to inspect.
#[derive(Clone)]
pub struct RecordingOutput {
    /// The device the output runs on now, and its rate and channels.
    config: Arc<Mutex<Device>>,
    /// The system's device, taken up when the output reopens; `None` while
    /// there's no device.
    device: Arc<Mutex<Option<Device>>>,
    /// Whether a stream is running on `config`.
    streaming: Arc<std::sync::atomic::AtomicBool>,
    recorded: Arc<Mutex<Vec<f32>>>,
    /// Told when the device changes; given by `start`.
    change: Arc<Mutex<Option<DeviceChange>>>,
    /// Counts the streams started, so a free-running one stops when replaced.
    stream: Arc<AtomicU64>,
    /// In manual mode, the source, handed over by `start`.
    manual: Option<Arc<Mutex<Option<OutputSource>>>>,
}

impl RecordingOutput {
    pub fn new(rate: u32, channels: u16) -> Self {
        RecordingOutput {
            config: Arc::new(Mutex::new(Device {
                id: 0,
                rate,
                channels,
            })),
            device: Arc::new(Mutex::new(Some(Device {
                id: 0,
                rate,
                channels,
            }))),
            streaming: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            recorded: Arc::new(Mutex::new(Vec::new())),
            change: Arc::new(Mutex::new(None)),
            stream: Arc::new(AtomicU64::new(0)),
            manual: None,
        }
    }

    /// An output that pulls only when the test calls [`RecordingOutput::pull`].
    pub fn manual(rate: u32, channels: u16) -> Self {
        RecordingOutput {
            manual: Some(Arc::new(Mutex::new(None))),
            ..Self::new(rate, channels)
        }
    }

    /// Another device, at this rate and channel count, takes over under the
    /// stream, which keeps running until the engine reopens it.
    pub fn change_device(&self, rate: u32, channels: u16) {
        let mut device = self.device.lock().unwrap();
        let id = device
            .map_or(0, |d| d.id)
            .max(self.config.lock().unwrap().id)
            + 1;
        *device = Some(Device { id, rate, channels });
        drop(device);
        self.notify();
    }

    /// The system says the device changed, but it's the same device at the
    /// same rate.
    pub fn notify_unchanged(&self) {
        self.notify();
    }

    /// The device goes away, with none to take its place.
    pub fn remove_device(&self) {
        *self.device.lock().unwrap() = None;
        self.notify();
    }

    fn notify(&self) {
        if let Some(change) = self.change.lock().unwrap().as_ref() {
            change.notify();
        }
    }

    /// Manual mode: pull up to `frames` frames, as one device callback would.
    /// Returns the frames that came from the ring, which are what's recorded.
    pub fn pull(&self, frames: usize) -> usize {
        let manual = self.manual.as_ref().expect("pull is for manual outputs");
        let mut source = manual.lock().unwrap();
        let Some(source) = source.as_mut() else {
            return 0;
        };
        let channels = usize::from(self.channels());
        let mut buffer = vec![0.0; frames * channels];
        let filled = source.fill(&mut buffer);
        self.keep(&buffer[..filled * channels]);
        filled
    }

    /// Every sample received so far, interleaved.
    pub fn recorded(&self) -> Vec<f32> {
        self.recorded.lock().unwrap().clone()
    }

    fn keep(&self, samples: &[f32]) {
        self.recorded.lock().unwrap().extend_from_slice(samples);
    }
}

impl AudioOutput for RecordingOutput {
    fn sample_rate(&self) -> u32 {
        self.config.lock().unwrap().rate
    }

    fn channels(&self) -> u16 {
        self.config.lock().unwrap().channels
    }

    fn start(&mut self, mut source: OutputSource, change: DeviceChange) -> Result<(), String> {
        *self.change.lock().unwrap() = Some(change);
        let stream = self.stream.fetch_add(1, Ordering::AcqRel) + 1;
        self.streaming.store(true, Ordering::Release);
        if let Some(manual) = &self.manual {
            *manual.lock().unwrap() = Some(source);
            return Ok(());
        }
        let this = self.clone();
        let channels = usize::from(self.channels());
        thread::spawn(move || {
            let mut buffer = vec![0.0; 1024 * channels];
            loop {
                if this.stream.load(Ordering::Acquire) != stream {
                    return;
                }
                let filled = source.fill(&mut buffer);
                if filled > 0 {
                    this.keep(&buffer[..filled * channels]);
                    continue;
                }
                if source.is_finished() {
                    return;
                }
                thread::sleep(Duration::from_millis(1));
            }
        });
        Ok(())
    }

    fn reopen(&mut self) -> Result<bool, String> {
        let device = *self.device.lock().unwrap();
        if self.streaming.load(Ordering::Acquire) && device == Some(*self.config.lock().unwrap()) {
            return Ok(false);
        }
        // Stop the stream: nothing more is pulled from the old source, and,
        // as with a closed cpal stream, no more changes are reported.
        self.stream.fetch_add(1, Ordering::AcqRel);
        self.streaming.store(false, Ordering::Release);
        *self.change.lock().unwrap() = None;
        if let Some(manual) = &self.manual {
            *manual.lock().unwrap() = None;
        }
        *self.config.lock().unwrap() = device.ok_or("no output device")?;
        Ok(true)
    }
}

/// A play clock stopped at `elapsed` into a Track `total` long, for testing
/// what's drawn from it.
pub fn fixed_clock(elapsed: Duration, total: Option<Duration>) -> crate::PlayClock {
    // At a rate of 1,000 frames a second, a frame is a millisecond.
    let shared = crate::output::Shared::new(1_000);
    shared
        .consumed
        .store(elapsed.as_millis() as u64, Ordering::Release);
    shared.set_total(total);
    crate::PlayClock::new(shared)
}
