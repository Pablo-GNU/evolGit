import { describe, expect, it, vi } from "vitest";
import { installBrowserKeyBlock, installContextMenuBlock, isBrowserKey, isTextEntry, type KeyChord } from "./browser-keys";

// The WebView is a browser: its accelerator keys (print, find, reload, view source, address bar, history, devtools...)
// and its context menu must not act in the desktop app. The key list is pure; the handlers are tested by dispatching
// cancelable events on a real EventTarget in capture order (Node has no DOM, so the event classes are Node's own).
const chord = (key: string, ...modifiers: Array<"ctrl" | "alt" | "shift" | "meta">): KeyChord => ({
  key,
  ctrlKey: modifiers.includes("ctrl"),
  altKey: modifiers.includes("alt"),
  shiftKey: modifiers.includes("shift"),
  metaKey: modifiers.includes("meta"),
});
const release = { debug: false, editable: false };
const debug = { debug: true, editable: false };
const label = (event: KeyChord) => [event.ctrlKey && "Ctrl", event.altKey && "Alt", event.shiftKey && "Shift", event.metaKey && "Meta", event.key].filter(Boolean).join("+");

const blocked: KeyChord[] = [
  // print
  chord("p", "ctrl"), chord("P", "ctrl", "shift"), chord("p", "meta"),
  // save
  chord("s", "ctrl"),
  // find
  chord("f", "ctrl"), chord("F3"), chord("F3", "shift"), chord("g", "ctrl"), chord("G", "ctrl", "shift"),
  // reload (the app's own F5 still sees the key)
  chord("F5"), chord("F5", "ctrl"), chord("F5", "shift"), chord("r", "ctrl"), chord("R", "ctrl", "shift"),
  // view source, downloads, history
  chord("u", "ctrl"), chord("j", "ctrl"), chord("h", "ctrl"),
  // new window or tab, close
  chord("n", "ctrl"), chord("N", "ctrl", "shift"), chord("t", "ctrl"), chord("w", "ctrl"),
  // address bar
  chord("l", "ctrl"), chord("d", "alt"),
  // back and forward
  chord("BrowserBack"), chord("BrowserForward"), chord("BrowserRefresh"), chord("BrowserSearch"),
  chord("BrowserHome"), chord("BrowserStop"), chord("BrowserFavorites"),
  // caret browsing and fullscreen
  chord("F7"), chord("F11"),
  // devtools
  chord("F12"), chord("I", "ctrl", "shift"), chord("J", "ctrl", "shift"), chord("C", "ctrl", "shift"),
];

const kept: KeyChord[] = [
  // zoom (accessibility)
  chord("=", "ctrl"), chord("+", "ctrl"), chord("+", "ctrl", "shift"), chord("-", "ctrl"), chord("0", "ctrl"),
  // text editing
  chord("a", "ctrl"), chord("c", "ctrl"), chord("v", "ctrl"), chord("x", "ctrl"), chord("z", "ctrl"), chord("y", "ctrl"),
  chord("Z", "ctrl", "shift"),
  // every app shortcut that exists or is planned
  chord("o", "ctrl"), chord("O", "ctrl", "shift"), chord(",", "ctrl"), chord("Enter", "ctrl"), chord("Escape"),
  chord("Tab"), chord("Tab", "shift"), chord("k", "ctrl"), chord("n", "alt"),
  chord("PageUp", "alt"), chord("PageDown", "alt"), chord("F10", "shift"), chord("ContextMenu"),
  // ordinary typing, navigation and other function keys
  chord("p"), chord("s"), chord("f"), chord("h"), chord("Enter"), chord(" "), chord("ArrowLeft"), chord("ArrowRight"),
  chord("F1"), chord("F2"), chord("F4"), chord("F6"), chord("F10"),
  // AltGr reports Ctrl+Alt: characters typed with it are never a browser key
  chord("p", "ctrl", "alt"), chord("d", "ctrl", "alt"), chord("s", "ctrl", "alt"), chord("r", "ctrl", "alt"),
];

describe("the browser keys the app blocks", () => {
  it.each(blocked.map((event) => [label(event), event] as const))("blocks %s", (_name, event) => {
    expect(isBrowserKey(event, release)).toBe(true);
    // Also while typing in a field: Ctrl+P prints from a text box too.
    expect(isBrowserKey(event, { debug: false, editable: true })).toBe(true);
  });

  it.each(kept.map((event) => [label(event), event] as const))("keeps %s", (_name, event) => {
    expect(isBrowserKey(event, release)).toBe(false);
    expect(isBrowserKey(event, { debug: false, editable: true })).toBe(false);
  });

  it("blocks Backspace navigation outside text fields only", () => {
    expect(isBrowserKey(chord("Backspace"), release)).toBe(true);
    expect(isBrowserKey(chord("Backspace", "shift"), release)).toBe(true);
    expect(isBrowserKey(chord("Backspace"), { debug: false, editable: true })).toBe(false);
    // Ctrl+Backspace and Alt+Backspace are not navigation.
    expect(isBrowserKey(chord("Backspace", "ctrl"), release)).toBe(false);
    expect(isBrowserKey(chord("Backspace", "alt"), release)).toBe(false);
  });

  it("blocks Alt+Left and Alt+Right as history outside text fields only, where they move the caret by word", () => {
    for (const key of ["ArrowLeft", "ArrowRight"]) {
      expect(isBrowserKey(chord(key, "alt"), release), key).toBe(true);
      expect(isBrowserKey(chord(key, "alt"), { debug: false, editable: true }), `${key} in a field`).toBe(false);
    }
    // Alt+D (address bar) is a browser key wherever it is pressed.
    expect(isBrowserKey(chord("d", "alt"), { debug: false, editable: true })).toBe(true);
  });

  it("leaves devtools to debug builds, and nothing else", () => {
    for (const event of [chord("F12"), chord("I", "ctrl", "shift"), chord("J", "ctrl", "shift"), chord("C", "ctrl", "shift")]) {
      expect(isBrowserKey(event, release), label(event)).toBe(true);
      expect(isBrowserKey(event, debug), label(event)).toBe(false);
    }
    for (const event of [chord("p", "ctrl"), chord("F5"), chord("F11"), chord("j", "ctrl"), chord("u", "ctrl")]) {
      expect(isBrowserKey(event, debug), label(event)).toBe(true);
    }
  });

  it("does not match a different modifier set", () => {
    // Ctrl+Alt+Shift+P and Alt+P are not print; Ctrl+Shift+S is not save.
    expect(isBrowserKey(chord("p", "alt"), release)).toBe(false);
    expect(isBrowserKey(chord("p", "ctrl", "alt", "shift"), release)).toBe(false);
    expect(isBrowserKey(chord("s", "ctrl", "shift"), release)).toBe(false);
    // Alt disqualifies the function keys; Ctrl does not.
    expect(isBrowserKey(chord("F5", "alt"), release)).toBe(false);
    expect(isBrowserKey(chord("F5", "ctrl"), release)).toBe(true);
    expect(isBrowserKey(chord("d", "alt", "shift"), release)).toBe(false);
    expect(isBrowserKey(chord("ArrowLeft", "alt", "shift"), release)).toBe(false);
  });
});

describe("text entry", () => {
  it("is a textarea, a text-like input or editable content, read-only or not", () => {
    expect(isTextEntry({ localName: "textarea" })).toBe(true);
    for (const type of ["text", "search", "url", "tel", "email", "password", "number"]) {
      expect(isTextEntry({ localName: "input", type }), type).toBe(true);
    }
    expect(isTextEntry({ localName: "span", isContentEditable: true })).toBe(true);
  });
  it("is not a button, a checkbox, plain content or nothing", () => {
    for (const type of ["button", "submit", "checkbox", "radio", "range", "color", "file"]) {
      expect(isTextEntry({ localName: "input", type }), type).toBe(false);
    }
    expect(isTextEntry({ localName: "button" })).toBe(false);
    expect(isTextEntry({ localName: "div", isContentEditable: false })).toBe(false);
    expect(isTextEntry(null)).toBe(false);
    expect(isTextEntry(undefined)).toBe(false);
    expect(isTextEntry("input")).toBe(false);
  });
});

// A cancelable keydown as the browser dispatches it, with the key fields the handler reads.
function keydown(key: string, modifiers: Array<"ctrl" | "alt" | "shift" | "meta"> = [], target?: unknown): Event {
  const event = new Event("keydown", { cancelable: true, bubbles: true });
  Object.assign(event, chord(key, ...modifiers));
  if (target !== undefined) Object.defineProperty(event, "target", { value: target });
  return event;
}

describe("the document-level keydown handler", () => {
  it("prevents the browser action of a blocked key and still lets the app handler see it", () => {
    const doc = new EventTarget();
    installBrowserKeyBlock(doc, { debug: false });
    const app = vi.fn((event: Event) => event.defaultPrevented);
    doc.addEventListener("keydown", app);
    const event = keydown("p", ["ctrl"]);
    doc.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(app).toHaveBeenCalledTimes(1);
    // The default action was already prevented when the app saw it, and propagation was not cut.
    expect(app.mock.results[0]?.value).toBe(true);
  });

  it("F5 is blocked as a browser reload and still reaches the app's Refresh", () => {
    const doc = new EventTarget();
    installBrowserKeyBlock(doc, { debug: false });
    const refresh = vi.fn();
    doc.addEventListener("keydown", (event) => { if ((event as KeyboardEvent).key === "F5") refresh(); });
    const event = keydown("F5");
    doc.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
    expect(refresh).toHaveBeenCalledTimes(1);
  });

  it("never stops propagation, so every later listener runs", () => {
    const doc = new EventTarget();
    installBrowserKeyBlock(doc, { debug: false });
    const first = vi.fn();
    const second = vi.fn();
    doc.addEventListener("keydown", first);
    doc.addEventListener("keydown", second);
    doc.dispatchEvent(keydown("f", ["ctrl"]));
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).toHaveBeenCalledTimes(1);
  });

  it("prevents every blocked chord and no kept one", () => {
    const doc = new EventTarget();
    installBrowserKeyBlock(doc, { debug: false });
    const mods = (event: KeyChord) => (["ctrl", "alt", "shift", "meta"] as const).filter((name) => event[`${name}Key`]);
    for (const event of blocked) {
      const dispatched = keydown(event.key, [...mods(event)]);
      doc.dispatchEvent(dispatched);
      expect(dispatched.defaultPrevented, label(event)).toBe(true);
    }
    for (const event of kept) {
      const dispatched = keydown(event.key, [...mods(event)]);
      doc.dispatchEvent(dispatched);
      expect(dispatched.defaultPrevented, label(event)).toBe(false);
    }
  });

  it("prevents a held key too", () => {
    const doc = new EventTarget();
    installBrowserKeyBlock(doc, { debug: false });
    const event = keydown("p", ["ctrl"]);
    Object.assign(event, { repeat: true });
    doc.dispatchEvent(event);
    expect(event.defaultPrevented).toBe(true);
  });

  it("does not throw on a keydown that carries no key", () => {
    const doc = new EventTarget();
    installBrowserKeyBlock(doc, { debug: false });
    expect(() => doc.dispatchEvent(new Event("keydown", { cancelable: true }))).not.toThrow();
  });

  it("blocks Backspace on a page but not in a text field", () => {
    const doc = new EventTarget();
    installBrowserKeyBlock(doc, { debug: false });
    const page = keydown("Backspace", [], { localName: "div" });
    const field = keydown("Backspace", [], { localName: "textarea" });
    doc.dispatchEvent(page);
    doc.dispatchEvent(field);
    expect(page.defaultPrevented).toBe(true);
    expect(field.defaultPrevented).toBe(false);
  });

  it("lets devtools keys through only in a debug build", () => {
    const release = new EventTarget();
    const dev = new EventTarget();
    installBrowserKeyBlock(release, { debug: false });
    installBrowserKeyBlock(dev, { debug: true });
    const a = keydown("F12");
    const b = keydown("F12");
    release.dispatchEvent(a);
    dev.dispatchEvent(b);
    expect(a.defaultPrevented).toBe(true);
    expect(b.defaultPrevented).toBe(false);
  });

  it("listens in the capture phase on keydown only", () => {
    const doc = { addEventListener: vi.fn() };
    installBrowserKeyBlock(doc as unknown as EventTarget, { debug: false });
    expect(doc.addEventListener).toHaveBeenCalledTimes(1);
    expect(doc.addEventListener).toHaveBeenCalledWith("keydown", expect.any(Function), true);
  });
});

describe("the context menu", () => {
  const menu = (target: unknown): Event => {
    const event = new Event("contextmenu", { cancelable: true, bubbles: true });
    Object.defineProperty(event, "target", { value: target });
    return event;
  };

  it("is prevented everywhere except on text fields, in capture order", () => {
    const doc = { addEventListener: vi.fn() };
    installContextMenuBlock(doc as unknown as EventTarget);
    expect(doc.addEventListener).toHaveBeenCalledWith("contextmenu", expect.any(Function), true);

    const target = new EventTarget();
    installContextMenuBlock(target);
    const page = menu({ localName: "div" });
    const field = menu({ localName: "input", type: "text" });
    const area = menu({ localName: "textarea" });
    const button = menu({ localName: "button" });
    for (const event of [page, field, area, button]) target.dispatchEvent(event);
    expect(page.defaultPrevented).toBe(true);
    expect(button.defaultPrevented).toBe(true);
    expect(field.defaultPrevented).toBe(false);
    expect(area.defaultPrevented).toBe(false);
  });

  it("still lets the app's own handler run and open its own menu", () => {
    const target = new EventTarget();
    installContextMenuBlock(target);
    const app = vi.fn();
    target.addEventListener("contextmenu", app);
    target.dispatchEvent(menu({ localName: "div" }));
    expect(app).toHaveBeenCalledTimes(1);
  });
});
