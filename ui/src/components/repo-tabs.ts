import { closeIcon, fill, h, repoIcon } from "../dom";
import { tabNavigation } from "../view/tabs";

// One repository open in the strip: its tab names the repository and its environment, and the selected one is the
// tab the app shows (design/evolgit-desktop/01-workbench.html #repo-tabs).
export interface RepoTabView {
  // The repository id, which is what the app switches and closes by.
  id: string;
  name: string;
  // "Windows", "Linux" or "WSL · <distro>", as the header's environment reads.
  environment: string;
  selected: boolean;
}

export interface RepoTabsHandlers {
  onSelect: (id: string) => void;
  // The one close entry point: the close button, Delete on a focused tab and Ctrl+W all call it (D17). `trigger`
  // is the control the confirmation returns focus to when it is cancelled.
  onClose: (id: string, trigger: HTMLElement) => void;
}

// The repository strip of design/evolgit-desktop/01-workbench.html: one line of tabs with horizontal scroll (D19),
// one tab and one adjacent close button per open repository, only the tabs in the tablist and one of them in the tab
// order. ArrowLeft/ArrowRight, Home/End and Delete are handled here; Alt+PageUp/Alt+PageDown are the app's
// document-level shortcut, because they are not the strip's (the board binds them globally too).
export function createRepoTabs(handlers: RepoTabsHandlers) {
  let views: RepoTabView[] = [];
  const tablist = h("div", {
    id: "repository-tablist", role: "tablist", "aria-label": "Open repositories",
    "aria-keyshortcuts": "Alt+PageUp Alt+PageDown",
  });
  const scroll = h("div", {
    id: "repo-tabs", class: "repo-tabs", title: "Switch tabs with Alt+PageUp or Alt+PageDown",
  }, tablist);
  const element = h("div", { id: "repo-strip", class: "repo-strip" }, scroll);

  const indexOf = (id: string): number => views.findIndex((view) => view.id === id);
  const itemOf = (index: number): HTMLElement | undefined => scroll.querySelectorAll<HTMLElement>(".repo-tab-item")[index];
  // The board scrolls the active tab into view and reveals a tab that receives focus (D19).
  const reveal = (index: number): void => itemOf(index)?.scrollIntoView({ block: "nearest", inline: "nearest" });

  // The board's #repo-tabs keydown: Delete asks to close the focused tab; the arrows and Home/End select another one.
  scroll.addEventListener("keydown", (event) => {
    const target = event.target;
    if (!(target instanceof HTMLElement)) return;
    if (event.altKey || event.ctrlKey || event.metaKey || event.shiftKey) return;
    const tab = target.closest<HTMLElement>("[role=tab]");
    if (!tab) return;
    const current = indexOf(tab.dataset.repoId ?? "");
    if (current < 0) return;
    if (event.key === "Delete") {
      event.preventDefault();
      if (!event.repeat) handlers.onClose(views[current]!.id, tab);
      return;
    }
    const next = tabNavigation(event.key, current, views.length);
    if (next === undefined) return;
    event.preventDefault();
    handlers.onSelect(views[next]!.id);
  });
  // A tab reached from the keyboard is revealed even when the strip had scrolled it out of sight.
  scroll.addEventListener("focusin", (event) => {
    if (!(event.target instanceof HTMLElement)) return;
    event.target.closest<HTMLElement>(".repo-tab-item")?.scrollIntoView({ block: "nearest", inline: "nearest" });
  });

  function render(next: RepoTabView[]): void {
    views = next;
    const items = next.map((view, index) => {
      const icon = repoIcon();
      icon.setAttribute("class", view.selected ? "icon accent" : "icon muted");
      const tab = h("button", {
        type: "button", id: `repo-tab-${index}`, class: "repo-tab", role: "tab", "aria-controls": "repo-workspace",
        "aria-selected": String(view.selected), tabindex: view.selected ? "0" : "-1",
        "aria-keyshortcuts": "Control+W Delete", title: `${view.name} · Ctrl+W or Delete to close tab`,
        "data-repo-id": view.id, onclick: () => handlers.onSelect(view.id),
      },
        icon,
        h("strong", {}, view.name),
        h("span", { class: "meta" }, view.environment),
        // The board's not-found badge belongs to row 9; it is rendered as the board draws it and stays hidden until
        // the app knows a repository is missing (S7, D10).
        h("span", { class: "repo-not-found", hidden: true }, "Not found"));
      // Only tabs are in the tablist: the close button is an adjacent control, as the board has it.
      const close = h("button", {
        type: "button", id: `repo-close-${index}`, class: "control repo-tab-close", tabindex: view.selected ? "0" : "-1",
        "aria-label": `Close ${view.name}`, title: `Close ${view.name}`,
        "aria-haspopup": "dialog", "aria-controls": "close-repository-dialog", "data-repo-id": view.id,
        onclick: (event: Event) => {
          if (event.currentTarget instanceof HTMLElement) handlers.onClose(view.id, event.currentTarget);
        },
      }, closeIcon());
      return h("div", { class: "repo-tab-item", "data-repo-id": view.id }, tab, close);
    });
    fill(scroll, tablist, ...items);
    // The items are the tablist's siblings, so the tablist owns them by id, as the board's aria-owns does.
    if (items.length === 0) tablist.removeAttribute("aria-owns");
    else tablist.setAttribute("aria-owns", next.map((_, index) => `repo-tab-${index}`).join(" "));
    element.hidden = next.length === 0;
    // The active tab is scrolled into view whenever the selection changes.
    const selected = next.findIndex((view) => view.selected);
    if (selected >= 0) reveal(selected);
  }

  // Focuses the tab of a repository, revealing it: the board's switchRepo focuses the tab it selected.
  function focus(id: string): void {
    const index = indexOf(id);
    if (index < 0) return;
    scroll.querySelector<HTMLElement>(`#repo-tab-${index}`)?.focus({ preventScroll: true });
    reveal(index);
  }

  // The close button of a repository's tab: Ctrl+W asks through the same control the board defaults to.
  function closeButton(id: string): HTMLElement | undefined {
    const index = indexOf(id);
    if (index < 0) return undefined;
    return scroll.querySelector<HTMLElement>(`#repo-close-${index}`) ?? undefined;
  }

  return { element, render, focus, closeButton };
}
