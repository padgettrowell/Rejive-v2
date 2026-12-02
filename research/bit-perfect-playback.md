# Research: Bit-perfect playback for Rejive v2

Ticket: `.scratch/rejive-v2/issues/03-bit-perfect-playback.md`. Researched 2026-12-02.

This note covers the **output path**: everything from decoded samples to the DAC (the
digital-to-analogue converter). It does not cover decoders or cpal/rodio in general; the sibling note
`research/audio-stack.md` (branch `research/audio-stack`) does. Each claim cites a source in
[Sources](#sources). Anything marked **(unverified)** comes from community reports or my own
reasoning and should be measured before anyone relies on it.

---

## TL;DR

- **What it means.** "Bit-perfect" means the DAC receives exactly the integer samples stored in the
  file: same values, same sample rate, nothing added or changed. It is a property you can *test*,
  not a sound quality.
- **What breaks it.** Four things change samples between the player and the DAC: (1) resampling to
  the device's fixed rate, (2) digital volume or gain (including ReplayGain), (3) mixing with other
  apps' sounds, and (4) OS or driver effects (EQ, "enhancements", loudness, spatial audio). Careless
  format conversion (wrong bit alignment, wrong float↔int scaling) is a fifth, self-inflicted cause.
- **Is it audible?** Mostly no, with modern resamplers and float mixing, at normal listening levels
  ([Meyer & Moran 2007](#s-meyer); see [Audibility](#is-it-audible-why-people-care)). It does matter
  for payloads that only work if the bits arrive intact (HDCD flags, DTS-CD, DSD-over-PCM). People
  also value being able to *prove* nothing in the chain is touching the audio.
- **Windows:** achievable, with **WASAPI exclusive mode**, which bypasses the audio engine. cpal
  cannot do this today: its WASAPI backend is shared-mode only and always converts. Exclusive mode
  is tracked for cpal 0.19 with no date. The `wasapi` crate (0.28) supports exclusive mode,
  format probing and event or polling timing now. Cost: a Windows-only output backend of roughly
  1–2 weeks of careful work, plus the user-visible trade-offs below. ASIO is possible but not worth
  it for v1.
- **macOS:** mostly achievable already. cpal's CoreAudio backend sets the device's **nominal sample
  rate and physical format** to match each stream. With unity gain and no other app playing, the
  float path carries 16- and 24-bit samples exactly. What's missing is **hog mode** (exclusive
  access), which cpal doesn't expose. `coreaudio-rs` does expose it, so Rejive can take it itself.
  "Integer mode" is history, not a target: the devices probed here only offer float32 physical
  formats.
- **What the user gives up for bit-perfect:** other apps and system sounds go silent (Windows
  exclusive; macOS hog mode). Rejive's volume slider either goes away or becomes the device's
  hardware volume. ReplayGain, crossfade and EQ must be off. When consecutive Tracks have different
  sample rates, there's a gap and possibly a click at the change.
- **Recommendation:** treat bit-perfect as an **opt-in output mode** ("Exclusive / bit-perfect"), not
  the default. The default stays shared, convenient and resampled. See [Open questions](#open-questions-for-the-user).

---

## Part 1 — Plain-language explainer

### What "bit-perfect" means

A FLAC or WAV file is a long list of numbers (samples): 44,100 or more per second per channel, each
16 or 24 bits. A DAC turns numbers back into voltage. **Bit-perfect playback means the numbers
arriving at the DAC are identical to the numbers in the file, at the file's sample rate.** For lossy
formats (MP3, AAC) the "file numbers" are whatever the decoder outputs, so bit-perfect only means
"untouched after decoding".

What it is **not**:

- Not "hi-res". A 16-bit/44.1 kHz CD rip played bit-perfectly is still CD quality.
- Not a guarantee of better sound. It guarantees *no change*, and a change is not automatically a
  harm (see below).
- Not about cables or the DAC's analogue stage. It covers only the digital path inside the computer.

### What changes the numbers on the way to the DAC

```
 file ─► decoder ─► [player: volume, ReplayGain, EQ, crossfade] ─► OS ─────────────────────► DAC
                                                                     │ resample to device rate
                                                                     │ convert to float, mix with
                                                                     │   other apps + system sounds
                                                                     │ OS/driver effects (APOs, EQ,
                                                                     │   loudness, spatial)
                                                                     │ OS volume
                                                                     └ convert back to int (± dither)
```

| Alteration | Why it happens | How to avoid it |
| --- | --- | --- |
| **Resampling** (sample-rate conversion) | In shared mode the device runs at one fixed rate. On Windows the user picks it as the "Default Format" in the Sound control panel ([MS: Device Formats](#s-ms-devfmt)). Every stream at another rate gets converted ([MS: AUTOCONVERTPCM](#s-ms-flags)). | Switch the **device** to the Track's rate: Windows exclusive mode, or set the macOS nominal sample rate. |
| **Mixing** | Shared devices mix every app's audio. Windows converts to float for the mix ([MS: Device Formats](#s-ms-devfmt)); macOS mixes in the device's "virtual" format, normally float32 ([Apple header: VirtualFormat](#s-apple-hdr)). | Exclusive access (WASAPI exclusive / CoreAudio hog mode). Otherwise, hope nothing else plays. |
| **Digital volume / gain** | Any multiplication other than ×1.0 changes every sample. This covers the player's own slider, ReplayGain, the OS software volume, and Windows session volume. | Keep the player at unity gain and use the DAC's or amp's **hardware** volume. In WASAPI exclusive mode, software volume is bypassed by design ([MS: Endpoint Volume](#s-ms-epvol)). |
| **Effects / "enhancements"** | Windows APOs (Audio Processing Objects) in three places: stream (SFX), mode (MFX) and endpoint (EFX). **EFX applies even to RAW streams** ([MS: APO architecture](#s-ms-apo)). macOS has no general equivalent, but devices can do DSP. | Windows exclusive mode (no audio engine at all). Turn off "Audio enhancements" and spatial sound. |
| **Dither / requantisation** | Converting a float mix back to the device's integer width can add dither or truncation. | Avoid the mix. Output in the device's native integer format. |
| **Format mistakes** (self-inflicted) | Example: 24-bit samples in a 32-bit container must sit in the *top* 24 bits. cpal had exactly this bug: output was 48 dB too quiet until it was fixed in 0.18.2 ([cpal PR #1305](#s-cpal-1305), [cpal CHANGELOG](#s-cpal-changelog)). Mismatched int↔float scale factors (÷32768 vs ×32767) also break exactness. | Test it (see [Verification](#verification-how-to-prove-it)). |

A useful fact: **32-bit float holds every 16-bit and every 24-bit integer sample exactly.** It has a
24-bit significand, so integers up to ±2²⁴ are representable. Converting int→float→int with
consistent scaling and **no gain** is therefore lossless. A float pipeline is not, by itself, the
enemy. Gain, mixing and resampling are. (This is arithmetic, not a vendor claim. Verify it in Rejive
with the loopback test below.)

### Is it audible? Why people care

The evidence, stated plainly:

- **Resampling and float mixing, done well, are generally inaudible.** The best-known blind test
  ([Meyer & Moran 2007, JAES](#s-meyer)) inserted a CD-standard 16-bit/44.1 kHz A/D/A loop into
  high-resolution playback. Listeners could not detect it at normal-to-loud levels on any of the
  systems tested. The loop's noise was audible only at very elevated levels. That loop degrades the
  signal far more than a modern resampler does.
- **The counter-evidence is small.** Reiss's [2016 meta-analysis](#s-reiss) of 18 studies found a
  small but statistically significant ability to tell high-resolution audio from standard
  resolution. Trained listeners got it right about 60% of the time against 50% chance, often after
  listening for more than 30 seconds. That concerns hi-res *content*, not bit-perfect *delivery*.
  It does show that real differences at this level are subtle at best.
- **Bad processing *is* audible.** Historical OS mixers with poor resamplers, aggressive "loudness"
  or "enhancement" APOs, and 16-bit truncation of an attenuated signal can all be heard. The risk is
  less "the OS resamples" and more "something you didn't choose is processing your music".
  **(unverified as a general claim; it depends on the device and driver.)**

Legitimate reasons to want bit-perfect even if you can't hear resampling:

1. **Payloads that need exact bits.** Three examples: HDCD decoding in some DACs (flags hidden in
   the least significant bit), DTS-encoded CDs (a DTS bitstream disguised as 16/44.1 PCM, which a
   receiver decodes only if every bit arrives intact), and DSD-over-PCM (DoP), which uses marker
   bytes. Any change of the samples destroys these.
2. **Letting the DAC do its job.** Many DACs have carefully designed filters and an analogue or
   high-precision volume control. Sending the native rate at full scale gives them the cleanest
   input.
3. **Verifiability and peace of mind.** "Nothing touches the audio" is a claim you can test and
   show, for example as a status indicator like Roon's "Signal Path".
4. **Avoiding surprises.** Notification sounds mixing into music, a 48 kHz system default silently
   resampling a 44.1 kHz library, or a laptop vendor's loudness APO on by default.

Be honest in the UI: present it as "the DAC gets exactly what's in the file", not as "sounds better".

---

## Part 2 — Windows

### Shared mode (what cpal does today)

- The audio engine mixes all shared streams in floating point at the device's mix format. The
  device's shared-mode format (rate and bit depth) is the **user's** choice in `mmsys.cpl` →
  Advanced → Default Format ([MS: Device Formats](#s-ms-devfmt)). Applications have no supported API
  to change it. (Tools that do it use the undocumented `IPolicyConfig` interface **(unverified, not
  recommended)**.)
- `AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM` inserts "a channel matrixer and a sample rate converter …
  as necessary". `SRC_DEFAULT_QUALITY` selects the better resampler ([MS: stream flags](#s-ms-flags)).
  **cpal 0.18.2 always initialises output in shared mode with both flags**
  ([cpal `wasapi/device.rs` at v0.18.2](#s-cpal-wasapi)).
- APOs: SFX is per stream, before the mix. MFX is per mode, after it. EFX is per endpoint and
  "always applied, even to raw streams" ([MS: APO architecture](#s-ms-apo)). A stream can request
  RAW mode (`AUDCLNT_STREAMOPTIONS_RAW` via `IAudioClient2::SetClientProperties`) when the device
  reports `RawProcessingSupported` ([MS: signal processing modes](#s-ms-modes)). RAW still doesn't
  remove the mix, the resampler or EFX. cpal doesn't set RAW ([cpal #1173 / PR #1195, open](#s-cpal-raw));
  the `wasapi` crate can (`StreamOption::Raw`).
- **Could shared mode be bit-exact by luck?** Possibly, if the Track's rate equals the device
  format, nothing else plays, volume is 100%, and there are no APOs. Microsoft doesn't promise it.
  Its guidance is to use exclusive mode if you "have a hard requirement for bit-exact output or
  custom sample rates" ([MS: Exclusive-Mode Streams](#s-ms-excl)). Treat it as **unverified** and
  measure it.

### Exclusive mode (the bit-perfect route)

What Microsoft documents:

- "In exclusive mode, the application and device exchange audio data directly, without
  intervention by the audio engine" ([MS: Device Formats](#s-ms-devfmt)). There's no mixer, no
  resampler and no APOs. Only driver or hardware DSP remains, which the OS can't control.
- The format must be one the **driver** accepts. `IsFormatSupported(EXCLUSIVE, …)` asks the driver
  directly. Some drivers accept 1–2 channel PCM only as a plain `WAVEFORMATEX` and reject the same
  format as `WAVEFORMATEXTENSIBLE`, so query both ([MS: Device Formats](#s-ms-devfmt)).
- **24-in-32 packing:** `WAVEFORMATEXTENSIBLE.wBitsPerSample` is the container size and
  `wValidBitsPerSample` is the precision, e.g. 24 valid bits in 32 ([MS: WAVEFORMATEXTENSIBLE](#s-ms-wfx)).
  The valid bits are left-aligned (MSB) in the container (ksmedia.h, quoted in
  [cpal PR #1305](#s-cpal-1305)). USB DACs commonly expose 24-in-32, 24-packed (3 bytes) and 16-bit.
  Negotiate in order. For example, CamillaDSP prefers S32 > S24 > S16 > F32
  ([CamillaDSP WASAPI doc](#s-cdsp-wasapi)).
- **Event-driven exclusive:** `hnsPeriodicity` must equal `hnsBufferDuration`. WASAPI allocates two
  buffers and ping-pongs between them, and each event requires filling a whole buffer. If
  `Initialize` returns `AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED`, re-activate the client and retry with
  the aligned size ([MS: IAudioClient::Initialize](#s-ms-init)). Use MMCSS ("Pro Audio" / "Audio")
  for the feeding thread ([MS: Exclusive-Mode Streams](#s-ms-excl)).
- **Polling fallback:** `wasapi-rs` notes that event-driven exclusive mode "is not supported by all
  devices", and that devices on the standard Windows USB audio driver "can have issues with
  stuttering". Polling mode avoids this ([wasapi-rs `initialize_client` docs](#s-wasapi-api)).
  CamillaDSP exposes a `polling` switch for this reason ([CamillaDSP](#s-cdsp-wasapi)). **Rejive
  needs both modes, or a fallback from one to the other.**
- **User policy:** each device has "Allow applications to take exclusive control" (on by default)
  and "Give exclusive mode applications priority" (on by default, so exclusive pre-empts shared).
  If exclusive is disallowed, `Initialize` fails with `AUDCLNT_E_EXCLUSIVE_MODE_NOT_ALLOWED`. If
  another app holds the device, it fails with `AUDCLNT_E_DEVICE_IN_USE`
  ([MS: Exclusive-Mode Streams](#s-ms-excl), [MS: Initialize](#s-ms-init)).
- **Microsoft's own warning:** exclusive streams "seize the audio endpoint — all system sounds,
  notifications, and audio from other applications are silenced … Always provide a user-visible
  option to fall back to shared mode, and release the device promptly when your application loses
  focus" ([MS: Exclusive-Mode Streams](#s-ms-excl)). For a music player, "release when not
  streaming" (on pause or stop) is the sensible reading, not "release on focus loss".
- **Volume:** session volume interfaces "have no effect on exclusive-mode streams".
  `IAudioEndpointVolume` uses the device's **hardware** volume if it has one. If it doesn't, the
  software endpoint volume "affect[s] the volume level in shared mode, but not in exclusive mode"
  ([MS: Endpoint Volume Controls](#s-ms-epvol)). So in exclusive mode Rejive's slider can drive
  `IAudioEndpointVolume`: still bit-perfect, because the attenuation happens in the DAC. Or, if the
  device has no hardware volume, the slider is disabled and the user turns the amp's knob.
- **Sample-rate changes:** one `IAudioClient` supports exactly one `Initialize` for its lifetime
  ([MS: Initialize](#s-ms-init)). A Track at a different rate means tearing down and re-creating the
  client. That gives an audible gap, and some DACs click or mute while they relock (device dependent,
  **unverified** magnitudes). Gapless playback holds only between Tracks with the same format.
- **No loopback on exclusive streams.** WASAPI loopback capture is shared-only
  ([MS: stream flags](#s-ms-flags)), so you can't self-verify exclusive output in software on the
  same endpoint. See Verification.

### ASIO

- ASIO is Steinberg's driver API. It bypasses the Windows audio stack and is always exclusive
  ([Roon: Exclusive Mode](#s-roon-excl)). Pro and prosumer interfaces and some audiophile USB DACs
  ship ASIO drivers. Generic consumer devices don't.
- cpal has an `asio` feature. It needs the ASIO SDK (downloaded at build time unless
  `CPAL_ASIO_DIR` is set) and LLVM/Clang for bindgen ([cpal README](#s-cpal-readme)).
- Licensing: in October 2025 Steinberg added **GPLv3** as an option next to its proprietary ASIO
  licence ([Steinberg press release / coverage](#s-asio-license)). A closed or permissive Rejive would
  still need the proprietary agreement. Check before shipping.
- **Verdict:** WASAPI exclusive is already bit-perfect on any device that supports it. ASIO adds
  build complexity, licensing questions and a third output path, for a benefit limited to devices
  whose WASAPI drivers are poor. Not for v1.

### Windows audio enhancements

Exclusive mode skips the engine's APOs entirely. In shared mode the user should turn off "Audio
enhancements" and spatial sound for the device. Rejive can't do this through a supported API; it can
only detect effects (`AudioEffectsManager` in the `wasapi` crate, or the WinRT
`AudioRenderEffectsManager` ([MS: APO architecture](#s-ms-apo))) and show a hint.

---

## Part 3 — macOS (CoreAudio)

### How the HAL works

- Each output stream has a **physical format**, "the data format in which the hardware … performs
  its IO transactions". It also has a **virtual format**, "in which all IOProcs … perform IO
  transactions" ([Apple header `AudioHardwareBase.h`](#s-apple-hdr)). Apps (IOProcs) are mixed in the
  virtual format, normally float32, then converted to the physical format.
- The device has one **nominal sample rate** (`kAudioDevicePropertyNominalSampleRate`), chosen from
  `kAudioDevicePropertyAvailableNominalSampleRates` ([Apple header](#s-apple-hdr)). It is **global
  to the device**: any app can change it, and every other app on that device is then resampled.
  This is how macOS players do per-Track rate switching **without** exclusive access.
- The output AudioUnit (AUHAL) has a built-in `AudioConverter` between the client format and the
  device format. Changing either "will generally be a disruptive event"
  ([Apple TN2091](#s-apple-tn2091)). If the app's stream rate differs from the device's nominal
  rate, the converter resamples.

### What cpal already does (good news)

On every `build_output_stream`, cpal's CoreAudio backend first tries to set the **physical format**
(bit depth and rate) to match the stream config. If that fails, it falls back to setting the
**nominal sample rate**, and it waits for the device to confirm the change
([cpal `coreaudio/macos/device.rs`, `format.rs`](#s-cpal-ca)). This is in v0.18.2 as well as on
master. Recent fixes make it reliable on devices that report continuous rate ranges and on slow
switches ([cpal CHANGELOG](#s-cpal-changelog)).

So on macOS, if Rejive builds the stream at the **Track's** sample rate and feeds unmodified samples
at unity gain, the path is: decoded ints → f32 (exact) → HAL (no resample, since rates match) →
physical format. If nothing else is mixing, that is plausibly bit-perfect. **(Unverified: Apple
doesn't document a bit-exact guarantee. Verify with loopback.)** Roon describes CoreAudio as
"capable of bit-perfect playback" ([Roon: Audio on macOS](#s-roon-mac)).

### Hog mode (exclusive access)

- `kAudioDevicePropertyHogMode` is a `pid_t` naming the process with exclusive access, or −1.
  Setting it toggles ownership. Also, "if the AudioDevice is in a non-mixable mode, the HAL will
  automatically take hog mode on behalf of the first process to start an IOProc"
  ([Apple header `AudioHardware.h`](#s-apple-hdr)). Related:
  `kAudioHardwarePropertyHogModeIsAllowed` (per-process opt-out of that automatic hogging).
- Apple's stance, from a Core Audio engineer quoted on the Apple Developer Forums: hog mode "is a
  really unfriendly thing to assert on the system … should only be used in circumstances where it is
  essential like sending non-mixable data (such as AC-3) … The vast majority of apps are best off
  pretending like hog mode doesn't exist" ([Apple forums thread 70274](#s-apple-forum-hog)).
- What it adds over rate switching: it stops other apps (notifications, browser) from mixing in, and
  stops them from changing the device's rate under you. The cost is that they go silent.
- **Rust:** cpal doesn't expose hog mode (cpal #106 is open; the PR #1368 author offered a CoreAudio
  follow-up). `coreaudio-rs` 0.14 has `get_hogging_pid` and `toggle_hog_mode` in
  `audio_unit::macos_helpers` ([coreaudio-rs source](#s-coreaudio-rs)). cpal's `Device` keeps its
  `AudioDeviceID` private, but it exposes the device UID, which maps back to an ID through the HAL.
  Rejive could take hog mode on that device before building the cpal stream. **(Unverified that
  cpal's AUHAL then runs normally in the hogging process. It should, since hog mode is per process,
  but this needs a spike.)**

### "Integer mode": history, not a target

- CoreAudio formats carry `kAudioFormatFlagIsNonMixable` ("only used when interacting with the HAL's
  stream format information") ([Apple header `CoreAudioBaseTypes.h`](#s-apple-hdr)). The deprecated
  `kAudioDevicePropertySupportsMixing` describes devices where "all IO is performed in each
  AudioStream's current physical format". An integer, non-mixable physical format lets a client hand
  integer samples straight to the driver, with no float stage. Players marketed this as "Integer
  Mode".
- Today it depends on the driver offering such formats. **Probe on this machine (macOS 27.2,
  2026-12-02):** the built-in output, a Bluetooth device and a virtual device each list only
  `float32`, mixable physical formats, so integer mode is impossible on them. USB class-compliant
  DACs weren't tested.
- Audirvana's integer mode reportedly relies on its own driver component, which Apple's kernel-extension
  restrictions have made fragile (community reports, **unverified**: [Audirvana forum](#s-audirvana)).
- Because float32 carries 24-bit samples exactly, integer mode adds nothing to *bit-perfection*
  when there is no gain and no mixing. **Not worth pursuing.**

### Volume on macOS

`kAudioDevicePropertyVolumeScalar` is the device's volume control ([Apple header](#s-apple-hdr)).
Whether it's analogue/hardware or a software gain inside the driver varies by device **(unverified
per device)**. Many USB DACs expose no volume control, and the system slider is then disabled. For
bit-perfect mode Rejive should leave its own gain at 1.0, and either drive the device's volume
control (if present) or tell the user to use the DAC's or amp's volume.

---

## Part 4 — What other players do

| Player | Windows | macOS | Source / confidence |
| --- | --- | --- | --- |
| **foobar2000** | Built-in WASAPI exclusive output since 1.6.7 (2021). Repeated work on exclusive format negotiation, channel masks and device-specific workarounds through 2.1 | (not checked) | [foobar2000 changelog](#s-fb2k): primary |
| **Roon** | WASAPI (exclusive optional) and ASIO (always exclusive). "Signal Path" UI shows whether playback is bit-perfect. DSP volume is pass-through at 100% | CoreAudio exclusive optional. Settings for integer mode and power-of-2 buffers | [Roon help: Exclusive Mode, Audio on macOS](#s-roon-excl): primary for settings |
| **Audirvana** | (not checked) | Exclusive access (hog), "Integer Mode" via its own driver component; reports of breakage on recent macOS | [Audirvana community](#s-audirvana): community, unverified |
| **Apple Music (Music.app)** | n/a | Lossless and hi-res streaming. Whether it switches the device's sample rate per track is **contested**: Apple's support page is silent, community reports conflict, and LosslessSwitcher exists to do it | [Apple support 118295](#s-apple-lossless), community threads: unverified |
| **Swinsian** | n/a | No primary documentation found on exclusive or hog mode or rate switching | **unverified, open** |
| **CamillaDSP** (Rust, `wasapi` + `coreaudio-rs`) | Exclusive/shared, polling/event, format priority S32>S24>S16>F32 | Sets physical format or rate; optional hog mode (`exclusive: true`) | [CamillaDSP docs](#s-cdsp-wasapi): primary; a useful Rust reference implementation |

The pattern among serious players: an **opt-in** exclusive mode, automatic per-Track rate matching,
unity or device volume, and a visible indicator of the signal path.

---

## Part 5 — Rust crates and their gaps

| Need | cpal 0.18.2 | `wasapi` 0.28.0 | `coreaudio-rs` 0.14.2 / `objc2-core-audio` |
| --- | --- | --- | --- |
| WASAPI exclusive | **No.** Shared + AUTOCONVERTPCM only. #106 open, PR #1368 parked until the 0.19 backend-extension API (#1220, #1334) | **Yes** (`StreamMode` exclusive/shared × events/polling) | — |
| Exclusive format probing | — | `is_supported_exclusive_with_quirks` retries WAVEFORMATEX and channel masks; device data ranges | — |
| 24-in-32 correct packing | Fixed in 0.18.2 | Caller writes bytes. Must left-align itself | — |
| RAW / no-APO stream option | No (PR #1195 open) | `AudioClientProperties::set_option(StreamOption::Raw)` | — |
| Endpoint (hardware) volume | No | Not wrapped. `Device::as_immdevice()` → activate `IAudioEndpointVolume` via `windows` crate | — |
| ASIO | `asio` feature (SDK + LLVM) | — | — |
| Set device nominal rate / physical format | **Yes**, automatically per stream | — | `set_device_sample_rate`, `set_device_physical_stream_format`, `find_matching_physical_format` |
| Hog mode | **No** | — | `toggle_hog_mode`, `get_hogging_pid` |
| Rate-change / device-alive listeners | Internal | Session/device notifications | `RateListener`, `AliveListener` |

Sources: [cpal source/CHANGELOG/issues](#s-cpal-wasapi), [wasapi-rs README and api.rs](#s-wasapi-api),
[coreaudio-rs macos_helpers.rs](#s-coreaudio-rs).

**Implication for architecture:** on macOS, keep cpal and add a small hog-mode helper. On Windows,
the bit-perfect path needs a **separate output backend on the `wasapi` crate**, behind the same
"output sink" seam as the cpal path. This matches the sibling audio-stack note. Alternatively, wait
for cpal 0.19, which has no date.

### Pipeline rules for bit-perfect mode (apply to both platforms)

1. Open the device at the **Track's** sample rate and the device's best native integer format. On
   Windows exclusive, try S32 (24-in-32), then S24 packed, S16, F32.
2. Gain is exactly 1.0. No ReplayGain, crossfade, EQ or software volume. Any of these makes output
   *not* bit-perfect, and the UI should say so.
3. Hand over integers unchanged. Bit-depth expansion is lossless if done by shifting: 16-bit into a
   24-bit container is a left shift. If float sits in between, use one consistent scale factor both
   ways.
4. Gapless only across Tracks with the same rate, bit depth and channel count. Otherwise close and
   reopen the device and accept a gap.
5. Release exclusive access on pause or stop (Microsoft's guidance). Reacquire on play, and handle
   `DEVICE_IN_USE` or `EXCLUSIVE_MODE_NOT_ALLOWED` by falling back to shared mode with a visible
   notice.

---

## User-visible trade-offs (summary)

| Trade-off | Windows exclusive | macOS rate-switch only | macOS + hog mode |
| --- | --- | --- | --- |
| Other apps / system sounds | **Silenced** | Still play, and get mixed in (breaks bit-perfect while they play) | **Silenced** |
| Rejive volume slider | Hardware endpoint volume, or disabled | Must be unity, or device volume | Same |
| Rate change between Tracks | Gap + possible click (reinit) | Gap + possible click (device relock); other apps resampled | Gap + possible click |
| Failure modes | User disabled exclusive; device busy; USB stutter (needs polling) | Device refuses rate | Another app already hogging |

---

## Verification: how to prove it

From cheapest to most rigorous:

1. **DAC rate indicator.** Many DACs display the incoming sample rate. This verifies rate switching
   only, not bits.
2. **Bitstream canaries.** Play a **DTS-CD** WAV (DTS bitstream packed as 16/44.1 PCM) over S/PDIF
   or HDMI to an AV receiver. The receiver shows "DTS" and plays cleanly only if every bit is intact.
   Any gain, dither, resampling or mixing turns it into loud noise. Similarly, a DAC with an **HDCD**
   decoder lights its HDCD indicator only if the LSB flags survive. And **DoP** (DSD over PCM) plays
   as DSD only if the marker bytes survive. All three are pass/fail tests that need suitable
   hardware.
3. **Software loopback (tests Rejive's own pipeline).** Output to a virtual device: VB-Cable on
   Windows (the `wasapi` crate's device tests use it, [wasapi-rs README](#s-wasapi-api)), BlackHole
   on macOS ([BlackHole](#s-blackhole)). Capture the other side, align the start, and compare
   sample-for-sample against the decoded file. The difference must be all zeros ("null test"). This
   catches packing, scaling and gain bugs, and suits CI. It doesn't exercise the real DAC driver.
4. **Hardware digital loopback (full chain).** Play to a device with S/PDIF or AES out, cable it to
   a second interface's digital input, record at the same rate, and null-test against the source.
   This is the gold standard. It covers driver and OS behaviour on the real device.

Recommended for Rejive: (3) as an automated test of the bit-perfect output path, plus a documented
manual run of (4) or (2) per platform before calling it "bit-perfect" in the UI.

---

## Open questions for the user

1. **Is bit-perfect a v1 requirement, or v1.x?** On macOS it's cheap: rate matching comes with cpal,
   and hog mode is a small helper. On Windows it means a second output backend (`wasapi` crate),
   roughly 1–2 weeks with negotiation, polling fallback and device-loss handling. Or Rejive waits
   for cpal 0.19.
2. **Default mode.** Shared (convenient, resampled) by default with an opt-in "Exclusive /
   bit-perfect" toggle? Or exclusive by default, like Spotify's and Roon's exclusive options for
   audiophile users?
3. **Volume in bit-perfect mode.** Drive the device's hardware volume where available, or hide or
   disable Rejive's slider? (Legacy Rejive had a volume slider.)
4. **Rate-change policy in a mixed-rate Queue.** Reopen the device per Track (bit-perfect, gaps
   between different-rate Tracks)? Or resample to the first Track's rate (gapless, not bit-perfect)?
   Or make it a setting?
5. **Which features must turn off in bit-perfect mode?** ReplayGain, crossfade and any future EQ.
   Should the UI grey them out, or should using them silently drop to a "not bit-perfect" indicator?
6. **Should Rejive show a signal-path indicator** ("Bit-perfect: 24-bit / 96 kHz → USB DAC") like
   Roon? It would make the feature honest and testable.
7. **ASIO:** confirm it's out of scope (recommended), given the licensing and build cost.
8. **Your hardware.** Which DAC(s) do you use? It determines whether hardware volume exists, whether
   event-driven exclusive stutters, and which formats to prioritise. Do you have anything with
   S/PDIF in/out for loopback verification?

---

## Sources

Microsoft (Microsoft Learn):
- <a id="s-ms-excl"></a>Exclusive-Mode Streams — https://learn.microsoft.com/en-us/windows/win32/coreaudio/exclusive-mode-streams
- <a id="s-ms-devfmt"></a>Device Formats — https://learn.microsoft.com/en-us/windows/win32/coreaudio/device-formats
- <a id="s-ms-flags"></a>AUDCLNT_STREAMFLAGS_XXX Constants — https://learn.microsoft.com/en-us/windows/win32/coreaudio/audclnt-streamflags-xxx-constants
- <a id="s-ms-init"></a>IAudioClient::Initialize — https://learn.microsoft.com/en-us/windows/win32/api/audioclient/nf-audioclient-iaudioclient-initialize
- <a id="s-ms-wfx"></a>WAVEFORMATEXTENSIBLE — https://learn.microsoft.com/en-us/windows/win32/api/mmreg/ns-mmreg-waveformatextensible
- <a id="s-ms-epvol"></a>Endpoint Volume Controls — https://learn.microsoft.com/en-us/windows/win32/coreaudio/endpoint-volume-controls
- <a id="s-ms-apo"></a>Audio Processing Object Architecture — https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-processing-object-architecture
- <a id="s-ms-modes"></a>Audio Signal Processing Modes — https://learn.microsoft.com/en-us/windows-hardware/drivers/audio/audio-signal-processing-modes

Apple:
- <a id="s-apple-hdr"></a>macOS SDK headers (Xcode, macOS 27.2 SDK): `CoreAudio.framework/Headers/AudioHardware.h` (`kAudioDevicePropertyHogMode`, `kAudioHardwarePropertyHogModeIsAllowed`, `kAudioDevicePropertyVolumeScalar`), `AudioHardwareBase.h` (`NominalSampleRate`, `PhysicalFormat`, `VirtualFormat`), `AudioHardwareDeprecated.h` (`SupportsMixing`), `CoreAudioTypes.framework/Headers/CoreAudioBaseTypes.h` (`kAudioFormatFlagIsNonMixable`). Online: https://developer.apple.com/documentation/coreaudio/kaudiodevicepropertyhogmode
- <a id="s-apple-tn2091"></a>TN2091, Device input using the HAL Output Audio Unit — https://developer.apple.com/library/archive/technotes/tn2091/_index.html
- <a id="s-apple-forum-hog"></a>Apple Developer Forums, "How to set hog mode using core audio" (quotes a Core Audio engineer) — https://developer.apple.com/forums/thread/70274
- <a id="s-apple-lossless"></a>About lossless audio in Apple Music — https://support.apple.com/en-us/118295
- Local probe: a Swift program enumerating `kAudioStreamPropertyAvailablePhysicalFormats` on this Mac (macOS 27.2.1), 2026-12-02. The built-in, Bluetooth and virtual outputs list only float32 mixable formats.

Rust crates (read via `gh api`):
- <a id="s-cpal-wasapi"></a>cpal `src/host/wasapi/device.rs` (v0.18.2 and master): `AUDCLNT_SHAREMODE_SHARED` + `AUTOCONVERTPCM` + `SRC_DEFAULT_QUALITY` — https://github.com/RustAudio/cpal/blob/v0.18.2/src/host/wasapi/device.rs
- <a id="s-cpal-ca"></a>cpal `src/host/coreaudio/macos/device.rs`, `format.rs` (`set_physical_format`, `set_sample_rate`) — https://github.com/RustAudio/cpal/tree/master/src/host/coreaudio/macos
- <a id="s-cpal-changelog"></a>cpal CHANGELOG (0.18.2: "WASAPI: Fix 24-bit samples not being packed into the upper bits") — https://github.com/RustAudio/cpal/blob/master/CHANGELOG.md
- <a id="s-cpal-readme"></a>cpal README (ASIO feature, build requirements) — https://github.com/RustAudio/cpal
- <a id="s-cpal-1305"></a>cpal PR #1305 (24-in-32 alignment analysis; superseded by #1309) — https://github.com/RustAudio/cpal/pull/1305
- cpal issue #106 "Support Exclusive Mode" — https://github.com/RustAudio/cpal/issues/106 ; PR #1368 "feat(wasapi): add opt-in exclusive output support" (parked pending the new API) — https://github.com/RustAudio/cpal/pull/1368 ; v0.19 goals #1220 — https://github.com/RustAudio/cpal/issues/1220
- <a id="s-cpal-raw"></a>cpal issue #1173 / PR #1195 (WASAPI raw stream mode) — https://github.com/RustAudio/cpal/pull/1195
- <a id="s-wasapi-api"></a>wasapi-rs 0.28.0 README and `src/api.rs` (`initialize_client` docs, `is_supported_exclusive_with_quirks`, `StreamOption::Raw`, `as_immdevice`) — https://github.com/HEnquist/wasapi-rs
- <a id="s-coreaudio-rs"></a>coreaudio-rs 0.14.2 `src/audio_unit/macos_helpers.rs` (`toggle_hog_mode`, `set_device_sample_rate`, `set_device_physical_stream_format`) — https://github.com/RustAudio/coreaudio-rs/blob/master/src/audio_unit/macos_helpers.rs
- <a id="s-cdsp-wasapi"></a>CamillaDSP v4.1.3 docs: `backend_wasapi.md`, `backend_coreaudio.md` — https://github.com/HEnquist/camilladsp
- <a id="s-blackhole"></a>BlackHole (macOS loopback driver) — https://github.com/ExistentialAudio/BlackHole

Other:
- <a id="s-asio-license"></a>Steinberg ASIO GPLv3 dual-licence (Oct 2025): Steinberg press release PDF https://ocl-steinberg-live.steinberg.net/_storage/asset/808575/storage/master/Press%20Release%20-%202025-10-15%20-%20OBS%20Partnership-%20EN.pdf ; coverage https://librearts.org/2025/11/steinberg-relicenses-vst3-and-asio/
- <a id="s-fb2k"></a>foobar2000 changelog — https://www.foobar2000.org/changelog
- <a id="s-roon-excl"></a>Roon help: Exclusive Mode — https://help.roonlabs.com/portal/en/kb/articles/exclusive-mode ; Sound Quality — https://help.roonlabs.com/portal/en/kb/articles/sound-quality
- <a id="s-roon-mac"></a>Roon help: Audio on macOS — https://help.roonlabs.com/portal/en/kb/articles/audio-on-osx
- <a id="s-audirvana"></a>Audirvana community, "Integer mode" threads — https://community.audirvana.com/t/integer-mode/35951 (community, unverified)
- <a id="s-meyer"></a>Meyer & Moran (2007), "Audibility of a CD-Standard A/D/A Loop Inserted into High-Resolution Audio Playback", JAES 55(9) — https://aes2.org/publications/elibrary-page/?id=14195
- <a id="s-reiss"></a>Reiss (2016), "A Meta-Analysis of High Resolution Audio Perceptual Evaluation", JAES 64(6) — https://aes2.org/publications/elibrary-page/?id=18296 ; QMUL summary https://c4dm.eecs.qmul.ac.uk/news/2016-06-29.Hi-Res-Audio_Meta-Analysis/
- LosslessSwitcher (auto rate-switching for Apple Music, community tool) — https://github.com/taltalon/LosslessSwitcher
