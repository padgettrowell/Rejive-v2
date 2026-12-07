//! The output side of the ring: what runs in the real-time device callback
//! (spec §2.3). Every [`AudioOutput`](crate::AudioOutput) calls
//! [`OutputSource::fill`], so the tests exercise the same code the device runs.
//!
//! `fill` only pops from the ring, scales by the volume and counts frames. It
//! never allocates, locks, logs or blocks.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::time::Duration;

/// State the engine and the callback share, all lock-free.
pub(crate) struct Shared {
    pub(crate) paused: AtomicBool,
    /// Frames taken out of the ring so far (played or discarded).
    pub(crate) consumed: AtomicU64,
    /// Frames the output has played: `consumed` without the stale ones.
    pub(crate) played: AtomicU64,
    /// Ring frames before this one are stale (from before a seek or a new
    /// Play): the output discards them unheard.
    pub(crate) skip_to: AtomicU64,
    /// The ring frame where the Track being heard would have started: its
    /// position is the frames played since. Negative after a seek near the top.
    pub(crate) origin: AtomicI64,
    /// The length of the Track being heard in nanoseconds; `UNKNOWN` if the
    /// file doesn't say or nothing is playing.
    pub(crate) total_ns: AtomicU64,
    /// The gain applied to every sample, as `f32::to_bits`.
    pub(crate) gain: AtomicU32,
}

/// `Shared::total_ns` when the length isn't known.
const UNKNOWN: u64 = u64::MAX;

impl Shared {
    pub(crate) fn set_total(&self, total: Option<Duration>) {
        let ns = total.map_or(UNKNOWN, |d| {
            d.as_nanos().min(u128::from(UNKNOWN - 1)) as u64
        });
        self.total_ns.store(ns, Ordering::Release);
    }

    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Shared {
            paused: AtomicBool::new(false),
            consumed: AtomicU64::new(0),
            played: AtomicU64::new(0),
            skip_to: AtomicU64::new(0),
            origin: AtomicI64::new(0),
            total_ns: AtomicU64::new(UNKNOWN),
            gain: AtomicU32::new(1.0f32.to_bits()),
        })
    }
}

/// The play position, read straight from the output's frame counter (spec
/// §2.3). Cheap to read; clone it to wherever the position is drawn.
#[derive(Clone)]
pub struct PlayClock {
    shared: Arc<Shared>,
    rate: u32,
}

impl PlayClock {
    pub(crate) fn new(shared: Arc<Shared>, rate: u32) -> Self {
        PlayClock { shared, rate }
    }

    /// How long the Track being heard is, if known.
    pub fn total(&self) -> Option<Duration> {
        match self.shared.total_ns.load(Ordering::Acquire) {
            UNKNOWN => None,
            ns => Some(Duration::from_nanos(ns)),
        }
    }

    /// How far into the Track being heard the output is.
    pub fn elapsed(&self) -> Duration {
        let consumed = self.shared.consumed.load(Ordering::Acquire);
        // Stale frames waiting to be discarded don't count as played.
        let heard = consumed.max(self.shared.skip_to.load(Ordering::Acquire)) as i64;
        let frames = (heard - self.shared.origin.load(Ordering::Acquire)).max(0) as u64;
        Duration::from_nanos(frames * 1_000_000_000 / u64::from(self.rate))
    }
}

/// The ring's consuming end, handed to an output in `AudioOutput::start`.
pub struct OutputSource {
    ring: rtrb::Consumer<f32>,
    shared: Arc<Shared>,
    channels: usize,
}

impl OutputSource {
    pub(crate) fn new(ring: rtrb::Consumer<f32>, shared: Arc<Shared>, channels: usize) -> Self {
        OutputSource {
            ring,
            shared,
            channels,
        }
    }

    /// Fill `out` (interleaved, whole frames) from the ring. Whatever the ring
    /// can't supply, or everything while paused, is silence. Returns the frames
    /// that came from the ring.
    pub fn fill(&mut self, out: &mut [f32]) -> usize {
        self.discard_stale();
        let mut filled = 0;
        if !self.shared.paused.load(Ordering::Acquire) {
            let available = self.ring.slots() / self.channels * self.channels;
            let n = available.min(out.len() / self.channels * self.channels);
            if let Ok(chunk) = self.ring.read_chunk(n) {
                let (a, b) = chunk.as_slices();
                out[..a.len()].copy_from_slice(a);
                out[a.len()..n].copy_from_slice(b);
                chunk.commit_all();
                filled = n;
                let gain = f32::from_bits(self.shared.gain.load(Ordering::Relaxed));
                if gain != 1.0 {
                    for sample in &mut out[..n] {
                        *sample *= gain;
                    }
                }
                let frames = (n / self.channels) as u64;
                self.shared.consumed.fetch_add(frames, Ordering::AcqRel);
                self.shared.played.fetch_add(frames, Ordering::AcqRel);
            }
        }
        out[filled..].fill(0.0);
        filled / self.channels
    }

    fn discard_stale(&mut self) {
        let consumed = self.shared.consumed.load(Ordering::Acquire);
        let skip_to = self.shared.skip_to.load(Ordering::Acquire);
        if consumed >= skip_to {
            return;
        }
        let stale = (skip_to - consumed) as usize;
        let frames = stale.min(self.ring.slots() / self.channels);
        if let Ok(chunk) = self.ring.read_chunk(frames * self.channels) {
            chunk.commit_all();
            self.shared
                .consumed
                .fetch_add(frames as u64, Ordering::AcqRel);
        }
    }

    /// The engine has stopped and everything it sent has been pulled.
    pub fn is_finished(&self) -> bool {
        self.ring.is_abandoned() && self.ring.is_empty()
    }
}
