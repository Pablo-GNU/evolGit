import { downloadIcon, folderIcon, h, settingsIcon, terminalIcon } from "../dom";

export interface HeaderHandlers {
  // The board's #open-repository: it opens the Open dialog, which owns the path from slice 4 on (D1).
  onOpen: (from: HTMLElement) => void;
  // The board's #clone-repository: it opens the Clone dialog (Ctrl+Shift+O).
  onClone: (from: HTMLElement) => void;
  onRefresh: () => void;
  onSettings: () => void;
}

export function createHeader(handlers: HeaderHandlers) {
  const repoName = h("span", { class: "caption", id: "repo-name" }, "No repository open");
  const environment = h("span", { class: "environment", id: "title-environment", hidden: true },
    terminalIcon(), h("span", { id: "repo-env" }));
  const open = h("button", {
    type: "button", id: "open-repository", class: "control", "aria-label": "Open repository", "aria-haspopup": "dialog",
    "aria-controls": "open-repository-dialog", "aria-keyshortcuts": "Control+O", title: "Open repository (Ctrl+O)",
    onclick: (event: Event) => {
      if (event.currentTarget instanceof HTMLElement) handlers.onOpen(event.currentTarget);
    },
  }, folderIcon(), h("span", { class: "global-label" }, "Open"));
  const clone = h("button", {
    type: "button", id: "clone-repository", class: "control", "aria-label": "Clone repository", "aria-haspopup": "dialog",
    "aria-controls": "clone-repository-dialog", "aria-keyshortcuts": "Control+Shift+O", title: "Clone repository (Ctrl+Shift+O)",
    onclick: (event: Event) => {
      if (event.currentTarget instanceof HTMLElement) handlers.onClone(event.currentTarget);
    },
  }, downloadIcon(), h("span", { class: "global-label" }, "Clone"));
  // The board's title-bar Settings control (#settings-link): it opens the Settings overlay, also with Ctrl+,.
  const settings = h("button", {
    type: "button", id: "settings-link", class: "control", "aria-haspopup": "dialog", "aria-controls": "settings",
    "aria-label": "Settings", "aria-keyshortcuts": "Control+,", title: "Settings (Ctrl+,)", onclick: handlers.onSettings,
  }, settingsIcon(), h("span", { class: "global-label" }, "Settings"));
  // The board's title bar is a row inside the header band, which owns the repository strip too (S11).
  const element = h("div", { class: "titlebar" },
    h("div", { class: "identity" }, h("h1", { class: "brand" }, "EvolGit"), repoName, environment),
    h("div", { class: "global-actions" },
      open,
      clone,
      h("button", { type: "button", class: "control outline", onclick: handlers.onRefresh }, "Refresh ", h("kbd", {}, "F5")),
      settings));
  return {
    element,
    // The board hides the title bar's caption while no repository tab is open; #repo-empty says it in its place.
    setRepository(name: string | undefined) {
      repoName.hidden = name === undefined;
      repoName.textContent = name ?? "";
    },
    // The environment that serves the open repository ("Windows", "Linux" or "WSL · <distro>").
    setEnvironment(label: string | undefined) {
      environment.hidden = label === undefined;
      const text = environment.querySelector("#repo-env");
      if (text) text.textContent = label ?? "";
    },
    openButton: open,
    cloneButton: clone,
    settingsButton: settings,
  };
}
