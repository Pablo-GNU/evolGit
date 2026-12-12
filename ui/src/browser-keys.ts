// The desktop app runs in a system WebView, which is a browser: Ctrl+P prints, F5 reloads, Ctrl+F finds, and the
// context menu offers Reload, Print and Inspect. None of that belongs in the app. This module owns the list of
// browser accelerator keys and the two document-level handlers that cancel their default actions. The handlers only
// call preventDefault: the event still propagates, so the app's own shortcuts (F5 Refresh, Ctrl+O, Ctrl+, ...) see it.
//
// Kept on purpose: zoom (Ctrl with plus, minus or 0), the text editing keys (Ctrl+A/C/V/X/Z/Y) and everything the
// app binds. AltGr arrives as Ctrl+Alt, so a chord that has both is never a browser key.
export interface KeyChord { key: string; ctrlKey: boolean; altKey: boolean; shiftKey: boolean; metaKey: boolean }
export interface KeyContext {
  // A debug build keeps the devtools keys.
  debug: boolean;
  // The key went to a text field, where Backspace edits.
  editable: boolean;
}

// With Ctrl (or Meta), whatever Shift does.
const anyShift = new Set(["p", "g", "r", "n"]);
// With Ctrl (or Meta) and no Shift.
const noShift = new Set(["s", "f", "u", "j", "h", "t", "w", "l"]);
// With Ctrl (or Meta) and Shift: devtools, for release builds only.
const devtoolsLetters = new Set(["i", "j", "c"]);
// Reload, find next, caret browsing, fullscreen: with Ctrl or Shift too, but Alt disqualifies them (Alt+F5 is not a browser key).
const functionKeys = new Set(["F3", "F5", "F7", "F11"]);
const browserKeys = new Set(["BrowserBack", "BrowserForward", "BrowserRefresh", "BrowserSearch", "BrowserHome", "BrowserStop", "BrowserFavorites"]);
// With Alt only: the address bar.
const altKeys = new Set(["d"]);
// With Alt only: history back and forward, except in a text field, where they move the caret by word on macOS (Option).
const altHistoryKeys = new Set(["ArrowLeft", "ArrowRight"]);

export function isBrowserKey(event: KeyChord, { debug, editable }: KeyContext): boolean {
  const key = event.key.length === 1 ? event.key.toLowerCase() : event.key;
  const primary = event.ctrlKey || event.metaKey;
  if (event.altKey) {
    if (primary || event.shiftKey) return false;
    return altKeys.has(key) || (altHistoryKeys.has(key) && !editable);
  }
  if (browserKeys.has(event.key) || functionKeys.has(event.key)) return true;
  if (event.key === "F12") return !debug;
  if (primary) {
    if (event.shiftKey && devtoolsLetters.has(key)) return !debug;
    return event.shiftKey ? anyShift.has(key) : anyShift.has(key) || noShift.has(key);
  }
  // Backspace goes back in some browsers; in a text field it edits.
  return event.key === "Backspace" && !editable;
}

// A target where the user types, read-only ones included: the native menu stays there (Copy, Select all).
const textInputTypes = new Set(["text", "search", "url", "tel", "email", "password", "number"]);
interface Field { localName?: string; type?: string; isContentEditable?: boolean }
export function isTextEntry(target: unknown): boolean {
  if (typeof target !== "object" || target === null) return false;
  const { localName, type, isContentEditable } = target as Field;
  if (localName === "textarea") return true;
  if (localName === "input") return textInputTypes.has(type ?? "text");
  return isContentEditable === true;
}

// One capture-phase handler on the document, installed once at startup.
export function installBrowserKeyBlock(doc: EventTarget, { debug }: { debug: boolean }): void {
  doc.addEventListener("keydown", (event) => {
    const press = event as KeyboardEvent;
    if (typeof press.key !== "string") return;
    if (isBrowserKey(press, { debug, editable: isTextEntry(press.target) })) press.preventDefault();
  }, true);
}

// The browser's own menu (Reload, Print, Inspect) never opens, except on a text field until the app's menu replaces
// it (plan row 10a). Shift+F10 and the Menu key arrive here as contextmenu events too.
export function installContextMenuBlock(doc: EventTarget): void {
  doc.addEventListener("contextmenu", (event) => {
    if (!isTextEntry(event.target)) event.preventDefault();
  }, true);
}
