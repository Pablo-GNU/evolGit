import { h, settingsIcon, terminalIcon } from "../dom";

export interface HeaderHandlers {
  onPick: () => void;
  onOpenPath: (path: string) => void;
  onRefresh: () => void;
  onSettings: () => void;
}

export function createHeader(handlers: HeaderHandlers) {
  const repoName = h("span", { class: "caption", id: "repo-name" }, "No repository open");
  const input = h("input", {
    type: "text", id: "repo-path", class: "path-input mono", "aria-label": "Repository path",
    placeholder: "Paste a repository path", autocomplete: "off", spellcheck: "false",
  });
  const environment = h("span", { class: "environment", id: "title-environment", hidden: true },
    terminalIcon(), h("span", { id: "repo-env" }));
  // The board's title-bar Settings control (#settings-link): it opens the Settings overlay, also with Ctrl+,.
  const settings = h("button", {
    type: "button", id: "settings-link", class: "control", "aria-haspopup": "dialog", "aria-controls": "settings",
    "aria-label": "Settings", "aria-keyshortcuts": "Control+,", title: "Settings (Ctrl+,)", onclick: handlers.onSettings,
  }, settingsIcon(), h("span", { class: "global-label" }, "Settings"));
  const form = h("form", { class: "path-form" }, input,
    h("button", { type: "submit", class: "control primary", "aria-label": "Open path" }, "Open"));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    handlers.onOpenPath(input.value);
  });
  const element = h("header", { class: "titlebar" },
    h("div", { class: "identity" }, h("h1", { class: "brand" }, "EvolGit"), repoName, environment),
    h("div", { class: "global-actions" },
      h("button", { type: "button", class: "control outline", onclick: handlers.onPick }, "Open… ", h("kbd", {}, "Ctrl+O")),
      form,
      h("button", { type: "button", class: "control outline", onclick: handlers.onRefresh }, "Refresh ", h("kbd", {}, "F5")),
      settings));
  return {
    element,
    setRepository(name: string | undefined) { repoName.textContent = name ?? "No repository open"; },
    // The environment that serves the open repository ("Windows", "Linux" or "WSL · <distro>").
    setEnvironment(label: string | undefined) {
      environment.hidden = label === undefined;
      const text = environment.querySelector("#repo-env");
      if (text) text.textContent = label ?? "";
    },
    settingsButton: settings,
    setPath(path: string) { input.value = path; },
  };
}
