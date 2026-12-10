// Entry point of the Kadr mobile front end: the desktop's colour tokens, the
// mobile sizes, the system's theme, then the app.

import "$desktop/styles/tokens.css";
import "./lib/styles/mobile.css";

import { mount } from "svelte";

import App from "./App.svelte";
import { followSystemTheme } from "./lib/styles/theme";

followSystemTheme();

const target = document.getElementById("app");
if (!target) {
  throw new Error("the page has no #app element");
}

export default mount(App, { target });
