# 0057. Automatic subtitles: whisper.cpp on the computer, the model downloaded on demand

- Status: Accepted
- Date: 2026-12-02

## Context

Decision 0056 left automatic transcription out of phase 8g. On 2026-11-27 the owner
approved it as the next subtitle step, with three conditions:

- the speech is recognised **on the computer**: nothing is sent anywhere, no account,
  no API key;
- the recognition model is **downloaded on demand**, never shipped with Kadr;
- the result is ordinary subtitles (decision 0056): cues on a subtitle track, edited,
  styled and exported like imported ones.

The specification's rule "no AI, no neural network" is about the face blur
(classic tracking). Speech recognition has no classic method good enough for
subtitles; the owner accepted a neural model for this feature only, kept out of the
blur.

Six questions had to be answered:

1. which recognition library;
2. which models, where they come from and where they are kept;
3. what sound is transcribed;
4. how recognised speech becomes cues;
5. how a transcription replaces earlier cues;
6. what Claude, the app and the command line can do.

## Options considered

1. **Library.**
   - *whisper.cpp through `whisper-rs`* (whisper.cpp is MIT, `whisper-rs` is
     Unlicense): C++ with no dependency, CPU only by default, fast quantised models,
     timestamps per token, progress and cancel callbacks. Building it needs CMake and a
     C++ compiler.
   - *Vosk / Kaldi*: smaller models but clearly worse punctuation and casing, and a
     larger native library to ship.
   - *ONNX Runtime with Whisper*: a 30–60 MB runtime per platform, and the decoding
     loop written by hand.
   - *The system's recogniser* (Windows Speech, macOS Speech): different on every
     system, some send audio to a server.
2. **Models.** whisper.cpp's own `ggml` files, published by its author on Hugging Face
   (`ggerganov/whisper.cpp`, MIT like OpenAI's weights). Multilingual models only:
   the owner works in French, and the English-only ones would surprise anyone else.
3. **Sound.** One clip's file, or the **timeline's mix**: what the export sounds like.
4. **Cues.** Whisper's sentence-long segments as they are, or segments cut by
   whisper.cpp itself at a number of characters, on word boundaries, from per-token
   times.

## Decision

- **Library:** whisper.cpp 1.8 through `whisper-rs` 0.16, in a new crate
  **`kadr-speech`**, which owns everything about speech: the model catalogue, the
  download, and the recognition of 16 kHz mono samples. It knows nothing of projects.
  `kadr-engine` turns a project's sound into those samples and the answer into cues,
  and is the only API interfaces use, as before. whisper.cpp's log is dropped (never
  printed: `kadr-mcp` must not write to its standard output).
  - `whisper-rs`'s safe abort callback calls the closure through the wrong type
    unless that closure is itself a `Box<dyn FnMut() -> bool>`: `kadr-speech` always
    passes one (comment in `recognition.rs`).
- **Models**, three, named by what they are for (`SpeechModel`):

  | Name | File | Size | |
  |---|---|---|---|
  | `fast` | `ggml-base-q5_1.bin` | 60 MB | rough drafts, slow computers |
  | `balanced` (default) | `ggml-small-q5_1.bin` | 190 MB | good French and English |
  | `accurate` | `ggml-large-v3-turbo-q5_0.bin` | 574 MB | best, about three times slower |

  - Each is downloaded once, **only when the user asks** (the app's dialog says the
    size and the source; Claude must pass `allow_model_download` after asking),
    from `https://huggingface.co/ggerganov/whisper.cpp/resolve/main/<file>`.
  - The download is written to a `.part` file, its length and **SHA-256** are
    checked against the catalogue, then it is renamed: a cut download or a changed
    file is never used. A stopped or cut download keeps its `.part` file, and the
    next one continues it with an HTTP `Range` request, one download of a model at a
    time (a lock file); it is deleted once its model is in place or nothing wrote to
    it for 30 days. No other network access exists in Kadr.
  - Models are kept per computer, outside projects and caches:
    `%LOCALAPPDATA%\Kadr\speech-models` on Windows,
    `~/Library/Application Support/Kadr/speech-models` on macOS,
    `$XDG_DATA_HOME/kadr/speech-models` (or `~/.local/share/…`) on Linux, or
    `KADR_SPEECH_MODELS_FOLDER`. The app and `kadr-mcp` share them.
  - The HTTP client is `ureq` with `rustls`: no system TLS library to install.
- **Sound:** the **timeline's mix** (option 3, second choice), mixed exactly like the
  export by `TimelineSoundMixer` at 16 kHz and folded to mono: cues land where the
  words are heard, whatever the clips, speeds and muted tracks. A range of the
  timeline can be given (default: all of it).
- **Cues:** whisper.cpp cuts segments itself (`max_len`, `split_on_word`, token
  timestamps): at most 84 characters (two lines) on a landscape canvas, 42 on a
  vertical one, where words must stay big. Then `kadr-engine`:
  - drops segments with no words or only a sound tag (`[Music]`, `(applause)`,
    `[BLANK_AUDIO]`), and segments whose sound is **silent** (loudest 100 ms below
    −45 dBFS): Whisper's well-known inventions over silence ("Sous-titres réalisés
    par…", "Thank you for watching") come from there;
  - keeps cues apart (a cue ends where the next starts) and at least 0.5 s long when
    there is room.
- **Replacing:** a new command, **`ReplaceSubtitleCues`**, removes the cues of a
  subtitle track that overlap a range (all of them without a range) and adds the new
  ones, as **one undo step**. A transcription either makes a new track (default) or
  replaces the cues of a given track over the transcribed range.
- **Claude:** `transcribe_speech` starts a background task (`speech-1`) and answers at
  once; the cues are added to the project when it finishes (one undo step), told
  with the next answer like tracking analyses; `get_transcription_status` and
  `cancel_transcription` follow and stop it. Without the model on the computer and
  without `allow_model_download`, the tool refuses and says the size and source to
  ask the user about.
- **App:** *Automatic subtitles…* in the Text tab: language (automatic or chosen),
  accuracy (the three models with their sizes and whether they are downloaded),
  where the cues go (a new track, or in place of a subtitle track's cues), progress
  with *Stop*. A missing model is downloaded only when the user clicks the button
  that names its size.
- **Command line:** `kadr-cli transcribe edit.kadr [--language fr] [--model fast]
  [--download-model]`.

## Consequences

- Building Kadr needs **CMake**, found on the `PATH` or through the `CMAKE`
  variable. On the owner's computers it is Visual Studio's own CMake, named by a
  user variable `CMAKE`; `scripts/setup-windows.ps1` checks it and prints the command
  to set it. whisper.cpp adds about two minutes to a clean build. It is always
  compiled optimised, even in debug builds.
- whisper.cpp is compiled for the building computer's processor (`GGML_NATIVE`). A
  release built for other computers must set `GGML_NATIVE=OFF` (and the wanted
  `GGML_AVX2`…), or load CPU variants: to decide with the installer.
- Recognition runs on the processor only. The `balanced` model transcribes a minute
  of speech in about 10–20 s on a recent laptop; GPU back ends (Vulkan, CUDA, Metal)
  are left for later, behind `whisper-rs` features.
- Per-word times are not kept (decision 0056); karaoke-style word highlighting would
  need them.
- Tests: the recognition tests use whisper.cpp's sample clip (John F. Kennedy's 1961
  inaugural address, public domain) and the smallest model when
  `KADR_SPEECH_TEST_MODEL` names it; CI downloads and caches it, and
  `KADR_REQUIRE_SPEECH_MODEL=1` makes those tests fail instead of skipping without it.
