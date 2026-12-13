import { checkIcon, fill, h, infoIcon } from "../dom";
import type { CommitsModel } from "../view/commits";

const svgNs = "http://www.w3.org/2000/svg";

// The graph cell of the board's Working tree row: no lane lines (there is no history here) and the "local" dot, on lane 1 as the board draws it.
function graph() {
  const svg = document.createElementNS(svgNs, "svg");
  svg.setAttribute("viewBox", "0 0 46 40");
  svg.setAttribute("preserveAspectRatio", "none");
  return h("span", { class: "graph", "aria-hidden": "true" }, svg, h("span", { class: "dot lane-1 local" }));
}

// The Commits column of design/evolgit-desktop/01-workbench.html, reduced to what slice 3 has (Q7): the Working tree
// row and the trigger. `onOpen` is the hook where T9 plugs the composer; this component never opens anything itself.
export function createCommitsColumn(onOpen: (opener: HTMLElement) => void) {
  const summary = h("span", {});
  const row = h("li", { "data-revision": "working" },
    h("button", { type: "button", class: "revision", id: "revision-0", "aria-pressed": "true" },
      graph(),
      h("span", { class: "revision-content" },
        h("span", { class: "revision-title" }, "Working tree"),
        h("span", { class: "revision-meta muted" }, summary))));
  const staged = h("span", { class: "commit-count", id: "commit-staged" });
  const draft = h("p", { id: "commit-draft", class: "meta" }, "No message yet");
  const open = h("button", {
    type: "button", class: "control primary", id: "commit-open", "aria-haspopup": "dialog",
    "aria-controls": "commit-composer", "aria-keyshortcuts": "Control+Enter", title: "Ctrl+Enter",
    onclick: () => onOpen(open),
  }, "Commit…");
  const trigger = h("div", { class: "commit-dock", id: "commit-trigger", hidden: true }, staged, draft, open);
  const element = h("section", { class: "history", id: "repository-history", "aria-labelledby": "history-heading", hidden: true },
    h("div", { class: "pane-label" }, h("h2", { id: "history-heading" }, "Commits")),
    h("ol", { id: "revisions", class: "revision-list" }, row),
    trigger);

  function render(model: CommitsModel | undefined, staging = false) {
    open.setAttribute("aria-disabled", String(staging));
    element.hidden = !model;
    summary.textContent = model?.summary ?? "";
    trigger.hidden = !model?.trigger;
    const view = model?.trigger;
    if (!view) return;
    fill(staged, view.staged.icon === "check" ? checkIcon() : infoIcon(), view.staged.text);
    draft.textContent = view.draft.text;
    draft.title = view.draft.title;
    draft.classList.toggle("meta", view.draft.placeholder);
  }
  return { element, render, trigger, opener: open };
}
