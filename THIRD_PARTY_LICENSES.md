# Third-party licenses

Every third-party component Kadr uses, ships or downloads is listed here with its
license. Kadr is released under GPL-3.0-or-later, so every component must be
compatible with it and redistributable, including for commercial use by Kadr's users.

**Rule:** a pull request that adds a dependency adds its line here. To list the
dependencies and their licenses:

```powershell
cargo tree -e normal,build --prefix none
```

## Rust crates built into Kadr

Used by `kadr-core`, directly or through another crate. Crates marked *(build)* only
run while compiling (procedural macros) and are not part of the program.

| Crate | Role | License |
|---|---|---|
| `serde` (+ `serde_core`) | Serialization framework | MIT OR Apache-2.0 |
| `serde_derive` *(build)* | Generates serialization code | MIT OR Apache-2.0 |
| `serde_json` | Reads and writes the `.kadr` JSON file | MIT OR Apache-2.0 |
| `itoa`, `zmij` | Fast number formatting for `serde_json` | MIT OR Apache-2.0 / MIT |
| `memchr` | Fast byte search for `serde_json` | Unlicense OR MIT |
| `num-bigint`, `num-integer`, `num-traits` | Exact integrals of speed curves | MIT OR Apache-2.0 |
| `thiserror` | Error type definitions | MIT OR Apache-2.0 |
| `thiserror-impl` *(build)* | Generates error code | MIT OR Apache-2.0 |
| `proc-macro2`, `quote`, `syn` *(build)* | Procedural macro support | MIT OR Apache-2.0 |
| `unicode-ident` *(build)* | Identifier rules for `syn` | (MIT OR Apache-2.0) AND Unicode-3.0 |
| `ffmpeg-next`, `ffmpeg-sys-next` | Rust bindings to FFmpeg | WTFPL |
| `bindgen`, `clang-sys` and their dependencies *(build)* | Generate the FFmpeg bindings | BSD-3-Clause / Apache-2.0 and MIT |
| `image` | RGBA picture buffers; only its JPEG codec is enabled (for `kadr-tools`) | MIT OR Apache-2.0 |
| `rayon` (+ `crossbeam-*`, `either`) | Parallel rendering | MIT OR Apache-2.0 |
| `clap` and its dependencies | Command-line arguments of `kadr-cli` | MIT OR Apache-2.0 |
| `ctrlc` | Clean cancellation with Ctrl+C in `kadr-cli` | MIT OR Apache-2.0 |
| `wgpu`, `naga` and their dependencies (`ash`, `glow`, `gpu-allocator`, `half`…) | GPU rendering | MIT OR Apache-2.0 (some also Zlib, BSD, ISC, Apache-2.0 only) |
| `pollster` | Waiting for GPU operations | MIT OR Apache-2.0 |
| `rustfft` (+ `num-complex`, `num-traits`, `num-integer`, `primal-check`, `strength_reduce`, `transpose`) | Fourier transforms of the region tracker | MIT OR Apache-2.0 |
| `cosmic-text` and its dependencies (`swash`, `harfrust`, `skrifa`, `fontdb`, `ttf-parser`, `unicode-*`…) | Text layout and rasterisation | MIT OR Apache-2.0 / MIT / Apache-2.0 / Zlib; `self_cell` is used under Apache-2.0 |
| `tauri`, `tauri-build`, `tauri-plugin-dialog`, `tauri-plugin-opener` and their dependencies (`wry`, `tao`, `webview2-com`, `windows`, `gtk`/`webkit2gtk` on Linux, `objc2` on macOS, `jni`, `ndk-context` and `android_system_properties` on Android, `tokio`, `serde_with`…) | The desktop and mobile apps' window, webview, commands and file dialogs | MIT OR Apache-2.0 (a few dependencies MIT, Apache-2.0, BSD-3-Clause, Zlib or Unicode-3.0) |
| `rmcp` and its dependencies (`tokio`, `tokio-util`, `futures`, `pin-project-lite`, `uuid`, `chrono`, `pastey`…) | The MCP server (`kadr-mcp`) | Apache-2.0 (`rmcp`) / MIT / MIT OR Apache-2.0 |
| `schemars` (+ `schemars_derive` *(build)*, `dyn-clone`, `ref-cast`) | JSON schemas of the tool parameters | MIT / MIT OR Apache-2.0 |
| `tracing`, `tracing-subscriber` and their dependencies (`sharded-slab`, `thread_local`, `matchers`, `regex-automata`…) | Logs of `kadr-mcp`, on stderr | MIT / MIT OR Apache-2.0 |
| `base64` | Pictures sent to Claude inside MCP messages | MIT OR Apache-2.0 |
| `dunce` | Canonical paths without the Windows `\\?\` prefix, for allowed-folder checks | CC0-1.0 OR MIT-0 OR Apache-2.0 |
| `zune-jpeg`, `zune-core` | JPEG encoding of the pictures sent to Claude (`image` with its `jpeg` feature) | MIT OR Apache-2.0 OR Zlib |
| `ndk`, `ndk-sys` (+ `jni-sys`, `log`, `num_enum`, `num_enum_derive` *(build)*, `proc-macro-crate` and `toml_*` *(build)*, `winnow` *(build)*) | Android's media API (`MediaCodec`, `MediaExtractor`, `MediaMuxer`): the MediaCodec backend, Android builds only | MIT OR Apache-2.0 (`num_enum`: BSD-3-Clause OR MIT OR Apache-2.0; `winnow`: MIT) |
| `png` (+ `fdeflate`, `flate2`, `crc32fast`, `miniz_oxide`, `adler2`, `simd-adler32`) | PNG pictures on Android (`image` with its `png` feature, MediaCodec backend) | MIT OR Apache-2.0 (`miniz_oxide`: MIT OR Zlib OR Apache-2.0; `adler2`: 0BSD OR MIT OR Apache-2.0; `simd-adler32`: MIT) |
| `image-webp` (+ `quick-error`, `byteorder-lite`) | WebP pictures on Android (`image` with its `webp` feature) | MIT OR Apache-2.0 (`byteorder-lite`: Unlicense OR MIT) |
| `moxcms` (+ `pxfm`) | Colour profiles of pictures decoded by `image` | BSD-3-Clause OR Apache-2.0 |

## Rust crates used only by tests (not shipped)

| Crate | Role | License |
|---|---|---|
| `insta` | Snapshot tests of the project file | Apache-2.0 |
| `tempfile` | Temporary folders in tests | MIT OR Apache-2.0 |
| `criterion` and its dependencies | Benchmarks | Apache-2.0 OR MIT |
| `similar`, `console`, `tempfile` and their dependencies | Used by `insta` | Apache-2.0 / MIT / MIT OR Apache-2.0 |

## Front-end packages built into the desktop app

Bundled into `apps/desktop/dist/` and shipped with the app. Exact versions are pinned
in `apps/desktop/package-lock.json`; to list licenses: `npx license-checker --production`
in `apps/desktop/`.

| Package | Role | License |
|---|---|---|
| `svelte` | Interface components (compiled into the app) | MIT |
| `@tauri-apps/api`, `@tauri-apps/plugin-dialog` | Calls to the Rust back end and file dialogs | MIT OR Apache-2.0 |
| `@fontsource-variable/inter` | The Inter font for the interface | SIL Open Font License 1.1 (font), MIT (package) |
| Lucide icons (shapes copied into `apps/desktop/src/lib/ui/icons.ts`) | Interface icons | ISC |

The mobile app (`apps/mobile`) bundles `svelte` and `@tauri-apps/api` the same way
(pinned in `apps/mobile/package-lock.json`, same versions), and the desktop app's
icons, colour tokens and WebGL preview code, which are Kadr's own.

## Android libraries built into the mobile app

Packed into the APK by Gradle (`apps/mobile/src-tauri/gen/android/app/build.gradle.kts`,
and Tauri's own Android library in the `tauri` crate, `mobile/android`). To list
them: `./gradlew :app:dependencies --configuration universalReleaseRuntimeClasspath`
in `apps/mobile/src-tauri/gen/android`.

| Library | Role | License |
|---|---|---|
| Tauri's Android library (`app.tauri`) and wry's Kotlin classes (generated into the project) | The activity, web view and IPC of a Tauri app | MIT OR Apache-2.0 |
| AndroidX `webkit`, `appcompat`, `activity-ktx`, `core-ktx`, `lifecycle-process` and their AndroidX dependencies (`fragment`, `constraintlayout`, `emoji2`, `savedstate`…) | Web view features, activity and lifecycle | Apache-2.0 |
| Material Components for Android (`com.google.android.material`) | Theme of the activity | Apache-2.0 |
| Kotlin standard library (`org.jetbrains.kotlin:kotlin-stdlib`), `kotlinx-coroutines`, `kotlinx-serialization-core` | Runtime of the Kotlin code | Apache-2.0 |
| Annotations (`org.jetbrains:annotations`, JSpecify, Error Prone) and Guava's `listenablefuture` | Used by AndroidX | Apache-2.0 |
| Jackson (`jackson-databind`, `jackson-core`, `jackson-annotations`, `jackson-datatype-json-org`) | JSON in Tauri's Android library | Apache-2.0 |
| [NewPipeExtractor](https://github.com/TeamNewPipe/NewPipeExtractor) (`com.github.TeamNewPipe:NewPipeExtractor`), by the NewPipe team | Reads the page of a YouTube video ([decision 0162](docs/decisions/0162-the-link-of-a-youtube-video-on-the-phone.md)) | GPL-3.0-or-later |
| nanojson (`com.github.TeamNewPipe:nanojson`), jsoup, Protocol Buffers (`protobuf-javalite`), Rhino (`org.mozilla:rhino`) | Used by NewPipeExtractor: JSON, HTML, YouTube's messages, the script of its page | Apache-2.0 / MIT / BSD-3-Clause / MPL-2.0 |
| `desugar_jdk_libs_nio` (OpenJDK's classes, adapted by Google) | Parts of Java that Android has only since version 13 | GPL-2.0 with the Classpath Exception |

## Front-end development tools (not shipped)

| Package | Use | License |
|---|---|---|
| `vite`, `@sveltejs/vite-plugin-svelte` and their dependencies (`rolldown`, `lightningcss`, `postcss`…) | Building the front end | MIT (some dependencies MPL-2.0 or BSD) |
| `typescript`, `svelte-check`, `@tsconfig/svelte` | Type checking | Apache-2.0 / MIT |
| `vitest` | Front-end unit tests | MIT |
| `@tauri-apps/cli` | Running and packaging the apps (desktop, and Android with `tauri android build`) | MIT OR Apache-2.0 |

## Native libraries

| Library | Role | License |
|---|---|---|
| FFmpeg 7+ (`libavcodec`, `libavformat`, `libavfilter`, `libavutil`, `libswscale`, `libswresample`, `libavdevice`) | Decoding, encoding, filters | LGPL-2.1-or-later; **GPL** builds (with libx264), as used in development and CI, are GPL-2.0-or-later, compatible with Kadr's GPL-3.0-or-later |
| libx264 (inside GPL FFmpeg builds) | Software H.264 encoder | GPL-2.0-or-later |

FFmpeg is linked dynamically: users can replace the libraries with their own build.

## Fonts

Every font below is part of Kadr: its unmodified files are in
`crates/kadr-render/assets/fonts/`, and its full licence, which travels with it, in
`crates/kadr-render/assets/fonts/licences/`. All but Inter come from
[google/fonts](https://github.com/google/fonts). A family is added with one line in
`crates/kadr-render/src/font_library.rs`, its files, its licence and a row here.

| Font | Role | License |
|---|---|---|
| Inter 4.1 (`InterVariable.ttf`), by The Inter Project Authors | Default text font | SIL Open Font License 1.1 (`Inter-OFL.txt`) |
| Anton. Copyright 2020 The Anton Project Authors (<https://github.com/googlefonts/AntonFont.git>) | Font for titles and subtitles | SIL Open Font License 1.1 (`Anton-OFL.txt`) |
| Bebas Neue. Copyright © 2010 by Dharma Type | Font for titles and subtitles | SIL Open Font License 1.1 (`BebasNeue-OFL.txt`) |
| Archivo Black. Copyright 2017 The Archivo Black Project Authors (<https://github.com/Omnibus-Type/ArchivoBlack>) | Font for titles and subtitles | SIL Open Font License 1.1 (`ArchivoBlack-OFL.txt`) |
| Oswald. Copyright 2016 The Oswald Project Authors (<https://github.com/googlefonts/OswaldFont>) | Font for titles and subtitles | SIL Open Font License 1.1 (`Oswald-OFL.txt`) |
| League Spartan. Copyright 2020 The League Spartan Project Authors (<https://github.com/theleagueof/league-spartan>) | Font for titles and subtitles | SIL Open Font License 1.1 (`LeagueSpartan-OFL.txt`) |
| Poppins. Copyright 2020 The Poppins Project Authors (<https://github.com/itfoundry/Poppins>) | Font for titles and subtitles | SIL Open Font License 1.1 (`Poppins-OFL.txt`) |
| Lilita One. Copyright (c) 2011 Juan Montoreano | Font for titles and subtitles | SIL Open Font License 1.1 (`LilitaOne-OFL.txt`) |
| Titan One. Copyright (c) 2011, Rodrigo Fuenzalida | Font for titles and subtitles | SIL Open Font License 1.1 (`TitanOne-OFL.txt`) |
| Bowlby One. Copyright (c) 2011 by vernon adams | Font for titles and subtitles | SIL Open Font License 1.1 (`BowlbyOne-OFL.txt`) |
| Alfa Slab One. Copyright 2016 The Alfa Slab One Project Authors, with Reserved Font Name "Alfa Slab" | Font for titles and subtitles | SIL Open Font License 1.1 (`AlfaSlabOne-OFL.txt`) |
| Abril Fatface. Copyright (c) 2011, TypeTogether (www.type-together.com) | Font for titles and subtitles | SIL Open Font License 1.1 (`AbrilFatface-OFL.txt`) |
| DM Serif Display. Copyright 2014-2018 Adobe (<http://www.adobe.com/>), with Reserved Font Name 'Source'. Copyright 2019 Google LLC | Font for titles and subtitles | SIL Open Font License 1.1 (`DMSerifDisplay-OFL.txt`) |
| Playfair Display. Copyright 2017 The Playfair Display Project Authors (<https://github.com/clauseggers/Playfair-Display>), with Reserved Font Name "Playfair Display" | Font for titles and subtitles | SIL Open Font License 1.1 (`PlayfairDisplay-OFL.txt`) |
| Prata. Copyright 2011 The Prata Project Authors (<https://github.com/cyrealtype/Prata>) | Font for titles and subtitles | SIL Open Font License 1.1 (`Prata-OFL.txt`) |
| Libre Caslon Text. Copyright 2018 The Libre Caslon Text Project Authors (<https://github.com/thundernixon/Libre-Caslon>) | Font for titles and subtitles | SIL Open Font License 1.1 (`LibreCaslonText-OFL.txt`) |
| Cinzel. Copyright 2020 The Cinzel Project Authors (<https://github.com/NDISCOVER/Cinzel>) | Font for titles and subtitles | SIL Open Font License 1.1 (`Cinzel-OFL.txt`) |
| Great Vibes. Copyright 2015 The Great Vibes Pro Project Authors (<https://github.com/googlefonts/great-vibes>) | Font for titles and subtitles | SIL Open Font License 1.1 (`GreatVibes-OFL.txt`) |
| Pinyon Script. Copyright 2024 The Pinyon Project Authors (<https://github.com/SorkinType/Pinyon>) | Font for titles and subtitles | SIL Open Font License 1.1 (`PinyonScript-OFL.txt`) |
| Dancing Script. Copyright 2016 The Dancing Script Project Authors (<https://github.com/googlefonts/DancingScript>), with Reserved Font Name 'Dancing Script' | Font for titles and subtitles | SIL Open Font License 1.1 (`DancingScript-OFL.txt`) |
| Caveat. Copyright 2014 The Caveat Project Authors (<https://github.com/googlefonts/caveat>) | Font for titles and subtitles | SIL Open Font License 1.1 (`Caveat-OFL.txt`) |
| Amatic SC. Copyright 2015 The Amatic SC Project Authors (<https://github.com/googlefonts/AmaticSC>) | Font for titles and subtitles | SIL Open Font License 1.1 (`AmaticSC-OFL.txt`) |
| Permanent Marker. Copyright (c) 2010 by Font Diner, Inc | Font for titles and subtitles | Apache License 2.0 (`PermanentMarker-Apache-2.0.txt`) |
| Pacifico. Copyright 2018 The Pacifico Project Authors (<https://github.com/googlefonts/Pacifico>) | Font for titles and subtitles | SIL Open Font License 1.1 (`Pacifico-OFL.txt`) |
| Lobster. Copyright 2010 The Lobster Project Authors (<https://github.com/impallari/The-Lobster-Font>), with Reserved Font Name "Lobster" | Font for titles and subtitles | SIL Open Font License 1.1 (`Lobster-OFL.txt`) |
| Bangers. Copyright 2010 The Bangers Project Authors (<https://github.com/googlefonts/bangers>) | Font for titles and subtitles | SIL Open Font License 1.1 (`Bangers-OFL.txt`) |
| Shrikhand. Copyright (c) 2015 Jonny Pinhorn | Font for titles and subtitles | SIL Open Font License 1.1 (`Shrikhand-OFL.txt`) |
| Righteous. Copyright (c) 2011 by Brian J. Bonislawsky DBA Astigmatic (AOETI) | Font for titles and subtitles | SIL Open Font License 1.1 (`Righteous-OFL.txt`) |
| Monoton. Copyright (c) 2011 by vernon adams | Font for titles and subtitles | SIL Open Font License 1.1 (`Monoton-OFL.txt`) |
| Courier Prime. Copyright 2015 The Courier Prime Project Authors (<https://github.com/quoteunquoteapps/CourierPrime>) | Font for titles and subtitles | SIL Open Font License 1.1 (`CourierPrime-OFL.txt`) |
| Special Elite. Copyright (c) 2010 by Brian J. Bonislawsky DBA Astigmatic (AOETI) | Font for titles and subtitles | Apache License 2.0 (`SpecialElite-Apache-2.0.txt`) |
| VT323. Copyright 2011, The VT323 Project Authors | Font for titles and subtitles | SIL Open Font License 1.1 (`VT323-OFL.txt`) |
| Rubik Mono One. Copyright 2015 The Rubik Project Authors | Font for titles and subtitles | SIL Open Font License 1.1 (`RubikMonoOne-OFL.txt`) |
| Orbitron. Copyright 2018 The Orbitron Project Authors (<https://github.com/theleagueof/orbitron>), with Reserved Font Name: "Orbitron" | Font for titles and subtitles | SIL Open Font License 1.1 (`Orbitron-OFL.txt`) |

## Models and data files

None, and none planned: the face blur uses classic tracking algorithms, without any
pre-trained model. See
[docs/decisions/0003-face-blur-by-classic-tracking.md](docs/decisions/0003-face-blur-by-classic-tracking.md).

## Programs downloaded when the user asks (not shipped)

Fetched once from their authors' releases on github.com, after Kadr asked, to read the
link of a YouTube video on a computer
([decision 0161](docs/decisions/0161-the-sound-of-a-youtube-link.md)).

| Program | Role | License |
|---|---|---|
| [yt-dlp](https://github.com/yt-dlp/yt-dlp) | Reads the page and receives the sound | Unlicense; its ready-made programs hold parts under GPL-3.0-or-later |
| [QuickJS-ng](https://github.com/quickjs-ng/quickjs) | Runs the script of the page for yt-dlp | MIT |

## Development tools (not shipped)

| Tool | Use | License |
|---|---|---|
| FFmpeg command line | Generating test videos | LGPL-2.1+ / GPL-2.0+ depending on the build |
| GitHub Action `actions/checkout` | CI | MIT |
| GitHub Action `dtolnay/rust-toolchain` | CI | MIT |
| GitHub Action `Swatinem/rust-cache` | CI | LGPL-3.0 |
| GitHub Action `actions/setup-node` | CI | MIT |
| Android SDK (platform tools: `adb`; the emulator and its system images) and Android NDK | Building for Android, running the test programs on a phone or the emulator | Android Software Development Kit License Agreement (Google); the NDK's toolchain is LLVM (Apache-2.0 with LLVM exceptions) |
| `cargo-ndk` | Building for Android with the NDK's toolchain | MIT OR Apache-2.0 |
| Gradle (wrapper in `apps/mobile/src-tauri/gen/android`), the Android Gradle plugin and the Kotlin Gradle plugin | Building the mobile app's APK | Apache-2.0 |
| JDK (Android Studio's JetBrains Runtime) | Running Gradle, `keytool` | GPL-2.0 with the Classpath Exception |
| Microsoft Edge WebView2 (Windows), WebKitGTK (Linux), WKWebView (macOS), Android System WebView | The system webview the apps run in; part of the system, not shipped by Kadr | Microsoft software license / LGPL-2.1 / Apple / Google (Chromium, BSD-3-Clause) |
