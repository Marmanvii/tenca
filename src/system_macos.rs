//! macOS system audio through a CoreAudio process tap, mixed down to mono.

use super::{Capture, Permission, SampleSink, AUDIO_RATE};
use crate::tr;
use anyhow::{anyhow, Result};
use core_foundation::array::CFArray;
use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use coreaudio::{
    AudioBuffer, AudioObject, Device, IOProc, Scope, System, Tap, DEVICE_NOMINAL_SAMPLE_RATE,
    DEVICE_UID, PROCESS_PID, TAP_UID,
};
use objc2::rc::Retained;
use objc2::AllocAnyThread;
use objc2_core_audio::{
    AudioHardwareCreateAggregateDevice, AudioHardwareCreateProcessTap,
    AudioHardwareDestroyAggregateDevice, AudioHardwareDestroyProcessTap, AudioObjectID,
    CATapDescription, CATapMuteBehavior, kAudioAggregateDeviceIsPrivateKey,
    kAudioAggregateDeviceIsStackedKey, kAudioAggregateDeviceMainSubDeviceKey,
    kAudioAggregateDeviceNameKey, kAudioAggregateDeviceSubDeviceListKey,
    kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey,
    kAudioAggregateDeviceUIDKey, kAudioSubDeviceUIDKey, kAudioSubTapDriftCompensationKey,
    kAudioSubTapUIDKey,
};
use objc2_foundation::{NSArray, NSNumber, NSString};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

/// The running tap. Dropping it stops the IO proc, then removes the aggregate
/// device and the tap in that order.
pub struct Stream {
    tap_id: AudioObjectID,
    aggregate_id: AudioObjectID,
    proc: Option<IOProc>,
    pub rate: u32,
    output_uid: String,
    output_rate: u32,
}

impl Stream {
    pub fn stop(mut self) {
        self.teardown();
    }

    /// True when the default output device or its nominal sample rate moved
    /// away from what this aggregate is attached to.
    pub fn is_stale(&mut self) -> bool {
        match current_output_signature() {
            Ok((uid, rate)) => uid != self.output_uid || rate != self.output_rate,
            Err(_) => true,
        }
    }

    fn teardown(&mut self) {
        self.proc.take();
        if self.aggregate_id != 0 {
            unsafe {
                AudioHardwareDestroyAggregateDevice(self.aggregate_id);
            }
            self.aggregate_id = 0;
        }
        if self.tap_id != 0 {
            unsafe {
                AudioHardwareDestroyProcessTap(self.tap_id);
            }
            self.tap_id = 0;
        }
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.teardown();
    }
}

type PreflightFn = unsafe extern "C" fn(*const c_void, *const c_void) -> i32;

extern "C" {
    fn dlopen(path: *const c_char, mode: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

fn preflight_symbol() -> Option<PreflightFn> {
    static FN: OnceLock<Option<PreflightFn>> = OnceLock::new();
    *FN.get_or_init(|| unsafe {
        let path = CString::new(
            "/System/Library/PrivateFrameworks/TCC.framework/Versions/A/TCC",
        )
        .ok()?;
        let handle = dlopen(path.as_ptr(), 2);
        if handle.is_null() {
            return None;
        }
        let symbol = CString::new("TCCAccessPreflight").ok()?;
        let pointer = dlsym(handle, symbol.as_ptr());
        if pointer.is_null() {
            return None;
        }
        Some(std::mem::transmute::<*mut c_void, PreflightFn>(pointer))
    })
}

fn tcc_preflight(service: &str) -> Permission {
    let Some(preflight) = preflight_symbol() else {
        return Permission::Unknown;
    };
    let service = CFString::new(service);
    let result = unsafe { preflight(service.as_concrete_TypeRef().cast(), std::ptr::null()) };
    match result {
        0 => Permission::Authorized,
        1 => Permission::Denied,
        _ => Permission::Unknown,
    }
}

/// Whether macOS lets this app record system audio. Without a public API, this
/// reads the same private TCC preflight AudioCap and other tap recorders use.
pub fn permission() -> Permission {
    tcc_preflight("kTCCServiceAudioCapture")
}

pub fn microphone_permission() -> Permission {
    tcc_preflight("kTCCServiceMicrophone")
}

fn key(constant: &CStr) -> CFString {
    CFString::new(&constant.to_string_lossy())
}

fn create_tap() -> Result<(AudioObjectID, String)> {
    let system = AudioObject::<System>::default();
    let own_pid = std::process::id() as i32;
    let mut excluded: Vec<Retained<NSNumber>> = Vec::new();
    if let Ok(processes) = system.processes() {
        for process in processes {
            if process.get_property(PROCESS_PID).ok() == Some(own_pid) {
                excluded.push(NSNumber::new_u32(process.id()));
            }
        }
    }
    let exclude = NSArray::from_retained_slice(&excluded);
    let description = unsafe {
        CATapDescription::initStereoGlobalTapButExcludeProcesses(
            CATapDescription::alloc(),
            &exclude,
        )
    };
    unsafe {
        description.setName(&NSString::from_str("Tenca System Audio"));
        description.setPrivate(true);
        description.setMuteBehavior(CATapMuteBehavior::Unmuted);
    }

    let mut tap_id: AudioObjectID = 0;
    let status = unsafe { AudioHardwareCreateProcessTap(Some(&description), &mut tap_id) };
    if status != 0 {
        return Err(anyhow!(
            "{}",
            tr!(
                "System audio is blocked: macOS couldn't create the audio tap (OSStatus {status}). Check System Audio Recording permission.",
                status = status
            )
        ));
    }
    let tap = AudioObject::<Tap>::from(tap_id);
    match tap.get_property(TAP_UID) {
        Ok(uid) => Ok((tap_id, uid)),
        Err(err) => {
            unsafe {
                AudioHardwareDestroyProcessTap(tap_id);
            }
            Err(anyhow!(
                "{}",
                tr!(
                    "System audio is blocked: macOS couldn't read the audio tap ({error}).",
                    error = err
                )
            ))
        }
    }
}

fn create_aggregate(tap_uid: &str, output_uid: &str) -> Result<AudioObjectID> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let uid = format!(
        "dev.marmanvii.tenca.tap.{}.{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let tap = CFDictionary::from_CFType_pairs(&[
        (
            key(kAudioSubTapUIDKey),
            CFString::new(tap_uid).as_CFType(),
        ),
        (
            key(kAudioSubTapDriftCompensationKey),
            CFBoolean::true_value().as_CFType(),
        ),
    ]);
    let taps = CFArray::from_CFTypes(&[tap]);
    let sub_device = CFDictionary::from_CFType_pairs(&[(
        key(kAudioSubDeviceUIDKey),
        CFString::new(output_uid).as_CFType(),
    )]);
    let sub_devices = CFArray::from_CFTypes(&[sub_device]);
    let description = CFDictionary::from_CFType_pairs(&[
        (
            key(kAudioAggregateDeviceNameKey),
            CFString::new("Tenca Tap").as_CFType(),
        ),
        (
            key(kAudioAggregateDeviceUIDKey),
            CFString::new(&uid).as_CFType(),
        ),
        (
            key(kAudioAggregateDeviceMainSubDeviceKey),
            CFString::new(output_uid).as_CFType(),
        ),
        (
            key(kAudioAggregateDeviceIsPrivateKey),
            CFBoolean::true_value().as_CFType(),
        ),
        (
            key(kAudioAggregateDeviceIsStackedKey),
            CFBoolean::false_value().as_CFType(),
        ),
        (
            key(kAudioAggregateDeviceTapAutoStartKey),
            CFBoolean::false_value().as_CFType(),
        ),
        (
            key(kAudioAggregateDeviceSubDeviceListKey),
            sub_devices.as_CFType(),
        ),
        (key(kAudioAggregateDeviceTapListKey), taps.as_CFType()),
    ]);

    let mut aggregate_id: AudioObjectID = 0;
    let status = unsafe {
        AudioHardwareCreateAggregateDevice(
            &*description.as_concrete_TypeRef().cast(),
            (&mut aggregate_id).into(),
        )
    };
    if status != 0 {
        return Err(anyhow!(
            "{}",
            tr!(
                "System audio is blocked: macOS couldn't create the audio mix (OSStatus {status}).",
                status = status
            )
        ));
    }
    Ok(aggregate_id)
}

fn mix_callback(sink: SampleSink) -> impl FnMut(&mut [AudioBuffer]) + Send + 'static {
    let mut scratch: Vec<f32> = Vec::with_capacity(4096);
    move |buffers: &mut [AudioBuffer]| {
        if buffers.is_empty() {
            return;
        }
        let total_channels: usize = buffers
            .iter()
            .map(|buffer| buffer.get_channels().max(1) as usize)
            .sum();
        let frames = buffers
            .iter()
            .map(|buffer| buffer.data.len() / buffer.get_channels().max(1) as usize)
            .min()
            .unwrap_or(0);
        if total_channels == 0 {
            return;
        }
        let mut start = 0;
        while start < frames {
            let take = (frames - start).min(4096);
            scratch.clear();
            for frame in 0..take {
                let mut sum = 0.0f32;
                for buffer in buffers.iter() {
                    let channels = buffer.get_channels().max(1) as usize;
                    let base = (start + frame) * channels;
                    for channel in 0..channels {
                        if let Some(sample) = buffer.data.get(base + channel) {
                            sum += *sample;
                        }
                    }
                }
                scratch.push(sum / total_channels as f32);
            }
            sink.extend(&scratch);
            start += take;
        }
    }
}

fn current_output_signature() -> Result<(String, u32)> {
    let system = AudioObject::<System>::default();
    let output = system
        .current_device(Scope::Output)
        .map_err(|err| {
            anyhow!(
                "{}",
                tr!(
                    "System audio isn't available: no default output device was found ({error}).",
                    error = err
                )
            )
        })?;
    let uid: String = output
        .get_property(DEVICE_UID)
        .map_err(|err| {
            anyhow!(
                "{}",
                tr!(
                    "System audio isn't available: the output device couldn't be read ({error}).",
                    error = err
                )
            )
        })?;
    let rate = output
        .get_property(DEVICE_NOMINAL_SAMPLE_RATE)
        .ok()
        .filter(|rate| rate.is_finite() && *rate > 0.0)
        .map(|rate| rate.round() as u32)
        .unwrap_or(AUDIO_RATE);
    Ok((uid, rate))
}

pub fn start(sink: SampleSink) -> Result<Stream> {
    let (output_uid, output_rate) = current_output_signature()?;

    let (tap_id, tap_uid) = create_tap()?;
    let aggregate_id = match create_aggregate(&tap_uid, &output_uid) {
        Ok(id) => id,
        Err(err) => {
            unsafe {
                AudioHardwareDestroyProcessTap(tap_id);
            }
            return Err(err);
        }
    };

    let cleanup = |tap: AudioObjectID, aggregate: AudioObjectID| unsafe {
        AudioHardwareDestroyAggregateDevice(aggregate);
        AudioHardwareDestroyProcessTap(tap);
    };

    let device = AudioObject::<Device>::from(aggregate_id);
    let rate = device
        .get_property(DEVICE_NOMINAL_SAMPLE_RATE)
        .ok()
        .filter(|rate| rate.is_finite() && *rate > 0.0)
        .map(|rate| rate.round() as u32)
        .unwrap_or(AUDIO_RATE);

    let mut proc = match device.add_io_proc(Scope::Input, mix_callback(sink)) {
        Ok(proc) => proc,
        Err(err) => {
            cleanup(tap_id, aggregate_id);
            return Err(anyhow!(
                "{}",
                tr!(
                    "System audio is blocked: macOS couldn't listen to system audio ({error}).",
                    error = err
                )
            ));
        }
    };
    if let Err(err) = proc.play() {
        drop(proc);
        cleanup(tap_id, aggregate_id);
        return Err(anyhow!(
            "{}",
            tr!(
                "System audio is blocked: macOS couldn't start system audio capture ({error}).",
                error = err
            )
        ));
    }

    Ok(Stream {
        tap_id,
        aggregate_id,
        proc: Some(proc),
        rate,
        output_uid,
        output_rate,
    })
}

/// Starts a short capture to learn whether system audio is allowed and flowing.
pub fn probe() -> Result<()> {
    if permission() == Permission::Denied {
        return Err(anyhow!(
            "{}",
            tr!("System Audio Recording is off for Tenca.")
        ));
    }
    let sink = SampleSink::new();
    let stream = start(sink.clone())?;
    let timeout = if permission() == Permission::Authorized {
        3_000
    } else {
        30_000
    };
    let mut waited = 0;
    let mut heard = false;
    while waited < timeout {
        std::thread::sleep(Duration::from_millis(100));
        waited += 100;
        if !sink.take().is_empty() {
            heard = true;
            break;
        }
    }
    stream.stop();
    if permission() == Permission::Denied {
        return Err(anyhow!(
            "{}",
            tr!("System Audio Recording is off for Tenca.")
        ));
    }
    if !heard {
        return Err(anyhow!(
            "{}",
            tr!("Allow Tenca to record system audio in the permission prompt, then press Start again.")
        ));
    }
    Ok(())
}

pub fn record(seconds: f32) -> Result<Capture> {
    let sink = SampleSink::new();
    let stream = start(sink.clone())?;
    let rate = stream.rate;
    std::thread::sleep(Duration::from_secs_f32(seconds));
    stream.stop();
    let samples = sink.take();
    Ok(Capture { samples, rate })
}
