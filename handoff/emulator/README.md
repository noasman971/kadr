# Checking the app on an emulator with real touches

These scripts drive the installed app through Chrome DevTools and `adb`: real touch events,
the page's own state (`window.kadrEditor`), and pictures of the whole screen. They found most
of the redesign's bugs. Node.js 22 or later (they use its built-in `WebSocket`).

**Only on an emulator of your own, never on a phone:** they change the open project, which the app
saves at once, and `life.mjs` changes the device's settings for a moment. They refuse any device
that is not an emulator, and `emulator-5554`, the owner's.

The APK must have the `web-inspector` feature: `scripts/run-android-trial.ps1` turns it on.

```powershell
$env:KADR_SERIAL = 'emulator-5566'        # your own emulator
$env:KADR_SHOTS = 'C:/some/folder/shots'  # an existing folder: a picture per step goes there
$env:KADR_PROJECT = 'test.kadr'           # the project opened when none is
node scenarios.mjs play timeline transitions texts placing backButton
node scenarios.mjs export                 # alone: a run stops after four minutes
```

| Script | What it checks |
|---|---|
| `scenarios.mjs <part>…` | `play`, `timeline`, `backButton`, `transitions`, `texts`, `placing` (needs `texts` first), `export`. `longTransition` only lists the cuts and their transitions, for you to read. A project with at least two clips must be open. |
| `tour.mjs [<tool>…]` | Opens most tools' sheets, one picture each (not *Text*, *Transition* nor those that open Android's picker), and adds a freeze frame. Needs a project with more than five clips on a track. |
| `life.mjs` | Bigger letters, another display size, the page reloaded, the app left and opened again, the screen kept on only while playing. |
| `sound.mjs` | A `song.mp3` already in the app's `Media` folder: added, then how soon *Play* starts. |
| `mp3.mjs`, `freeze.mjs` | The export of the sound alone; a freeze frame. |
| `french.mjs` | Seven sheets in French, and the words that are cut (the phone set to French). |
| `fields.mjs`, `keyboard.mjs` | The sheets with a text field, with the keyboard up. |
| `playtimes.mjs <seconds>…` | Each request *Play* waits for, with its times. |
| `home.mjs`, `tap.mjs <what> <picture>`, `eval.mjs <code>` | One picture of the home screen, one tap, one expression in the page. |
| `ui.sh` | What Android itself shows (its pickers and dialogs), which DevTools cannot see. From Git Bash, with Python. |
| `inject_front.mjs <port> <dist folder>` | A freshly built front end shown in the installed app, without the 25-minute APK build. Run `home.mjs` first: it opens the port, 9366 or `KADR_DEVTOOLS_PORT`. |

To know:

- Start your own headless emulator on its own port, with `-feature -Vulkan`, and stop only that one.
- A touch sent through DevTools is sometimes missed by a control that a real finger reaches:
  try `adb shell input tap` before calling it a bug.
- DevTools keeps the screen on by itself while it is connected: `life.mjs` leaves before it looks.
- Labels are the English ones, matched exactly (`=Freeze frame`, not `=Freeze`).
- Chromium's own screen captures leave the canvases out: the scripts use `adb`'s.
- The emulator says nothing about a phone's speed (CLAUDE.md, "Measuring on the emulator").
