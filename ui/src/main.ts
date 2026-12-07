import "./styles/themes.css";
import "./styles/app.css";
import { startApp } from "./app";
import { initTheme } from "./theme";

let storage: Storage | null = null;
try { storage = localStorage; } catch { /* storage blocked */ }
initTheme(document.documentElement, storage, location.search);
const app = document.querySelector<HTMLElement>("#app");
if (app) startApp(app);
