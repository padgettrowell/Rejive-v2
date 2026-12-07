//! A recording [`AudioOutput`] for tests (spec §10.1). It keeps every frame
//! [`OutputSource::fill`] supplies, so tests run the device callback's code.
//! Free-running, it pulls as fast as samples arrive; manual, it pulls only when
//! the test calls [`RecordingOutput::pull`], like a device callback.

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::{AudioOutput, OutputSource};

/// Cloning shares the recording, so a test can keep one clone to inspect.
#[derive(Clone)]
pub struct RecordingOutput {
    rate: u32,
    channels: u16,
    recorded: Arc<Mutex<Vec<f32>>>,
    /// In manual mode, the source, handed over by `start`.
    manual: Option<Arc<Mutex<Option<OutputSource>>>>,
}

impl RecordingOutput {
    pub fn new(rate: u32, channels: u16) -> Self {
        RecordingOutput {
            rate,
            channels,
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
    /// Returns the frames that came from the ring, which are what's recorded.
    pub fn pull(&self, frames: usize) -> usize {
        let manual = self.manual.as_ref().expect("pull is for manual outputs");
        let mut source = manual.lock().unwrap();
        let Some(source) = source.as_mut() else {
            return 0;
        };
        let mut buffer = vec![0.0; frames * usize::from(self.channels)];
        let filled = source.fill(&mut buffer);
        self.keep(&buffer[..filled * usize::from(self.channels)]);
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
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn start(&mut self, mut source: OutputSource) -> Result<(), String> {
        if let Some(manual) = &self.manual {
            *manual.lock().unwrap() = Some(source);
            return Ok(());
        }
        let this = self.clone();
        let channels = usize::from(self.channels);
        thread::spawn(move || {
            let mut buffer = vec![0.0; 1024 * channels];
            loop {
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
}
