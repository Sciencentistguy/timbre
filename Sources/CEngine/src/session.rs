//! Replaces the audio on its way to an output device with a filtered copy.
//!
//! A process tap captures and mutes what other processes play to the device. A private aggregate device joins the tap to
//! the real device, so that one callback, on the device's own clock, receives the captured audio and plays the result.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

use objc2::AnyThread;
use objc2_core_audio::{
    AudioDeviceCreateIOProcID, AudioDeviceDestroyIOProcID, AudioDeviceIOProcID, AudioDeviceStart, AudioDeviceStop,
    AudioHardwareCreateAggregateDevice, AudioHardwareCreateProcessTap, AudioHardwareDestroyAggregateDevice,
    AudioHardwareDestroyProcessTap, AudioObjectID, AudioObjectPropertyAddress, AudioObjectSetPropertyData,
    CATapDescription, CATapMuteBehavior, kAudioAggregateDeviceIsPrivateKey, kAudioAggregateDeviceIsStackedKey,
    kAudioAggregateDeviceMainSubDeviceKey, kAudioAggregateDeviceNameKey, kAudioAggregateDeviceSubDeviceListKey,
    kAudioAggregateDeviceTapAutoStartKey, kAudioAggregateDeviceTapListKey, kAudioAggregateDeviceUIDKey,
    kAudioDevicePropertyIOProcStreamUsage, kAudioObjectPropertyElementMain, kAudioObjectPropertyScopeInput,
    kAudioSubDeviceUIDKey, kAudioSubTapDriftCompensationKey, kAudioSubTapUIDKey,
};
use objc2_core_audio_types::{AudioBuffer, AudioBufferList, AudioTimeStamp, kAudioFormatFlagIsFloat};
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType, Type};
use objc2_foundation::{NSArray, NSNumber, NSString};
use triple_buffer::Output;

use crate::hal::{self, Error, Result, Scope, check, key};
use crate::meter::Meter;
use crate::processor::Processor;
use crate::program::Program;

/// The aggregate device appears asynchronously.
const DEVICE_TIMEOUT: Duration = Duration::from_secs(3);

/// A session must be rebuilt when any of this changes.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub device: AudioObjectID,
    pub uid: String,
    pub sample_rate: f64,
    pub channels: usize,
    input_streams: usize,
}

impl Target {
    pub fn new(device: AudioObjectID) -> Result<Self> {
        let output = *hal::streams(device, Scope::Output)?.first().ok_or(Error::new("find the device's output", 0))?;
        Ok(Self {
            device,
            uid: hal::uid(device)?,
            sample_rate: hal::sample_rate(device)?,
            channels: hal::stream_format(output)?.mChannelsPerFrame as usize,
            input_streams: hal::streams(device, Scope::Input)?.len(),
        })
    }
}

struct Callback {
    processor: Processor,
    meter: Arc<Meter>,
    cycles: AtomicU64,
}

pub struct Session {
    pub target: Target,
    // Dropped in this order.
    io: Io,
    _aggregate: Aggregate,
    _tap: Tap,
}

impl Session {
    pub fn start(target: Target, programs: Output<Program>, meter: Arc<Meter>) -> Result<Self> {
        let tap = Tap::new(&target.uid)?;
        let aggregate = Aggregate::new(&target, &tap.uid)?;
        let processor = Processor::new(programs, target.sample_rate, target.channels);
        let io = Io::start(aggregate.0, target.input_streams, processor, meter)?;
        Ok(Self { target, io, _aggregate: aggregate, _tap: tap })
    }

    /// Increases for as long as Core Audio calls the audio callback.
    pub fn cycles(&self) -> u64 {
        unsafe { (*self.io.callback).cycles.load(Relaxed) }
    }
}

struct Tap {
    id: AudioObjectID,
    uid: String,
}

impl Tap {
    fn new(device_uid: &str) -> Result<Self> {
        // Without this exclusion, the output would feed back into the input.
        let own = hal::own_process().ok_or(Error::new("identify this app to Core Audio", 0))?;
        let mut id = 0;
        let uid = unsafe {
            // Tapping one device, rather than all audio, leaves what is played to other devices alone.
            let description = CATapDescription::initExcludingProcesses_andDeviceUID_withStream(
                CATapDescription::alloc(),
                &NSArray::from_retained_slice(&[NSNumber::new_u32(own)]),
                &NSString::from_str(device_uid),
                0,
            );
            description.setName(&NSString::from_str("Timbre"));
            description.setPrivate(true);
            // Audio plays normally whenever the session is not running, even if this process hangs or crashes.
            description.setMuteBehavior(CATapMuteBehavior::MutedWhenTapped);
            check("tap the system's audio", AudioHardwareCreateProcessTap(Some(&description), &mut id))?;
            description.UUID().UUIDString().to_string()
        };
        Ok(Self { id, uid })
    }
}

impl Drop for Tap {
    fn drop(&mut self) {
        unsafe { AudioHardwareDestroyProcessTap(self.id) };
    }
}

struct Aggregate(AudioObjectID);

impl Aggregate {
    fn new(target: &Target, tap_uid: &str) -> Result<Self> {
        let string = |text: &str| -> CFRetained<CFType> { CFString::from_str(text).into() };
        let boolean = |value: bool| -> CFRetained<CFType> { CFBoolean::new(value).retain().into() };
        let list = |item: CFRetained<CFType>| -> CFRetained<CFType> {
            let array: CFRetained<CFArray<CFType>> = CFArray::from_retained_objects(&[item]);
            unsafe { CFRetained::cast_unchecked(array) }
        };
        let device = dictionary(&[(key(kAudioSubDeviceUIDKey), string(&target.uid))]);
        let tap = dictionary(&[
            (key(kAudioSubTapUIDKey), string(tap_uid)),
            // The tap already runs on the device's clock, so there is no drift to resample away.
            (key(kAudioSubTapDriftCompensationKey), boolean(false)),
        ]);
        let description = dictionary(&[
            (key(kAudioAggregateDeviceNameKey), string("Timbre")),
            (key(kAudioAggregateDeviceUIDKey), string(&format!("dev.timbre.Timbre.{tap_uid}"))),
            (key(kAudioAggregateDeviceMainSubDeviceKey), string(&target.uid)),
            (key(kAudioAggregateDeviceIsPrivateKey), boolean(true)),
            (key(kAudioAggregateDeviceIsStackedKey), boolean(false)),
            (key(kAudioAggregateDeviceTapAutoStartKey), boolean(false)),
            (key(kAudioAggregateDeviceSubDeviceListKey), list(device)),
            (key(kAudioAggregateDeviceTapListKey), list(tap)),
        ]);
        let description: CFRetained<CFDictionary> = unsafe { CFRetained::cast_unchecked(description) };
        let mut id = 0;
        let status = unsafe { AudioHardwareCreateAggregateDevice(&description, NonNull::from(&mut id)) };
        check("create the audio device", status)?;
        let aggregate = Self(id);
        aggregate.wait_until_ready(target)?;
        Ok(aggregate)
    }

    fn wait_until_ready(&self, target: &Target) -> Result<()> {
        let deadline = Instant::now() + DEVICE_TIMEOUT;
        let count = |scope| hal::streams(self.0, scope).map_or(0, |streams| streams.len());
        while count(Scope::Input) <= target.input_streams || count(Scope::Output) == 0 {
            if Instant::now() > deadline {
                return Err(Error::new("prepare the audio device in time", 0));
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // The callback assumes 32-bit floating point, which Core Audio has always used for its virtual formats.
        for scope in [Scope::Input, Scope::Output] {
            for stream in hal::streams(self.0, scope)? {
                let format = hal::stream_format(stream)?;
                if format.mFormatFlags & kAudioFormatFlagIsFloat == 0 || format.mBitsPerChannel != 32 {
                    return Err(Error::new("use the device's audio format", 0));
                }
            }
        }
        Ok(())
    }
}

impl Drop for Aggregate {
    fn drop(&mut self) {
        unsafe { AudioHardwareDestroyAggregateDevice(self.0) };
    }
}

fn dictionary(entries: &[(CFRetained<CFString>, CFRetained<CFType>)]) -> CFRetained<CFType> {
    let keys: Vec<&CFString> = entries.iter().map(|(key, _)| &**key).collect();
    let values: Vec<&CFType> = entries.iter().map(|(_, value)| &**value).collect();
    unsafe { CFRetained::cast_unchecked(CFDictionary::from_slices(&keys, &values)) }
}

struct Io {
    device: AudioObjectID,
    id: AudioDeviceIOProcID,
    callback: *mut Callback,
}

// Core Audio's functions can be called from any thread, and `Callback` only shares atomics.
unsafe impl Send for Io {}

impl Io {
    fn start(device: AudioObjectID, input_streams: usize, processor: Processor, meter: Arc<Meter>) -> Result<Self> {
        let callback = Box::into_raw(Box::new(Callback { processor, meter, cycles: AtomicU64::new(0) }));
        let mut io = Self { device, id: None, callback };
        let status =
            unsafe { AudioDeviceCreateIOProcID(device, Some(render), callback.cast(), NonNull::from(&mut io.id)) };
        check("connect to the audio device", status)?;
        if input_streams > 0 {
            io.disable_inputs(input_streams)?;
        }
        check("start the audio device", unsafe { AudioDeviceStart(device, io.id) })?;
        Ok(io)
    }

    /// Turns off the device's own inputs, leaving only the tap, which comes last. Otherwise a headset's microphone would
    /// be switched on.
    fn disable_inputs(&self, input_streams: usize) -> Result<()> {
        #[repr(C)]
        struct StreamUsage {
            io_proc: AudioDeviceIOProcID,
            count: u32,
            is_on: [u32; 64],
        }
        let count = hal::streams(self.device, Scope::Input)?.len().min(64);
        let mut usage = StreamUsage { io_proc: self.id, count: count as u32, is_on: [0; 64] };
        usage.is_on[input_streams.min(count)..count].fill(1);
        let address = AudioObjectPropertyAddress {
            mSelector: kAudioDevicePropertyIOProcStreamUsage,
            mScope: kAudioObjectPropertyScopeInput,
            mElement: kAudioObjectPropertyElementMain,
        };
        let size = std::mem::offset_of!(StreamUsage, is_on) + count * size_of::<u32>();
        let status = unsafe {
            AudioObjectSetPropertyData(
                self.device,
                NonNull::from(&address),
                0,
                std::ptr::null(),
                size as u32,
                NonNull::from(&mut usage).cast(),
            )
        };
        check("turn off the device's microphone", status)
    }
}

impl Drop for Io {
    fn drop(&mut self) {
        unsafe {
            if self.id.is_some() {
                AudioDeviceStop(self.device, self.id);
                AudioDeviceDestroyIOProcID(self.device, self.id);
            }
            drop(Box::from_raw(self.callback));
        }
    }
}

unsafe extern "C-unwind" fn render(
    _device: AudioObjectID,
    _now: NonNull<AudioTimeStamp>,
    input: NonNull<AudioBufferList>,
    _input_time: NonNull<AudioTimeStamp>,
    output: NonNull<AudioBufferList>,
    _output_time: NonNull<AudioTimeStamp>,
    context: *mut c_void,
) -> i32 {
    let callback = context.cast::<Callback>();
    unsafe { (*callback).cycles.fetch_add(1, Relaxed) };
    // The tap's buffer comes after those of the device's inputs. Extra outputs stay silent.
    let (Some(input), Some(output)) = (unsafe { (buffers(input).last(), buffers(output).first()) }) else { return 0 };
    if input.mData.is_null() || output.mData.is_null() || input.mNumberChannels == 0 || output.mNumberChannels == 0 {
        return 0;
    }
    let (input_samples, output_samples) = unsafe {
        (
            std::slice::from_raw_parts(input.mData.cast::<f32>(), input.mDataByteSize as usize / size_of::<f32>()),
            std::slice::from_raw_parts_mut(
                output.mData.cast::<f32>(),
                output.mDataByteSize as usize / size_of::<f32>(),
            ),
        )
    };
    let (input_channels, output_channels) = (input.mNumberChannels as usize, output.mNumberChannels as usize);
    // Only this thread uses the processor. Other threads read the other fields.
    let (processor, meter) = unsafe { (&mut (*callback).processor, &(*callback).meter) };
    processor.process(input_samples, input_channels, output_samples, output_channels, meter);
    0
}

/// # Safety
/// The list must be valid for `'a`.
unsafe fn buffers<'a>(list: NonNull<AudioBufferList>) -> &'a [AudioBuffer] {
    unsafe {
        let first = (&raw const (*list.as_ptr()).mBuffers).cast::<AudioBuffer>();
        std::slice::from_raw_parts(first, (*list.as_ptr()).mNumberBuffers as usize)
    }
}
