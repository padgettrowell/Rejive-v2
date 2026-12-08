//! The Normal mode output: the system default device through cpal, at the
//! device's current rate, which Rejive never changes (spec §3.2).
//!
//! cpal follows the default device itself and reports when it changes or goes
//! away. On macOS it doesn't watch the device's rate for a default-device
//! stream, so [`macos::RateListener`] does.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use crate::{AudioOutput, DeviceChange, OutputSource};

pub struct DeviceOutput {
    device: cpal::Device,
    config: cpal::StreamConfig,
    stream: Option<cpal::Stream>,
    #[cfg(target_os = "macos")]
    rate_listener: Option<macos::RateListener>,
}

impl DeviceOutput {
    /// The system default output device, at its current rate and channel count.
    pub fn default_device() -> Result<Self, String> {
        let (device, config) = default_output()?;
        Ok(DeviceOutput {
            device,
            config,
            stream: None,
            #[cfg(target_os = "macos")]
            rate_listener: None,
        })
    }

    fn stop(&mut self) {
        #[cfg(target_os = "macos")]
        {
            self.rate_listener = None;
        }
        self.stream = None;
    }
}

fn default_output() -> Result<(cpal::Device, cpal::StreamConfig), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or("no output device")?;
    let config = device
        .default_output_config()
        .map_err(|e| format!("output device: {e}"))?
        .config();
    Ok((device, config))
}

impl AudioOutput for DeviceOutput {
    fn sample_rate(&self) -> u32 {
        self.config.sample_rate
    }

    fn channels(&self) -> u16 {
        self.config.channels
    }

    fn start(&mut self, mut source: OutputSource, change: DeviceChange) -> Result<(), String> {
        // The real-time callback: everything it does is in `OutputSource::fill`.
        let callback = move |out: &mut [f32], _: &cpal::OutputCallbackInfo| {
            source.fill(out);
        };
        #[cfg(target_os = "macos")]
        {
            self.rate_listener = macos::RateListener::new(change.clone());
        }
        let stream = self
            .device
            .build_output_stream::<f32, _, _>(
                self.config,
                callback,
                // cpal reports a new default device, a new rate, or the device
                // gone. Only tell the engine.
                move |e: cpal::Error| {
                    use cpal::ErrorKind::{DeviceChanged, DeviceNotAvailable, StreamInvalidated};
                    if matches!(
                        e.kind(),
                        DeviceChanged | DeviceNotAvailable | StreamInvalidated
                    ) {
                        change.notify();
                    }
                },
                None,
            )
            .map_err(|e| format!("opening the output: {e}"))?;
        stream
            .play()
            .map_err(|e| format!("starting the output: {e}"))?;
        self.stream = Some(stream);
        Ok(())
    }

    fn reopen(&mut self) -> Result<bool, String> {
        let (device, config) = match default_output() {
            Ok(found) => found,
            Err(e) => {
                self.stop();
                return Err(e);
            }
        };
        if self.stream.is_some() && device == self.device && config == self.config {
            return Ok(false);
        }
        self.stop();
        (self.device, self.config) = (device, config);
        Ok(true)
    }
}

#[cfg(target_os = "macos")]
mod macos {
    //! A CoreAudio listener on the default output device's nominal rate.

    use std::ffi::c_void;
    use std::ptr::{NonNull, null};

    use objc2_core_audio::{
        AudioObjectAddPropertyListener, AudioObjectGetPropertyData, AudioObjectID,
        AudioObjectPropertyAddress, AudioObjectRemovePropertyListener,
        kAudioDevicePropertyNominalSampleRate, kAudioHardwarePropertyDefaultOutputDevice,
        kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
    };

    use crate::DeviceChange;

    /// Tells the engine when the default output device's rate changes (in
    /// Audio MIDI Setup, say). Removed when dropped. CoreAudio wants a listener
    /// added and removed on the same thread: the engine thread does both.
    pub(super) struct RateListener {
        device: AudioObjectID,
        /// The listener's client data: owned here, freed after removal.
        change: *mut DeviceChange,
    }

    // The pointer is only touched to add and remove the listener, and by
    // CoreAudio, which calls `notify` (an atomic store) through it.
    unsafe impl Send for RateListener {}

    const RATE: AudioObjectPropertyAddress = AudioObjectPropertyAddress {
        mSelector: kAudioDevicePropertyNominalSampleRate,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };

    impl RateListener {
        pub(super) fn new(change: DeviceChange) -> Option<Self> {
            let device = default_output_device()?;
            let change = Box::into_raw(Box::new(change));
            // SAFETY: the address is a valid constant, the listener matches
            // CoreAudio's signature, and `change` lives until it's removed.
            let status = unsafe {
                AudioObjectAddPropertyListener(
                    device,
                    NonNull::from(&RATE),
                    Some(rate_changed),
                    change.cast::<c_void>(),
                )
            };
            if status != 0 {
                // SAFETY: never registered, so this is the only owner.
                drop(unsafe { Box::from_raw(change) });
                return None;
            }
            Some(RateListener { device, change })
        }
    }

    impl Drop for RateListener {
        fn drop(&mut self) {
            // SAFETY: the same arguments it was added with. Once removed,
            // CoreAudio no longer calls it, so `change` can be freed.
            unsafe {
                AudioObjectRemovePropertyListener(
                    self.device,
                    NonNull::from(&RATE),
                    Some(rate_changed),
                    self.change.cast::<c_void>(),
                );
                drop(Box::from_raw(self.change));
            }
        }
    }

    unsafe extern "C-unwind" fn rate_changed(
        _: AudioObjectID,
        _: u32,
        _: NonNull<AudioObjectPropertyAddress>,
        change: *mut c_void,
    ) -> i32 {
        // SAFETY: `change` is the `DeviceChange` this listener was added with,
        // alive until the listener is removed.
        unsafe { (*change.cast::<DeviceChange>()).notify() };
        0
    }

    fn default_output_device() -> Option<AudioObjectID> {
        let address = AudioObjectPropertyAddress {
            mSelector: kAudioHardwarePropertyDefaultOutputDevice,
            mScope: kAudioObjectPropertyScopeGlobal,
            mElement: kAudioObjectPropertyElementMain,
        };
        let mut device: AudioObjectID = 0;
        let size = std::mem::size_of::<AudioObjectID>() as u32;
        // SAFETY: `device` and `size` are valid for the property's 4 bytes.
        let status = unsafe {
            AudioObjectGetPropertyData(
                kAudioObjectSystemObject as AudioObjectID,
                NonNull::from(&address),
                0,
                null(),
                NonNull::from(&size),
                NonNull::from(&mut device).cast(),
            )
        };
        (status == 0 && device != 0).then_some(device)
    }
}
