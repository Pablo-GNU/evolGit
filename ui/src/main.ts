import "./styles/themes.css";
import "./styles/app.css";
import { startApp } from "./app";
import { installBrowserKeyBlock, installContextMenuBlock } from "./browser-keys";
import { initTheme } from "./theme";

let storage: Storage | null = null;
try { storage = localStorage; } catch { /* storage blocked */ }
initTheme(document.documentElement, storage, location.search);
// The WebView is not a browser page: cancel its accelerator keys and its context menu once, before the app binds its own.
// Debug: `vite dev`, or a debug desktop build (src-tauri/src/lib.rs sets the flag), where F12 and friends open DevTools.
const debug = import.meta.env.DEV || Reflect.get(window, "__EVOLGIT_DEBUG__") === true;
installBrowserKeyBlock(document, { debug });
installContextMenuBlock(document);
const app = document.querySelector<HTMLElement>("#app");
if (app) startApp(app);
