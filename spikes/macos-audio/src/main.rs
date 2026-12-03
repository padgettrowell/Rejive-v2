//! Throwaway spike for the "macOS audio spike" wayfinder ticket.
//! Checks whether Bit-perfect mode can be built from cpal + coreaudio-rs:
//! hog mode alongside a cpal stream, fixed-rate streams, and hardware volume.
//! Plays short, quiet sine tones on the default output device.

use std::ffi::c_void;
use std::ptr::{null, NonNull};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use coreaudio::audio_unit::macos_helpers as mh;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectHasProperty,
    AudioObjectID, AudioObjectIsPropertySettable, AudioObjectPropertyAddress,
    AudioObjectSetPropertyData,
};
use objc2_core_audio_types::AudioStreamBasicDescription;

const fn fourcc(s: &[u8; 4]) -> u32 {
    u32::from_be_bytes(*s)
}
const SCOPE_GLOBAL: u32 = fourcc(b"glob");
const SCOPE_OUTPUT: u32 = fourcc(b"outp");
const NOMINAL_RATE: u32 = fourcc(b"nsrt");
const STREAMS: u32 = fourcc(b"stm#");
const PHYSICAL_FORMAT: u32 = fourcc(b"pft ");
const VOLUME_SCALAR: u32 = fourcc(b"volm");
const VIRTUAL_MAIN_VOLUME: u32 = fourcc(b"vmvc");
const SUPPORTS_MIXING: u32 = fourcc(b"mix?");

fn addr(sel: u32, scope: u32, element: u32) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress { mSelector: sel, mScope: scope, mElement: element }
}

unsafe fn get<T: Copy>(id: AudioObjectID, a: AudioObjectPropertyAddress, init: T) -> Result<T, i32> {
    let mut v = init;
    let mut size = std::mem::size_of::<T>() as u32;
    let st = AudioObjectGetPropertyData(
        id,
        NonNull::from(&a),
        0,
        null(),
        NonNull::from(&mut size),
        NonNull::from(&mut v).cast::<c_void>(),
    );
    if st == 0 { Ok(v) } else { Err(st) }
}

unsafe fn set<T: Copy>(id: AudioObjectID, a: AudioObjectPropertyAddress, v: T) -> Result<(), i32> {
    let st = AudioObjectSetPropertyData(
        id,
        NonNull::from(&a),
        0,
        null(),
        std::mem::size_of::<T>() as u32,
        NonNull::from(&v).cast::<c_void>(),
    );
    if st == 0 { Ok(()) } else { Err(st) }
}

fn has(id: AudioObjectID, a: AudioObjectPropertyAddress) -> bool {
    unsafe { AudioObjectHasProperty(id, NonNull::from(&a)) }
}

fn settable(id: AudioObjectID, a: AudioObjectPropertyAddress) -> bool {
    let mut b: u8 = 0;
    unsafe { AudioObjectIsPropertySettable(id, NonNull::from(&a), NonNull::from(&mut b)) == 0 && b != 0 }
}

fn nominal_rate(dev: AudioObjectID) -> f64 {
    unsafe { get(dev, addr(NOMINAL_RATE, SCOPE_GLOBAL, 0), 0f64).unwrap_or(-1.0) }
}

fn physical_format(dev: AudioObjectID) -> String {
    unsafe {
        let a = addr(STREAMS, SCOPE_OUTPUT, 0);
        let mut size = 0u32;
        if AudioObjectGetPropertyDataSize(dev, NonNull::from(&a), 0, null(), NonNull::from(&mut size)) != 0 || size == 0 {
            return "no output streams".into();
        }
        let mut ids = vec![0u32; size as usize / 4];
        if AudioObjectGetPropertyData(dev, NonNull::from(&a), 0, null(), NonNull::from(&mut size), NonNull::new(ids.as_mut_ptr()).unwrap().cast()) != 0 {
            return "stream list failed".into();
        }
        let zero: AudioStreamBasicDescription = std::mem::zeroed();
        match get(ids[0], addr(PHYSICAL_FORMAT, SCOPE_GLOBAL, 0), zero) {
            Ok(f) => format!(
                "{} Hz, {} ch, {} bits, flags {:#x} ({})",
                f.mSampleRate,
                f.mChannelsPerFrame,
                f.mBitsPerChannel,
                f.mFormatFlags,
                if f.mFormatFlags & 1 != 0 { "float" } else { "integer" }
            ),
            Err(e) => format!("error {e}"),
        }
    }
}

fn hog_pid(dev: AudioObjectID) -> i32 {
    mh::get_hogging_pid(dev).unwrap_or(-2)
}

/// Opens a cpal stream on the default output at `rate`, plays a quiet tone for `secs`,
/// and reports what the device did while it was open.
/// `pinned`: true opens the device found by enumeration (cpal uses a HAL output unit pinned to
/// it); false uses `default_output_device()` (cpal uses the DefaultOutput unit, which follows
/// the system default).
fn play(label: &str, rate: u32, format: cpal::SampleFormat, dev_id: AudioObjectID, secs: f32, pinned: Option<&cpal::Device>) {
    let how = if pinned.is_some() { "pinned device" } else { "default-output device" };
    println!("\n-- {label}: cpal stream at {rate} Hz, {format:?}, {how}");
    let before = nominal_rate(dev_id);
    let device = match pinned {
        Some(d) => d.clone(),
        None => match cpal::default_host().default_output_device() {
            Some(d) => d,
            None => {
                println!("   NO DEFAULT OUTPUT DEVICE");
                return;
            }
        },
    };
    let config = cpal::StreamConfig { channels: 2, sample_rate: rate, buffer_size: cpal::BufferSize::Default };
    let frames = Arc::new(AtomicU64::new(0));
    let f2 = frames.clone();
    let mut phase = 0f32;
    let step = 440.0 * std::f32::consts::TAU / rate as f32;
    let err = |e| eprintln!("   stream error: {e}");
    let stream = match format {
        cpal::SampleFormat::I16 => device.build_output_stream::<i16, _, _>(
            config,
            move |out: &mut [i16], _| {
                for fr in out.chunks_mut(2) {
                    let s = (phase.sin() * 0.03 * i16::MAX as f32) as i16;
                    phase = (phase + step) % std::f32::consts::TAU;
                    fr.fill(s);
                }
                f2.fetch_add(out.len() as u64 / 2, Ordering::Relaxed);
            },
            err,
            Some(Duration::from_secs(2)),
        ),
        _ => device.build_output_stream::<f32, _, _>(
            config,
            move |out: &mut [f32], _| {
                for fr in out.chunks_mut(2) {
                    let s = phase.sin() * 0.03;
                    phase = (phase + step) % std::f32::consts::TAU;
                    fr.fill(s);
                }
                f2.fetch_add(out.len() as u64 / 2, Ordering::Relaxed);
            },
            err,
            Some(Duration::from_secs(2)),
        ),
    };
    let stream = match stream {
        Ok(s) => s,
        Err(e) => {
            println!("   BUILD FAILED: {e}");
            return;
        }
    };
    let after_build = nominal_rate(dev_id);
    if let Err(e) = stream.play() {
        println!("   PLAY FAILED: {e}");
        return;
    }
    std::thread::sleep(Duration::from_secs_f32(secs));
    let n = frames.load(Ordering::Relaxed);
    println!("   device rate: before {before} -> after build {after_build} -> while playing {}", nominal_rate(dev_id));
    println!("   physical format while playing: {}", physical_format(dev_id));
    println!("   callback frames in {secs}s: {n} (expected ~{})", (rate as f32 * secs) as u64);
    println!("   hog pid while playing: {}", hog_pid(dev_id));
    drop(stream);
    std::thread::sleep(Duration::from_millis(200));
    println!("   device rate after stream dropped: {}", nominal_rate(dev_id));
}

fn volume_report(dev: AudioObjectID) {
    for (name, sel, el) in [
        ("VolumeScalar el 0 (main)", VOLUME_SCALAR, 0),
        ("VolumeScalar el 1", VOLUME_SCALAR, 1),
        ("VolumeScalar el 2", VOLUME_SCALAR, 2),
        ("VirtualMainVolume", VIRTUAL_MAIN_VOLUME, 0),
    ] {
        let a = addr(sel, SCOPE_OUTPUT, el);
        if !has(dev, a) {
            println!("   {name}: not present");
            continue;
        }
        let v: Result<f32, i32> = unsafe { get(dev, a, 0f32) };
        let can = settable(dev, a);
        let write = match v {
            Ok(v) if can => {
                let probe = if v > 0.05 { v - 0.05 } else { v + 0.05 };
                let r1 = unsafe { set(dev, a, probe) };
                std::thread::sleep(Duration::from_millis(100));
                let readback: f32 = unsafe { get(dev, a, 0f32) }.unwrap_or(-1.0);
                let r2 = unsafe { set(dev, a, v) };
                format!("write {probe:.3} -> {r1:?}, read back {readback:.3}, restore -> {r2:?}")
            }
            _ => "not written".into(),
        };
        println!("   {name}: value {v:?}, settable {can}; {write}");
    }
}

fn main() {
    let dev = mh::get_default_device_id(false).expect("no default output device id");
    let pid = std::process::id() as i32;
    let name = mh::get_device_name(dev).unwrap_or_default();
    let r0 = nominal_rate(dev);
    println!("== macOS audio spike, cpal {}", option_env!("CPAL_LABEL").unwrap_or("(see Cargo.lock)"));
    println!("device: {name} (id {dev}), our pid {pid}");
    println!("transport: {:?}", mh::get_device_transport_type(dev).map(|t| String::from_utf8_lossy(&t.to_be_bytes()).to_string()));
    println!("nominal rate at start: {r0}");
    let rates: Vec<_> = mh::get_available_sample_rates(dev)
        .map(|v| v.iter().map(|r| r.mMinimum).collect())
        .unwrap_or_default();
    println!("available rates: {rates:?}");
    println!("physical format at start: {}", physical_format(dev));
    match mh::get_supported_physical_stream_formats(dev) {
        Ok(v) => {
            let mut seen: Vec<String> = v
                .iter()
                .map(|f| format!("{} bits {}", f.mFormat.mBitsPerChannel, if f.mFormat.mFormatFlags & 1 != 0 { "float" } else { "integer" }))
                .collect();
            seen.sort();
            seen.dedup();
            println!("supported physical formats: {seen:?}");
        }
        Err(e) => println!("supported physical formats: error {e:?}"),
    }
    let mix = addr(SUPPORTS_MIXING, SCOPE_GLOBAL, 0);
    println!("SupportsMixing present {} settable {} value {:?}", has(dev, mix), settable(dev, mix), unsafe { get(dev, mix, 0u32) });
    println!("hog pid at start: {}", hog_pid(dev));

    // Find the device by enumeration while it is still unhogged: cpal then drives it through a
    // HAL output unit pinned to this device id, not the DefaultOutput unit.
    let host = cpal::default_host();
    let want = host.default_output_device().and_then(|d| d.id().ok()).expect("default device id");
    let pinned = host
        .output_devices()
        .expect("enumerate")
        .find(|d| d.id().ok().as_ref() == Some(&want))
        .expect("default device not found by enumeration");
    println!("pinned device uid: {want:?}");

    println!("\n=== A. Without hog mode");
    play("A1a rate differs from device", 44100, cpal::SampleFormat::F32, dev, 1.0, None);
    play("A1b rate differs from device", 44100, cpal::SampleFormat::F32, dev, 1.0, Some(&pinned));
    play("A2a i16 stream", 44100, cpal::SampleFormat::I16, dev, 1.0, None);
    play("A2b i16 stream", 44100, cpal::SampleFormat::I16, dev, 1.0, Some(&pinned));
    let _ = mh::set_device_sample_rate(dev, r0);
    println!("   restored to {}", nominal_rate(dev));

    println!("\n=== B. Hog mode");
    let after_toggle = mh::toggle_hog_mode(dev);
    println!("toggle_hog_mode -> {after_toggle:?}; hog pid now {} (ours: {})", hog_pid(dev), hog_pid(dev) == pid);
    println!("system default output id while hogged: {:?} (ours {dev}); our id still answers: rate {}", mh::get_default_device_id(false), nominal_rate(dev));
    println!("cpal default_output_device().id() while hogged: {:?}", cpal::default_host().default_output_device().map(|d| d.id()));
    let afplay = std::process::Command::new("afplay")
        .args(["-t", "1", "/System/Library/Sounds/Ping.aiff"])
        .output();
    match afplay {
        Ok(o) => println!("afplay while hogged: exit {:?}, stderr {:?} (listen: was the Ping audible?)", o.status.code(), String::from_utf8_lossy(&o.stderr).trim()),
        Err(e) => println!("afplay could not run: {e}"),
    }
    println!("SupportsMixing while hogged: settable {} value {:?}", settable(dev, mix), unsafe { get(dev, mix, 0u32) });
    if settable(dev, mix) {
        let r = unsafe { set(dev, mix, 0u32) };
        println!("set SupportsMixing=0 -> {r:?}; value {:?}; physical format {}", unsafe { get(dev, mix, 0u32) }, physical_format(dev));
    }
    play("B1a hogged, rate differs from device", 44100, cpal::SampleFormat::F32, dev, 1.0, None);
    play("B1b hogged, rate differs from device", 44100, cpal::SampleFormat::F32, dev, 1.0, Some(&pinned));
    play("B2a hogged, i16", 44100, cpal::SampleFormat::I16, dev, 1.0, None);
    play("B2b hogged, i16", 44100, cpal::SampleFormat::I16, dev, 1.0, Some(&pinned));

    println!("\n-- B3 set nominal rate with coreaudio-rs first, then open cpal at the same rate");
    let target = if rates.contains(&96000.0) { 96000 } else { 48000 };
    println!("   set_device_sample_rate({target}) -> {:?}; rate now {}", mh::set_device_sample_rate(dev, target as f64), nominal_rate(dev));
    play("B3a cpal at the pre-set rate", target, cpal::SampleFormat::F32, dev, 1.0, None);
    play("B3b cpal at the pre-set rate", target, cpal::SampleFormat::F32, dev, 1.0, Some(&pinned));

    println!("\n-- B4 set nominal rate with coreaudio-rs, then open cpal at a different rate (does cpal override it?)");
    println!("   set_device_sample_rate(48000) -> {:?}; rate now {}", mh::set_device_sample_rate(dev, 48000.0), nominal_rate(dev));
    play("B4a cpal at 44100", 44100, cpal::SampleFormat::F32, dev, 1.0, None);
    let _ = mh::set_device_sample_rate(dev, 48000.0);
    play("B4b cpal at 44100", 44100, cpal::SampleFormat::F32, dev, 1.0, Some(&pinned));

    println!("\n-- B5 hardware volume while hogged");
    volume_report(dev);

    println!("\n=== C. Release");
    if settable(dev, mix) {
        let _ = unsafe { set(dev, mix, 1u32) };
    }
    let rel = mh::toggle_hog_mode(dev);
    println!("toggle_hog_mode -> {rel:?}; hog pid now {}", hog_pid(dev));
    println!("set_device_sample_rate({r0}) -> {:?}; rate now {}", mh::set_device_sample_rate(dev, r0), nominal_rate(dev));
    let o = std::process::Command::new("afplay").args(["-t", "1", "/System/Library/Sounds/Ping.aiff"]).output();
    println!("afplay after release: exit {:?}", o.map(|o| o.status.code()));
    println!("physical format at end: {}", physical_format(dev));
}
