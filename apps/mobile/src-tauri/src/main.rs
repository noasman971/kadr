//! The `kadr-mobile` executable: the mobile app's interface in a window on the
//! computer, to compare with the phone and to work on the front end.

// No console window behind the app in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    kadr_mobile_lib::run();
}
