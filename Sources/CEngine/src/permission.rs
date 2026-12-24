//! macOS lets an app without permission create taps, but gives it silence. There is no public way to tell, and a tap also
//! mutes the original audio, so ask the private framework behind the permission before tapping anything.

use std::ffi::{CStr, c_void};
use std::sync::OnceLock;

use block2::{Block, RcBlock};
use objc2_core_foundation::CFString;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    Granted,
    Denied,
    NotDetermined,
}

type Preflight = unsafe extern "C" fn(service: &CFString, options: *const c_void) -> i32;
type Request = unsafe extern "C" fn(service: &CFString, options: *const c_void, completion: &Block<dyn Fn(u8)>);

struct Framework {
    preflight: Preflight,
    request: Request,
}

fn framework() -> Option<&'static Framework> {
    static FRAMEWORK: OnceLock<Option<Framework>> = OnceLock::new();
    let load = || unsafe {
        let path = c"/System/Library/PrivateFrameworks/TCC.framework/TCC";
        let library = libc::dlopen(path.as_ptr(), libc::RTLD_LAZY);
        if library.is_null() {
            return None;
        }
        let symbol = |name: &CStr| Some(libc::dlsym(library, name.as_ptr())).filter(|symbol| !symbol.is_null());
        Some(Framework {
            preflight: std::mem::transmute::<*mut c_void, Preflight>(symbol(c"TCCAccessPreflight")?),
            request: std::mem::transmute::<*mut c_void, Request>(symbol(c"TCCAccessRequest")?),
        })
    };
    FRAMEWORK.get_or_init(load).as_ref()
}

fn service() -> objc2_core_foundation::CFRetained<CFString> {
    CFString::from_static_str("kTCCServiceAudioCapture")
}

/// Assumes that permission was granted if macOS no longer has the private interface.
pub fn status() -> Permission {
    let Some(framework) = framework() else { return Permission::Granted };
    match unsafe { (framework.preflight)(&service(), std::ptr::null()) } {
        0 => Permission::Granted,
        1 => Permission::Denied,
        _ => Permission::NotDetermined,
    }
}

/// Shows the system's prompt, then calls `completion` on another thread.
pub fn request(completion: impl Fn() + 'static) {
    let Some(framework) = framework() else { return };
    let completion = RcBlock::new(move |_granted: u8| completion());
    unsafe { (framework.request)(&service(), std::ptr::null(), &completion) };
}
