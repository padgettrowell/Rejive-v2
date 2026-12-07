//! The Normal mode output: the system default device through cpal, at the
//! device's current rate, which Rejive never changes (spec §3.2).

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::{AudioOutput, OutputSource};

pub struct DeviceOutput {
    device: cpal::Device,
    config: cpal::StreamConfig,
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

    fn start(&mut self, mut source: OutputSource) -> Result<(), String> {
        // The real-time callback: everything it does is in `OutputSource::fill`.
        let callback = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
            source.fill(out);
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
}
