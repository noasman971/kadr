//! Tauri's build step: reads `tauri.conf.json` and the capabilities, embeds the
//! Windows icon, and tells the code whether it is built for a phone (`mobile`).

fn main() {
    tauri_build::build();
}
