//! The Normal mode output: the system default device through cpal, at the
//! device's current rate, which Rejive never changes (spec §3.2).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::AudioOutput;

pub struct DeviceOutput {
    device: cpal::Device,
    config: cpal::StreamConfig,
    paused: Arc<AtomicBool>,
    stream: Option<cpal::Stream>,
}

impl DeviceOutput {
    /// The system default output device, at its current rate and channel count.
    pub fn default_device() -> Result<Self, String> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or("no output device")?;
        let config = device
            .default_output_config()
            .map_err(|e| format!("output device: {e}"))?
            .config();
        Ok(DeviceOutput {
            device,
            config,
            paused: Arc::new(AtomicBool::new(false)),
            stream: None,
        })
    }
}

impl AudioOutput for DeviceOutput {
    fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    fn channels(&self) -> u16 {
        self.config.channels
    }

    fn start(&mut self, mut source: rtrb::Consumer<f32>) -> Result<(), String> {
        let paused = Arc::clone(&self.paused);
        // The real-time callback: it only pops from the ring. No allocation,
        // locks, logging or I/O. Silence while paused or when the ring is empty.
        let callback = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
            let mut filled = 0;
            if !paused.load(Ordering::Relaxed) {
                let n = source.slots().min(out.len());
                if let Ok(chunk) = source.read_chunk(n) {
                    let (a, b) = chunk.as_slices();
                    out[..a.len()].copy_from_slice(a);
                    out[a.len()..a.len() + b.len()].copy_from_slice(b);
                    filled = n;
                    chunk.commit_all();
                }
            }
            out[filled..].fill(0.0);
        };
        let stream = self
            .device
            .build_output_stream::<f32, _, _>(
                self.config,
                callback,
                |e| eprintln!("audio output error: {e}"),
                None,
            )
            .map_err(|e| format!("opening the output: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("starting the output: {e}"))?;
        self.stream = Some(stream);
        Ok(())
    }

    fn pause(&mut self) {
        self.paused.store(true, Ordering::Relaxed);
    }

    fn resume(&mut self) {
        self.paused.store(false, Ordering::Relaxed);
    }
}
