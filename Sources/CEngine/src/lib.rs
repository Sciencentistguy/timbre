//! A system-wide equaliser. `CEngine.h` documents the interface, which uses JSON for anything with structure.

mod engine;
mod filter;
mod hal;
mod meter;
mod permission;
mod preset;
mod processor;
mod program;
mod session;
mod settings;

use std::ffi::{CStr, CString, c_char, c_void};

use serde::Serialize;
use serde_json::json;

use engine::{Command, Engine};
use meter::Levels;
use program::Program;
use settings::Settings;

struct Context(*mut c_void);

// The header requires the callback to accept its context on any thread.
unsafe impl Send for Context {}

impl Context {
    fn get(&self) -> *mut c_void {
        self.0
    }
}

/// # Safety
/// `text` must be null or a valid C string.
unsafe fn string<'a>(text: *const c_char) -> Option<&'a str> {
    if text.is_null() { None } else { unsafe { CStr::from_ptr(text) }.to_str().ok() }
}

/// # Safety
/// `json` must be null or a valid C string.
unsafe fn settings(json: *const c_char) -> Option<Settings> {
    serde_json::from_str(unsafe { string(json) }?).ok()
}

fn give(text: impl Into<Vec<u8>>) -> *mut c_char {
    CString::new(text).unwrap_or_default().into_raw()
}

fn give_json(value: &impl Serialize) -> *mut c_char {
    give(serde_json::to_vec(value).unwrap_or_default())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreEngineCreate(
    device_uid: *const c_char,
    on_change: extern "C" fn(*mut c_void),
    context: *mut c_void,
) -> *mut Engine {
    let device_uid = unsafe { string(device_uid) }.map(str::to_owned);
    let context = Context(context);
    Box::into_raw(Box::new(Engine::new(device_uid, move || on_change(context.get()))))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreEngineDestroy(engine: *mut Engine) {
    drop(unsafe { Box::from_raw(engine) });
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreEngineSetEnabled(engine: &Engine, enabled: bool) {
    engine.send(Command::SetEnabled(enabled));
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreEngineCheck(engine: &Engine) {
    engine.send(Command::Check);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreEngineConfigure(
    engine: &Engine,
    device_uid: *const c_char,
    json: *const c_char,
) -> bool {
    let (Some(device_uid), Some(settings)) = (unsafe { (string(device_uid), settings(json)) }) else { return false };
    engine.send(Command::Configure { device_uid: device_uid.to_owned(), settings });
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreEngineCopyStatus(engine: &Engine) -> *mut c_char {
    give_json(&engine.status())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreEngineTakeLevels(engine: &Engine) -> Levels {
    engine.meter.take_levels()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreEngineReadSpectrum(
    engine: &Engine,
    sample_rate: f64,
    frequencies: *const f32,
    levels: *mut f32,
    count: usize,
) {
    let (frequencies, levels) =
        unsafe { (std::slice::from_raw_parts(frequencies, count), std::slice::from_raw_parts_mut(levels, count)) };
    engine.meter.spectrum(sample_rate, frequencies, levels);
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreCalculateResponse(
    json: *const c_char,
    channel: usize,
    sample_rate: f64,
    frequencies: *const f64,
    decibels: *mut f64,
    count: usize,
    headroom: *mut f64,
) -> bool {
    let Some(settings) = (unsafe { settings(json) }) else { return false };
    let program = Program::new(&settings, sample_rate, 2);
    let (frequencies, decibels) =
        unsafe { (std::slice::from_raw_parts(frequencies, count), std::slice::from_raw_parts_mut(decibels, count)) };
    for (frequency, decibels) in frequencies.iter().zip(decibels) {
        *decibels = program.response_decibels(channel, *frequency, sample_rate);
    }
    unsafe { *headroom = program.headroom };
    true
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreImportPreset(text: *const c_char) -> *mut c_char {
    match unsafe { string(text) }.ok_or("This is not a text file.".into()).and_then(preset::import) {
        Ok(import) => give_json(&import),
        Err(error) => give_json(&json!({ "error": error })),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreExportPreset(json: *const c_char) -> *mut c_char {
    unsafe { settings(json) }.map_or(std::ptr::null_mut(), |settings| give(preset::export_easy_effects(&settings)))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn TimbreStringFree(text: *mut c_char) {
    if !text.is_null() {
        drop(unsafe { CString::from_raw(text) });
    }
}
