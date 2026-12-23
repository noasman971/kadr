# Small scripts

| Script | What it does |
|---|---|
| `resign-apk.ps1 -Apk <file> [-PhoneApk <file>]` | Signs an APK built on another computer with this computer's debug key, and compares its signature with the phone's Kadr. Installs and uninstalls nothing. |
| `host-cargo.ps1 -Checkout <folder> -Target <build folder> -Command "test -p kadr-core"` | One cargo command with Kadr's environment (FFmpeg, CMake, `PATH`), even in a session opened before the tools were installed. |
| `android-lint.ps1 -Checkout <folder> -Target <build folder>` | Clippy on the Android code, whisper.cpp included. It names the desktop PC's NDK (27.1): on the laptop, change it to `30.0.16248370`. |
| `scan_private.py <checkout>` | What a push would publish that should stay private. Run it before every push. |
