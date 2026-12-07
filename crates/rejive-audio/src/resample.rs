//! Streaming sample-rate conversion with rubato, used only when a Track's rate
//! differs from the output's (spec §3.1, §3.2).

use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{
    Async, FixedAsync, Indexing, Resampler, SincInterpolationParameters, SincInterpolationType,
    WindowFunction,
};

/// Frames rubato takes per call.
const CHUNK_FRAMES: usize = 1024;

/// Converts one Track's interleaved samples from its rate to the output's,
/// trimming the resampler's start-up delay so the result lines up with the
/// source and has exactly the resampled length.
pub(crate) struct StreamResampler {
    inner: Async<f32>,
    channels: usize,
    ratio: f64,
    /// Input waiting for a full chunk.
    input: Vec<f32>,
    output: Vec<f32>,
    /// Output frames still to drop: the resampler's delay.
    delay_left: usize,
    frames_in: u64,
    frames_out: u64,
}

impl StreamResampler {
    pub(crate) fn new(from_hz: u32, to_hz: u32, channels: usize) -> Result<Self, String> {
        let ratio = f64::from(to_hz) / f64::from(from_hz);
        let params = SincInterpolationParameters::new(256, WindowFunction::BlackmanHarris2)
            .oversampling_factor(256)
            .interpolation(SincInterpolationType::Cubic);
        let inner = Async::<f32>::new_sinc(
            ratio,
            1.0,
            &params,
            CHUNK_FRAMES,
            channels,
            FixedAsync::Input,
        )
        .map_err(|e| e.to_string())?;
        let output = vec![0.0; inner.output_frames_max() * channels];
        let delay_left = inner.output_delay();
        Ok(StreamResampler {
            inner,
            channels,
            ratio,
            input: Vec::with_capacity(CHUNK_FRAMES * channels * 2),
            output,
            delay_left,
            frames_in: 0,
            frames_out: 0,
        })
    }

    /// Resample `samples`, appending whatever is ready to `out`.
    pub(crate) fn push(&mut self, samples: &[f32], out: &mut Vec<f32>) {
        self.frames_in += (samples.len() / self.channels) as u64;
        self.input.extend_from_slice(samples);
        while self.input.len() / self.channels >= self.inner.input_frames_next() {
            let consumed = self.process(None, out);
            self.input.drain(..consumed * self.channels);
        }
    }

    /// Flush the rest of the Track: the partial last chunk, then silence until the
    /// delayed tail is out. Afterwards `out` holds exactly the resampled length.
    pub(crate) fn finish(&mut self, out: &mut Vec<f32>) {
        let target = (self.frames_in as f64 * self.ratio).round() as u64;
        let mut partial = Some(self.input.len() / self.channels);
        while self.frames_out < target {
            self.process(partial.take().or(Some(0)), out);
        }
        let excess = (self.frames_out - target) as usize * self.channels;
        out.truncate(out.len() - excess);
        self.frames_out = target;
        self.input.clear();
    }

    /// One rubato call. Returns the input frames it consumed.
    fn process(&mut self, partial_len: Option<usize>, out: &mut Vec<f32>) -> usize {
        let channels = self.channels;
        let needed = self.inner.input_frames_next();
        // A partial call still reads a full chunk's worth of buffer.
        if self.input.len() < needed * channels {
            self.input.resize(needed * channels, 0.0);
        }
        let input = InterleavedSlice::new(&self.input, channels, self.input.len() / channels)
            .expect("input sized to whole frames");
        let out_frames = self.output.len() / channels;
        let mut output = InterleavedSlice::new_mut(&mut self.output, channels, out_frames)
            .expect("output sized to whole frames");
        let indexing = partial_len.map(|n| Indexing::new().partial_len(n));
        let (consumed, produced) = self
            .inner
            .process_into_buffer(&input, &mut output, indexing.as_ref())
            .expect("buffers are sized from the resampler");
        let skip = self.delay_left.min(produced);
        self.delay_left -= skip;
        out.extend_from_slice(&self.output[skip * channels..produced * channels]);
        self.frames_out += (produced - skip) as u64;
        consumed
    }
}
