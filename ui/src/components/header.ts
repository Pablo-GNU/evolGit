import { h } from "../dom";

export interface HeaderHandlers {
  onPick: () => void;
  onOpenPath: (path: string) => void;
  onRefresh: () => void;
}

export function createHeader(handlers: HeaderHandlers) {
  const repoName = h("span", { class: "caption", id: "repo-name" }, "No repository open");
  const input = h("input", {
    type: "text", id: "repo-path", class: "path-input mono", "aria-label": "Repository path",
    placeholder: "Paste a repository path", autocomplete: "off", spellcheck: "false",
  });
  const form = h("form", { class: "path-form" }, input,
    h("button", { type: "submit", class: "control primary", "aria-label": "Open path" }, "Open"));
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    handlers.onOpenPath(input.value);
  });
  const element = h("header", { class: "titlebar" },
    h("div", { class: "identity" }, h("h1", { class: "brand" }, "EvolGit"), repoName),
    h("div", { class: "global-actions" },
      h("button", { type: "button", class: "control outline", onclick: handlers.onPick }, "Open… ", h("kbd", {}, "Ctrl+O")),
      form,
      h("button", { type: "button", class: "control outline", onclick: handlers.onRefresh }, "Refresh ", h("kbd", {}, "F5"))));
  return {
    element,
    setRepository(name: string | undefined) { repoName.textContent = name ?? "No repository open"; },
    setPath(path: string) { input.value = path; },
  };
}
