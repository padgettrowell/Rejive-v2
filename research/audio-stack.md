# Research: Audio stack for Rejive v2

Ticket: `.scratch/rejive-v2/issues/02-audio-stack.md`. Researched 2026-12-02.
Sibling ticket `03-bit-perfect-playback.md` covers bit-perfect output in depth; this note
only records how each candidate **constrains or enables** it.

## TL;DR / recommendation

**Symphonia 0.6 (decode) + cpal 0.18 (output) + a small player engine we own + lofty (tags/art) + rubato (resampling, only when needed).**
Do **not** use rodio as the playback engine.

- Symphonia covers every required and most nice-to-have formats in pure Rust, outputs samples in
  their native integer format (no forced f32), and is gapless for MP3/FLAC/Vorbis/WAV/ALAC-in-CAF.
  Known gaps: **AAC/M4A is not gapless** (edit list / iTunSMPB ignored), **native Opus is not shipped**
  (use `symphonia-adapter-libopus`, which pulls in C libopus), no WMA.
- cpal gives us a raw callback, integer sample formats, and on macOS it **already sets the device's
  physical format / nominal sample rate** to the stream config. On Windows it is **shared mode only**
  (with `AUTOCONVERTPCM`), so the Windows audio engine resamples/mixes; **WASAPI exclusive mode is
  not in cpal** (planned for 0.19 via extension traits, no date). If bit-perfect on Windows is a v1 goal,
  plan a Windows-only output backend on the `wasapi` crate (supports exclusive mode today).
- rodio forces everything through an f32 (optionally f64) mixer at one fixed device rate, resampling
  each source to it, and it still depends on Symphonia 0.5. Fine for games; wrong shape for a
  bit-perfect-capable music player. Its useful idea (a queue of decoders feeding one callback) is a
  few hundred lines to own.

## Versions and maintenance (as of 2026-12-02)

| Crate | Latest | Released | Activity | Notes |
|---|---|---|---|---|
| `symphonia` | 0.6.1 | 2026-08-13 | commits through 2026-12-01; 3.5k stars, 127 open issues | 0.6.0 (2026-05-15) was a large breaking rework. MPL-2.0. MSRV 1.85. |
| `cpal` | 0.18.2 | 2026-08-16 | commits through 2026-11-28; 118 open issues | Large unreleased changelog heading to 0.19 (Rust 2024, API renames). Apache-2.0. |
| `rodio` | 0.23.0 | 2026-10-11 | | 0.23 is "a minimal release for users blocked on old cpal" — bumps to cpal 0.18.2; still on `symphonia ^0.5.5`. |
| `lofty` | 0.25.5 | 2026-10-25 | commits through 2026-11-24; 28 open issues | MIT/Apache. MSRV 1.89. |
| `rubato` | 5.1.0 | 2026-11-12 | active | Uses `audioadapter` 5.x for buffer layouts. |
| `wasapi` | 0.28.0 | 2026-11-28 | active (same author as rubato) | Shared + exclusive WASAPI. |
| `coreaudio-rs` | 0.14.2 | 2026-04-29 | | cpal's macOS dependency. |
| `symphonia-adapter-libopus` | 0.3.0 | 2026-05-16 | | Targets `symphonia-core ^0.6`; depends on `opusic-sys` (libopus C bindings). |
| `ffmpeg-next` | 9.1.0 | 2026-11-11 | README: "maintenance-only mode" | Needs FFmpeg shared libs. |
| `gstreamer` (rs) | 0.25.4 | 2026-09-21 | active | Needs GStreamer runtime. |
| `kira` | 0.12.6 | 2026-10-28 | | Game audio; f32 mixer. Not considered further. |

Sources: crates.io API (`/api/v1/crates/<name>`), GitHub repo metadata and release pages
([Symphonia releases](https://github.com/pdeljanov/Symphonia/releases),
[cpal CHANGELOG](https://github.com/RustAudio/cpal/blob/master/CHANGELOG.md),
[rodio CHANGELOG @ v0.23.0](https://github.com/RustAudio/rodio/blob/v0.23.0/CHANGELOG.md)),
[ffmpeg-next README](https://github.com/zmwangx/rust-ffmpeg).

## Candidate: Symphonia (decoding)

### Format support

From the [Symphonia README](https://github.com/pdeljanov/Symphonia) status tables (status scale:
Good < Great < Excellent; "Excellent" = passes compliance tests or matches reference/ffmpeg over a corpus):

| Rejive need | Codec status | Container status | Gapless? | Feature flags (default?) |
|---|---|---|---|---|
| **MP3** (required) | Excellent | native | **Yes** | `mp3` (not default) |
| **FLAC** (required) | Excellent | native | **Yes** | `flac` (default) |
| WAV | PCM Excellent | Wave Excellent | Yes | `wav`, `pcm` (default) |
| AIFF | PCM Excellent | Great | Yes | `aiff` (not default) |
| Ogg Vorbis | Excellent | Ogg Great | Yes | `ogg`, `vorbis` (default) |
| AAC-LC / M4A | Great | ISO/MP4 Great | **No** | `aac`, `isomp4` (not default) |
| HE-AAC v1/v2 | **not implemented** (issue #189 open since 2023) | | | use `symphonia-adapter-fdk-aac` |
| ALAC (.m4a) | Great, gapless codec | ISO/MP4 **not** gapless | No in M4A | `alac`, `isomp4` |
| Opus | **native decoder not published** (`symphonia-codec-opus` exists in repo, not on crates.io; issue #8 open since 2020) | Ogg | | use `symphonia-adapter-libopus` |
| WavPack | in progress, not published | | | |
| WMA | not supported | | | droppable per ticket |

Non-default codecs (MP3, AAC, ALAC) are off by default for patent/royalty reasons; enable with
`mp3`, `aac`, `alac`, `isomp4` or `all`. ([README "Roadmap"](https://github.com/pdeljanov/Symphonia#roadmap))

### Sound quality / sample format

- Decoders emit buffers in the **native sample type** of the stream: `GenericAudioBufferRef` has
  `U8/U16/U24/U32/S8/S16/S24/S32/F32/F64` variants
  ([`symphonia-core/src/audio/generic.rs` @ v0.6.1](https://github.com/pdeljanov/Symphonia/blob/v0.6.1/symphonia-core/src/audio/generic.rs)).
  A 16-bit or 24-bit FLAC therefore arrives as exact integers; nothing forces f32. This is the
  precondition for bit-perfect output.
- Lossy decoders (MP3, AAC, Vorbis) produce float by nature; "bit-perfect" for lossy just means
  "no further processing after decode".
- Symphonia does **no resampling** and no mixing. Resampling, if any, is our choice (see rubato) or the OS's.
- Accuracy is still being refined: recent main-branch MP3 fixes (2026-11: "Fix forgotten final long
  band requantization" #571, "Preserve short bands after mixed-block antialiasing" #613) are not yet
  in a release. Expect a 0.6.2. ([commit log](https://github.com/pdeljanov/Symphonia/commits/main))
- 0.6.1 release notes: fixed MP3 silent sections not decoded, Xing/VBRI tags ignored when the frame
  had a CRC (affects gapless and duration), many fuzz-found panics. Robustness against malformed files
  is still an active area: wrap decode in error handling and skip bad Tracks, don't crash.

### Gapless

- Needs both demuxer and decoder support; enabled via format options. MP3 (LAME/Xing info), FLAC,
  Vorbis, WAV, AIFF are gapless.
- **AAC in MP4/M4A is not gapless**: Symphonia parses but discards the `elst` edit list and does not
  trim encoder priming. A 0.6.1 reproduction shows 49,152 frames decoded for 48,000 source frames
  (+1,152 ≈ 24 ms). Open: [issue #544](https://github.com/pdeljanov/Symphonia/issues/544); an
  unreviewed PR (#574) exists. For iTunes-sourced libraries this matters (live albums, classical).
  Workaround: read `iTunSMPB` ourselves (lofty exposes freeform MP4 atoms) and trim in our engine.
- Ogg delay/padding issue #418 closed 2025-12.

### Seek accuracy

- `SeekMode::Accurate` vs `Coarse`. Open issues worth knowing:
  [#564](https://github.com/pdeljanov/Symphonia/issues/564) FLAC seek to 0 after reaching EOF fails
  (relevant to "replay current Track"; workaround: reopen the file),
  [#568](https://github.com/pdeljanov/Symphonia/issues/568)/[#278](https://github.com/pdeljanov/Symphonia/issues/278) MKV/WebM seek bugs (not a Rejive format),
  [#274](https://github.com/pdeljanov/Symphonia/issues/274) MP3 seek warnings.
- Historic accurate-seek bugs (#19, #133, #261) are closed.
- Accurate seek returns the actual timestamp reached; the engine must discard decoded frames up to
  the requested position (standard Symphonia pattern, see `symphonia-play`).

### Latency to start

Pure in-process probe + decode; no codec process or plugin registry. 0.6.1 "significantly improved
performance of loading media files with large attachments, visuals, or metadata" — relevant to
files with big embedded cover art. Decoder speed is "+/-15% of FFmpeg" per the README. Not measured
here (no Rust toolchain on this machine); worth a prototype timing.

### Binary size

Pure Rust, per-codec crates behind feature flags, "reduced binary size" in 0.6.0. SIMD features
(default on) pull in `rustfft`. Not measured; expect low single-digit MB for the whole decode stack,
versus tens of MB for bundled FFmpeg/GStreamer. Measure in a prototype.

### Tags

Symphonia reads ID3v1/v2, APE, Vorbis comments, MP4 ilst, RIFF and exposes visuals (cover art).
Usable, but **lofty** is the better fit for Library scanning (below).

## Candidate: cpal (output)

### What it gives us

- A raw device callback with typed sample formats (`I16`, `I24`, `I32`, `F32`, `F64`, …), device
  enumeration with stable `DeviceId`s, device-change errors, and stream timestamps.
- 0.18.0: default configs now prefer 48 kHz then 44.1 kHz, and may return `I32`/`I24` on
  high-precision hardware; `DeviceChanged` error kind; `StreamTrait::buffer_size()`.
- Unreleased (master, 0.19): draining `stop()`, xrun reporting via `CallbackInfo::xrun()`,
  `play` renamed `start`. Expect API churn when adopting 0.19.

### macOS (CoreAudio) and bit-perfect

- When building an output stream, cpal **sets the device's physical stream format (bit depth + sample
  rate) best-effort, then falls back to setting `kAudioDevicePropertyNominalSampleRate`**
  ([`macos/device.rs` @ v0.18.2](https://github.com/RustAudio/cpal/blob/v0.18.2/src/host/coreaudio/macos/device.rs),
  comment: "avoids unnecessary conversions"). So opening a stream at the Track's rate makes the
  hardware run at that rate — the key ingredient of bit-perfect on macOS.
- This is a **system-wide** change on the device (affects other apps), and changing rate per Track
  means rebuilding the stream (a short gap at rate changes; gapless only within same-format runs).
- **No hog (exclusive) mode** yet: other apps can still mix in. Tracked under cpal #106 and the 0.19
  goals ([#1220](https://github.com/RustAudio/cpal/issues/1220)): "Exclusive mode on CoreAudio,
  PipeWire & WASAPI". The author of PR #1368 offered a follow-up hog-mode PR.
- Unreleased fixes relevant to us: "Fix the device running at a different sample rate from the stream
  on hardware that reports a continuous rate range" and "Fix `supported_configs()` only reporting
  `F32`, even on hardware that also supports other sample formats" — both bit-perfect-relevant and
  **not in 0.18.2**. Use cpal from git or wait for 0.19.

### Windows (WASAPI) and bit-perfect

- Output streams are initialised in **`AUDCLNT_SHAREMODE_SHARED` with
  `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY`**
  ([`wasapi/device.rs` on master](https://github.com/RustAudio/cpal/blob/master/src/host/wasapi/device.rs)).
  The Windows audio engine therefore converts/resamples to the endpoint mix format set in Sound
  settings, and mixes with other apps. Bit-perfect only by coincidence (file rate == mix format,
  volume at 100%, no enhancements).
- **Exclusive mode is not available.** Open since 2016 ([#106](https://github.com/RustAudio/cpal/issues/106));
  a working PR ([#1368](https://github.com/RustAudio/cpal/pull/1368), Sept 2026, tested with a USB DAC)
  was **deliberately postponed** by maintainers until the 0.19 extension-trait API (#1334) lands.
  0.19 target: "when it's done". RAW mode (#1173/#1195) is also pending.
- ASIO host exists behind a feature (`asio-sys` 0.4.0) but needs the Steinberg SDK at build time
  and an ASIO driver; not a fit for a portable consumer app.
- **Fallback:** the [`wasapi`](https://github.com/HEnquist/wasapi-rs) crate (0.28.0, 2026-11-28)
  supports shared and exclusive modes, exclusive-mode format probing, device notifications and
  default-device following. A Windows-only output backend on it is a bounded piece of work
  (we already own the engine; only the sink differs).

### Gapless with cpal

cpal has no notion of tracks. Gapless is our engine's job: decode the next Track ahead into the same
ring buffer that feeds the callback. Seamless when the next Track has the same rate/channels; when it
differs, either resample it to the current rate (not bit-perfect) or rebuild the stream at the new
rate (bit-perfect, brief gap). That policy is a product decision (see open questions).

## Candidate: rodio (output + engine)

- Every sample is `rodio::Sample = Float` (f32, or f64 with the `64bit` feature)
  ([`src/common.rs` @ v0.23.0](https://github.com/RustAudio/rodio/blob/v0.23.0/src/common.rs)).
  Integer PCM is converted to float.
- Output is a `MixerDeviceSink`: one mixer opened at **one fixed rate** (default now 48 kHz,
  falling back to 44.1 kHz, then device max); sources at other rates are sample-rate-converted to it
  ([`src/stream.rs` @ v0.23.0](https://github.com/RustAudio/rodio/blob/v0.23.0/src/stream.rs)).
  Matching the device to each Track means tearing down and reopening the sink. (The `dither`
  feature is a default feature, applied explicitly via `Source::dither()`.)
- Net: rodio makes bit-perfect structurally hard. f32 can carry 24-bit integers exactly, so a
  carefully configured path (sink at the Track's rate, unity volume, dither off) could be transparent,
  but you would be fighting the library's design.
- 0.23.0 is a stop-gap release; depends on `symphonia ^0.5.5`, so it does not get the 0.6 fixes.
  Seek issues open: f32 position drift ([#942](https://github.com/RustAudio/rodio/issues/942)),
  MP4 `try_seek` resetting to start ([#802](https://github.com/RustAudio/rodio/issues/802)),
  queue seek limitations (#932, #941). Gapless historically requested (#219, #429, #454, closed).
- What rodio would save us: a queue, volume, and a resampler. All three are small with
  cpal + rubato.

## Candidate: FFmpeg bindings (`ffmpeg-next`, `rusty_ffmpeg`, `ffmpeg-sidecar`)

- Widest format support (incl. WMA, HE-AAC, Opus) and correct MP4 gapless via edit lists.
- `ffmpeg-next` is self-declared **maintenance-only**; new FFmpeg APIs may not be ported.
- Must ship FFmpeg shared libraries next to the binary (tens of MB, LGPL/GPL licence compliance,
  code-signing/notarisation of extra dylibs on macOS). Hurts "portable, small" preference.
- Decode only; still needs an output layer (cpal/wasapi), so it does not change the bit-perfect story.
- `ffmpeg-sidecar` (spawns the `ffmpeg` CLI) adds process start latency per Track and a large external binary.
- Verdict: keep as an escape hatch only if a format gap becomes a real user complaint.

## Candidate: GStreamer (`gstreamer-rs` 0.25)

Full pipeline (decode + output, gapless via `playbin`), but requires bundling the GStreamer runtime on
both platforms; heavy, and exclusive output depends on per-platform sink plugins. Not a fit for a
minimal, portable player. Not researched further.

## Candidate: platform-native decoders (Media Foundation / AudioToolbox)

Would give free AAC/HE-AAC/ALAC with correct gapless metadata handling on each OS, but means two
decode code paths with different format coverage (e.g. Ogg Vorbis/Opus coverage differs by OS),
`unsafe` FFI via the `windows` / `objc2-*` crates, and doesn't solve output. Not verified in depth
here; consider only as a targeted fallback for AAC gapless if the `iTunSMPB` workaround proves inadequate.

## Tags and embedded art: lofty

- [lofty 0.25.5](https://github.com/Serial-ATA/lofty-rs): reads (and writes; we won't) ID3v1/v2, APE,
  Vorbis Comments, MP4 ilst, RIFF INFO, AIFF text chunks for AAC (ADTS), APE, AIFF, DSF, FLAC, MP3,
  MP4, MPC, Opus, Ogg Vorbis, Speex, WAV, WavPack. Exposes pictures (embedded art) and audio
  properties (duration, sample rate, bit depth, channels, bitrate) without decoding audio — ideal for
  a fast Library scan and for showing "16/44.1" vs "24/96" in the UI.
- No ASF/WMA support (consistent with dropping WMA).
- Gives access to freeform MP4 atoms (e.g. `iTunSMPB`), useful for the AAC gapless workaround.
- Using lofty for Library + Symphonia for playback means two parsers per file; acceptable (lofty
  only during scan, Symphonia only at play time).

## Resampling: rubato

[rubato 5.1](https://github.com/HEnquist/rubato) offers async sinc (high quality, ratio adjustable
on the fly) and sync FFT resamplers, real-time safe (no allocation in process). Use only when the
device can't run at the Track's rate (or when the user picks "never change device rate"). On Windows
shared mode the OS resamples anyway unless we do it ourselves first to the mix format; doing it in-app
with rubato gives us control over quality. rodio's newer `Resample` source exists too, but we're not
using rodio.

## Comparison summary

| | Symphonia + cpal (+wasapi) | rodio | FFmpeg + cpal | GStreamer |
|---|---|---|---|---|
| MP3 / FLAC | Excellent / Excellent | via Symphonia 0.5 | yes | yes |
| AAC/M4A, ALAC | yes, **not gapless** in MP4 | same, older | yes, gapless | yes |
| Opus | via libopus adapter | via libopus adapter (0.22.2+) | yes | yes |
| WMA | no | no | yes | plugin |
| Native integer samples to device | yes | no (f32 mixer) | yes | depends |
| Device rate follows Track | macOS yes (cpal sets it); Windows needs `wasapi` exclusive | sink reopen | as cpal | sink-dependent |
| Exclusive/hog mode | not in cpal; `wasapi` crate has WASAPI exclusive | no | as cpal | sink-dependent |
| Gapless | our engine; Symphonia gapless for MP3/FLAC/Vorbis/WAV | queue, decoder-dependent | our engine | built in |
| Portable / size | pure Rust, small | small | ships FFmpeg dylibs | ships runtime |
| Engine code we own | moderate (queue, ring buffer, seek, rate policy) | low | moderate + FFI | low |

## Open questions for the user

1. **Bit-perfect ambition on Windows for v1.** Is "macOS follows Track sample rate; Windows uses
   shared mode" acceptable for v1, or must v1 include WASAPI exclusive (a separate Windows output
   backend on `wasapi` until cpal 0.19 ships it)? (Overlaps with ticket 03.)
2. **Sample-rate-change policy.** When consecutive Tracks differ in rate: switch the device (true
   bit-perfect, small gap, and system-wide effect on macOS) or resample to the current rate
   (gapless, not bit-perfect)? Per-user setting?
3. **How much of the Library is AAC/M4A from iTunes?** If a lot, AAC gapless matters and we should
   budget the `iTunSMPB` trimming workaround (or a native decoder fallback).
4. **Opus/HE-AAC worth a C dependency?** Opus needs `symphonia-adapter-libopus` (C libopus),
   HE-AAC needs `symphonia-adapter-fdk-aac` (libfdk-aac, licence caveats). Drop for v1?
5. **Track cpal/Symphonia git or releases?** Several bit-perfect-relevant CoreAudio fixes and MP3
   decoder fixes are on master but unreleased; pinning to git revisions is possible but adds churn.

## Suggested next step

A throwaway prototype (Symphonia 0.6 + cpal git master + lofty) that plays a FLAC 24/96, an MP3
gapless album, and an iTunes M4A album, logging: device format actually set, time to first audio,
binary size with `opt-level="s"`/LTO, and gap length at rate changes. That settles the numbers this
desk research could not measure.
