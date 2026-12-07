//! A recording [`AudioOutput`] for tests (spec §10.1). It keeps every sample it
//! pulls. Free-running, it pulls as fast as samples arrive; manual, it pulls
//! only when the test calls [`RecordingOutput::pull`], like a device callback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::AudioOutput;

/// Cloning shares the recording, so a test can keep one clone to inspect.
#[derive(Clone)]
pub struct RecordingOutput {
    rate: u32,
    channels: u16,
    paused: Arc<AtomicBool>,
    recorded: Arc<Mutex<Vec<f32>>>,
    /// In manual mode, the ring, handed over by `start`.
    manual: Option<Arc<Mutex<Option<rtrb::Consumer<f32>>>>>,
}

impl RecordingOutput {
    pub fn new(rate: u32, channels: u16) -> Self {
        RecordingOutput {
            rate,
            channels,
            paused: Arc::new(AtomicBool::new(false)),
            recorded: Arc::new(Mutex::new(Vec::new())),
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

    /// Manual mode: pull up to `frames` frames, as one device callback would.
    /// While paused it pulls nothing. Returns the frames recorded.
    pub fn pull(&self, frames: usize) -> usize {
        let manual = self.manual.as_ref().expect("pull is for manual outputs");
        let mut ring = manual.lock().unwrap();
        let Some(source) = ring.as_mut() else {
            return 0;
        };
        if self.paused.load(Ordering::Acquire) {
            return 0;
        }
        let channels = usize::from(self.channels);
        let n = source.slots().min(frames * channels) / channels * channels;
        if n == 0 {
            return 0;
        }
        let chunk = source.read_chunk(n).expect("slots are readable");
        let (a, b) = chunk.as_slices();
        let mut recorded = self.recorded.lock().unwrap();
        recorded.extend_from_slice(a);
        recorded.extend_from_slice(b);
        drop(recorded);
        chunk.commit_all();
        n / channels
    }

    /// Every sample received so far, interleaved.
    pub fn recorded(&self) -> Vec<f32> {
        self.recorded.lock().unwrap().clone()
    }
}

impl AudioOutput for RecordingOutput {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn start(&mut self, mut source: rtrb::Consumer<f32>) -> Result<(), String> {
        if let Some(manual) = &self.manual {
            *manual.lock().unwrap() = Some(source);
            return Ok(());
        }
        let paused = Arc::clone(&self.paused);
        let recorded = Arc::clone(&self.recorded);
        thread::spawn(move || {
            loop {
                if paused.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                let available = source.slots();
                if available == 0 {
                    if source.is_abandoned() {
                        return;
                    }
                    thread::sleep(Duration::from_millis(1));
                    continue;
                }
                let chunk = source.read_chunk(available).expect("slots are readable");
                let (a, b) = chunk.as_slices();
                let mut recorded = recorded.lock().unwrap();
                recorded.extend_from_slice(a);
                recorded.extend_from_slice(b);
                drop(recorded);
                chunk.commit_all();
            }
        });
        Ok(())
    }

    fn pause(&mut self) {
        self.paused.store(true, Ordering::Release);
    }

    fn resume(&mut self) {
        self.paused.store(false, Ordering::Release);
    }
}
