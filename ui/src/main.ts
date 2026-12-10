import "./styles/themes.css";
import "./styles/app.css";
import { startApp } from "./app";
import { installBrowserKeyBlock, installContextMenuBlock } from "./browser-keys";
import { initTheme } from "./theme";

let storage: Storage | null = null;
try { storage = localStorage; } catch { /* storage blocked */ }
initTheme(document.documentElement, storage, location.search);
// The WebView is not a browser page: cancel its accelerator keys and its context menu once, before the app binds its own.
installBrowserKeyBlock(document, { debug: import.meta.env.DEV });
installContextMenuBlock(document);
const app = document.querySelector<HTMLElement>("#app");
if (app) startApp(app);
