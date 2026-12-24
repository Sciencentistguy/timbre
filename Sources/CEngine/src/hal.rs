//! Safe access to the properties of Core Audio objects.

use std::ffi::{CStr, c_void};
use std::fmt;
use std::mem::MaybeUninit;
use std::ptr::{NonNull, null};

use objc2_core_audio::{
    AudioObjectAddPropertyListener, AudioObjectGetPropertyData, AudioObjectGetPropertyDataSize, AudioObjectID,
    AudioObjectPropertyAddress, AudioObjectRemovePropertyListener, kAudioDevicePropertyDeviceUID,
    kAudioDevicePropertyNominalSampleRate, kAudioDevicePropertyStreams, kAudioHardwarePropertyDefaultOutputDevice,
    kAudioHardwarePropertyProcessObjectList, kAudioHardwarePropertyTranslatePIDToProcessObject,
    kAudioHardwarePropertyTranslateUIDToDevice, kAudioObjectPropertyElementMain, kAudioObjectPropertyName,
    kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyScopeInput, kAudioObjectPropertyScopeOutput,
    kAudioObjectSystemObject, kAudioProcessPropertyDevices, kAudioProcessPropertyIsRunningOutput,
    kAudioStreamPropertyVirtualFormat,
};
use objc2_core_audio_types::AudioStreamBasicDescription;
use objc2_core_foundation::{CFRetained, CFString};

pub const SYSTEM: AudioObjectID = kAudioObjectSystemObject as AudioObjectID;

#[derive(Clone, Debug, PartialEq)]
pub struct Error {
    action: &'static str,
    status: i32,
}

impl Error {
    pub fn new(action: &'static str, status: i32) -> Self {
        Self { action, status }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
        write!(formatter, "Could not {}", self.action)?;
        if self.status == 0 {
            return write!(formatter, ".");
        }
        write!(formatter, ": error ")?;
        let code = self.status.to_be_bytes();
        if code.iter().all(u8::is_ascii_graphic) {
            write!(formatter, "“{}”.", code.escape_ascii())
        } else {
            write!(formatter, "{}.", self.status)
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn check(action: &'static str, status: i32) -> Result<()> {
    if status == 0 { Ok(()) } else { Err(Error { action, status }) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Global,
    Input,
    Output,
}

fn address(selector: u32, scope: Scope) -> AudioObjectPropertyAddress {
    AudioObjectPropertyAddress {
        mSelector: selector,
        mScope: match scope {
            Scope::Global => kAudioObjectPropertyScopeGlobal,
            Scope::Input => kAudioObjectPropertyScopeInput,
            Scope::Output => kAudioObjectPropertyScopeOutput,
        },
        mElement: kAudioObjectPropertyElementMain,
    }
}

/// # Safety
/// `T` must be the property's type, and `Q` its qualifier's.
unsafe fn read<T, Q>(object: AudioObjectID, selector: u32, qualifier: Option<&Q>) -> Result<T> {
    let address = address(selector, Scope::Global);
    let mut size = size_of::<T>() as u32;
    let mut value = MaybeUninit::<T>::uninit();
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            qualifier.map_or(0, |_| size_of::<Q>() as u32),
            qualifier.map_or(null(), |qualifier| std::ptr::from_ref(qualifier).cast()),
            NonNull::from(&mut size),
            NonNull::from(&mut value).cast(),
        )
    };
    check("read an audio property", status)?;
    if size as usize != size_of::<T>() {
        return Err(Error { action: "read all of an audio property", status: size as i32 });
    }
    Ok(unsafe { value.assume_init() })
}

fn read_objects(object: AudioObjectID, selector: u32, scope: Scope) -> Result<Vec<AudioObjectID>> {
    let address = address(selector, scope);
    let mut size = 0u32;
    let status =
        unsafe { AudioObjectGetPropertyDataSize(object, NonNull::from(&address), 0, null(), NonNull::from(&mut size)) };
    check("measure an audio property", status)?;
    let mut objects = vec![0; size as usize / size_of::<AudioObjectID>()];
    if objects.is_empty() {
        return Ok(objects);
    }
    let status = unsafe {
        AudioObjectGetPropertyData(
            object,
            NonNull::from(&address),
            0,
            null(),
            NonNull::from(&mut size),
            NonNull::from(objects.as_mut_slice()).cast(),
        )
    };
    check("read an audio property", status)?;
    // The list can shrink between the two calls.
    objects.truncate(size as usize / size_of::<AudioObjectID>());
    Ok(objects)
}

fn read_string(object: AudioObjectID, selector: u32) -> Result<String> {
    let string: Option<NonNull<CFString>> = unsafe { read(object, selector, None::<&()>) }?;
    // The caller owns strings that properties return.
    let string = string.map(|string| unsafe { CFRetained::from_raw(string) });
    Ok(string.map(|string| string.to_string()).unwrap_or_default())
}

/// `None` stands for the “unknown” object.
fn known(object: Result<AudioObjectID>) -> Option<AudioObjectID> {
    object.ok().filter(|object| *object != 0)
}

pub fn default_output() -> Option<AudioObjectID> {
    known(unsafe { read(SYSTEM, kAudioHardwarePropertyDefaultOutputDevice, None::<&()>) })
}

pub fn device_with_uid(uid: &str) -> Option<AudioObjectID> {
    let uid = CFString::from_str(uid);
    let qualifier = CFRetained::as_ptr(&uid);
    known(unsafe { read(SYSTEM, kAudioHardwarePropertyTranslateUIDToDevice, Some(&qualifier)) })
}

pub fn own_process() -> Option<AudioObjectID> {
    let pid = std::process::id() as libc::pid_t;
    known(unsafe { read(SYSTEM, kAudioHardwarePropertyTranslatePIDToProcessObject, Some(&pid)) })
}

pub fn name(object: AudioObjectID) -> Result<String> {
    read_string(object, kAudioObjectPropertyName)
}

pub fn uid(device: AudioObjectID) -> Result<String> {
    read_string(device, kAudioDevicePropertyDeviceUID)
}

pub fn sample_rate(device: AudioObjectID) -> Result<f64> {
    unsafe { read(device, kAudioDevicePropertyNominalSampleRate, None::<&()>) }
}

pub fn streams(device: AudioObjectID, scope: Scope) -> Result<Vec<AudioObjectID>> {
    read_objects(device, kAudioDevicePropertyStreams, scope)
}

pub fn stream_format(stream: AudioObjectID) -> Result<AudioStreamBasicDescription> {
    unsafe { read(stream, kAudioStreamPropertyVirtualFormat, None::<&()>) }
}

/// Whether a process other than this one is playing to the device.
pub fn is_used_by_others(device: AudioObjectID) -> bool {
    let own = own_process();
    let processes = read_objects(SYSTEM, kAudioHardwarePropertyProcessObjectList, Scope::Global).unwrap_or_default();
    processes.into_iter().filter(|process| Some(*process) != own).any(|process| {
        let is_running: u32 =
            unsafe { read(process, kAudioProcessPropertyIsRunningOutput, None::<&()>) }.unwrap_or_default();
        is_running != 0
            && read_objects(process, kAudioProcessPropertyDevices, Scope::Output)
                .is_ok_and(|devices| devices.contains(&device))
    })
}

pub type Notify = Box<dyn Fn() + Send + Sync>;

/// Calls a function on one of Core Audio's threads whenever a property changes, until dropped.
pub struct Listener {
    object: AudioObjectID,
    address: AudioObjectPropertyAddress,
    notify: &'static Notify,
}

unsafe extern "C-unwind" fn property_changed(
    _object: AudioObjectID,
    _count: u32,
    _addresses: NonNull<AudioObjectPropertyAddress>,
    context: *mut c_void,
) -> i32 {
    let notify = unsafe { &*context.cast::<Notify>() };
    notify();
    0
}

impl Listener {
    /// `notify` is `'static` because a notification can still be on its way when the listener is dropped.
    pub fn new(object: AudioObjectID, selector: u32, notify: &'static Notify) -> Self {
        let address = address(selector, Scope::Global);
        let listener = Self { object, address, notify };
        // This only fails if the object has just disappeared, which other listeners report.
        unsafe {
            AudioObjectAddPropertyListener(object, NonNull::from(&address), Some(property_changed), listener.context())
        };
        listener
    }

    fn context(&self) -> *mut c_void {
        std::ptr::from_ref(self.notify).cast_mut().cast()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        unsafe {
            AudioObjectRemovePropertyListener(
                self.object,
                NonNull::from(&self.address),
                Some(property_changed),
                self.context(),
            )
        };
    }
}

pub fn key(key: &CStr) -> CFRetained<CFString> {
    CFString::from_str(key.to_str().expect("Core Audio's keys are ASCII"))
}
