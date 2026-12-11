//! Build script of kadr-speech: one workaround for building it for Android on a
//! Windows computer (decision record 0125).
//!
//! `whisper-rs-sys` asks the linker for Windows' `advapi32` library whenever the
//! computer building runs Windows, whatever the target. Android has no such
//! library, and every Android program linking whisper.cpp would fail with
//! "unable to find library -ladvapi32". An empty archive of that name, put where
//! the linker looks, answers the request and adds nothing to the program.
//!
//! The other differences of an Android build (the NDK's CMake toolchain, the
//! processor features, MSVC's `/utf-8` flag) are in `android/whisper.toolchain.cmake`.

use std::env;
use std::fs;
use std::path::PathBuf;

/// An `ar` archive with no member: what `libadvapi32.a` holds.
const EMPTY_ARCHIVE: &[u8] = b"!<arch>\n";

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    let building_for_android = env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "android");
    // `cfg!` in a build script describes the computer building, as in whisper-rs-sys.
    if !building_for_android || !cfg!(windows) {
        return;
    }
    let Some(output_folder) = env::var_os("OUT_DIR") else {
        panic!("cargo sets OUT_DIR for build scripts");
    };
    let folder = PathBuf::from(output_folder).join("android-stand-ins");
    if let Err(error) = fs::create_dir_all(&folder)
        .and_then(|()| fs::write(folder.join("libadvapi32.a"), EMPTY_ARCHIVE))
    {
        panic!(
            "could not write the empty advapi32 library in {}: {error}",
            folder.display()
        );
    }
    println!("cargo::rustc-link-search=native={}", folder.display());
}
