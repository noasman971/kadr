// Entry point of the Kadr mobile front end: the desktop's colour tokens, the
// mobile look (always dark), then the app.

import "$desktop/styles/tokens.css";
import "./lib/styles/mobile.css";

import { mount } from "svelte";

import App from "./App.svelte";
import { applyDarkTheme } from "./lib/styles/theme";

applyDarkTheme();

const target = document.getElementById("app");
if (!target) {
  throw new Error("the page has no #app element");
}

export default mount(App, { target });
