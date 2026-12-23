//! The threads that receive what Android's other programs answer.
//!
//! Recent phones' decoders and encoders answer through Android's *binder*, on threads
//! that every app is started with. A program run from `adb shell` (the tests on a
//! device, the measuring programs) has none: its codecs start, take the video, and
//! never give a picture. Starting them again in an app does nothing.
//!
//! The function is Android's own (`libbinder_ndk.so`), but not in the NDK's headers:
//! it is looked for by name, and left out where it is missing.
#![allow(unsafe_code)]

use std::ffi::{c_char, c_int, c_void};
use std::sync::Once;

/// `RTLD_NOW`: everything the library needs is loaded at once.
const LOAD_NOW: c_int = 2;

unsafe extern "C" {
    fn dlopen(file_name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// Makes sure those threads run, once per program.
pub(crate) fn receive_system_messages() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        // SAFETY: both names end with NUL. The function takes and returns nothing,
        // may be called again after the app's own start, and the library stays loaded.
        unsafe {
            let library = dlopen(c"libbinder_ndk.so".as_ptr(), LOAD_NOW);
            if library.is_null() {
                return;
            }
            let start = dlsym(library, c"ABinderProcess_startThreadPool".as_ptr());
            if !start.is_null() {
                std::mem::transmute::<*mut c_void, unsafe extern "C" fn()>(start)();
            }
        }
    });
}
