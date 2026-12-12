import { h } from "../dom";
import type { WorktreeItem } from "../view/worktrees";
import { rovingList } from "./roving";

export interface SidebarModel {
  items: WorktreeItem[];
  loading: boolean;
  hasRepository: boolean;
}

// Builds the persistent list; render() redraws rows and keeps keyboard focus inside the list.
export function createSidebar(onSelect: (key: string) => void) {
  const list = h("ul", { class: "worktree-list", role: "listbox", "aria-labelledby": "worktrees-label" });
  const note = h("p", { class: "muted note" });
  const roving = rovingList(list, "[role=option]", (item) => onSelect(item.dataset.key ?? ""));
  list.addEventListener("click", (event) => {
    const item = event.target instanceof Element ? event.target.closest<HTMLElement>("[role=option]") : null;
    if (item) onSelect(item.dataset.key ?? "");
  });
  const element = h("aside", { class: "sidebar" },
    h("h2", { class: "rail-label", id: "worktrees-label" }, "Worktrees"), note, list);

  function render(model: SidebarModel) {
    const hadFocus = list.contains(document.activeElement);
    note.textContent = model.loading ? "Reading worktrees…"
      : model.items.length === 0 ? (model.hasRepository ? "No worktrees" : "No repository open") : "";
    list.setAttribute("aria-busy", String(model.loading));
    list.replaceChildren(...(model.loading ? [] : model.items.map((item) =>
      h("li", {
        role: "option", class: "worktree", "data-key": item.key, tabindex: "-1",
        "aria-selected": String(item.selected), title: item.pathDisplay,
      },
        h("span", { class: "worktree-title" }, item.title),
        h("span", { class: "badges" }, ...item.badges.map((badge) =>
          h("span", { class: `badge badge-${badge.id}`, title: badge.description }, badge.label))),
        h("span", { class: "path mono" }, item.pathDisplay)))));
    const selected = list.querySelector<HTMLElement>("[aria-selected=true]") ?? undefined;
    roving.sync(selected);
    if (hadFocus) (selected ?? list.querySelector<HTMLElement>("[tabindex='0']"))?.focus();
  }
  return { element, render };
}
