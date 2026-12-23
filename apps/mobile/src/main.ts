// Entry point of the Kadr mobile front end: the desktop's colour tokens, the
// mobile look (always dark), then the app.

import "$desktop/styles/tokens.css";
import "./lib/styles/mobile.css";

import { mount } from "svelte";

import App from "./App.svelte";
import { editorSession } from "./lib/state/editorSession.svelte";
import { followScreenEdges } from "./lib/state/screenEdges";
import { followScreenNeed } from "./lib/state/screenOn.svelte";
import { session as trialSession } from "./lib/state/trialSession.svelte";
import { applyDarkTheme } from "./lib/styles/theme";

applyDarkTheme();
followScreenEdges();
followScreenNeed(editorSession, trialSession);

const target = document.getElementById("app");
if (!target) {
  throw new Error("the page has no #app element");
}

export default mount(App, { target });
