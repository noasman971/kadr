# The browser mock-up: see the mobile editor in seconds, without an APK

Written on the laptop on 2026-12-22, before the redesign was assembled. **It has not run on
`main` since:** a command added meanwhile may need its answer in the stand-in.

The mobile front end runs in a headless Edge on a stand-in back end, which draws made-up
frames and answers the commands. Good for looks, gestures and flow; it says nothing about
the engine, its speed, or the real Android keyboard and vibrations.

1. Serve it (in the background), from an `apps/mobile` folder after `npm ci`:

   ```powershell
   $env:MOBILE_ROOT = "<checkout>/apps/mobile"; $env:STANDIN = "standin-text.js"; $env:APP_PORT = "1460"
   npx vite --config <this folder>/vite.standin.config.mjs
   ```

   `standin-text.js` answers the text sheet's commands, `standin-transitions.js` the
   transition sheet's, `standin.js` neither. No single file has both.
2. Start an Edge of its own, with its own profile folder:
   `msedge --headless=new --remote-debugging-port=9555 --user-data-dir=<a temporary folder> about:blank`
3. Drive it: `$env:APP_PORT = "1460"; node shot.mjs out.png "url=" "tap=Un " "wait=1000" "tap=Style" "shot=other.png"`.
   The screen is 412 × 915 CSS pixels, at scale 2, with real touch events. Steps: `url=<query>`
   (`?bare`, `?empty`), `tap=<start of a label>`, `at=x,y`, `drag=x1,y1,x2,y2`, `hold=…` (a picture before
   lifting), `wait=ms`, `js=<code>`, `type=<text>`, `shot=<file>`. Page errors are printed.
   `js=JSON.stringify(window.standinEdits.slice(-1))` shows the last edit sent.

A tab left behind another one stops answering: `new-window.mjs` opens the mock-up in a
window of its own (its port is written in the file).
