import { createEnableDialog } from "./components/enable-dialog";
import { createEnvironmentsView } from "./components/environments";
import { createSettings } from "./components/settings";
import { createHeader } from "./components/header";
import { createMainPanel } from "./components/main-panel";
import { createSidebar } from "./components/sidebar";
import { renderError, renderLocationBanners } from "./components/banners";
import { h } from "./dom";
import { ipc } from "./ipc";
import { parseIpcError } from "./ipc/guards";
import type { IpcError, RepositoryDto, WorktreeDto } from "./ipc/types";
import { environmentLabel } from "./view/environments";
import { changeSummary } from "./view/status";
import { errorMessage, locationBanners } from "./view/messages";
import { directoryName, initialSelection, worktreeItems } from "./view/worktrees";

export function startApp(root: HTMLElement) {
  let repository: RepositoryDto | undefined;
  let worktrees: WorktreeDto[] = [];
  let selected: string | undefined;
  let opening = false;
  // Distributions known to be enabled (from the environments view), for the repository notes.
  let enabledDistros: string[] = [];
  // Stale-response guards: a newer open/refresh supersedes list work; any newer status request supersedes status work.
  let listEpoch = 0;
  let statusEpoch = 0;

  const header = createHeader({
    onPick: () => void pick(),
    onOpenPath: (path) => void open(path),
    onRefresh: () => void refresh(),
    onSettings: () => settings.toggle(header.settingsButton),
  });
  const sidebar = createSidebar((key) => void select(key));
  const panel = createMainPanel();
  const locations = h("section", { class: "banners", "aria-label": "Notices" });
  const errors = h("div", { class: "banners" });
  const dialog = createEnableDialog();
  const environments = createEnvironmentsView({
    api: ipc,
    ask: (plan, purpose, opener) => dialog.ask(plan, purpose, opener),
    onEntries: (entries) => {
      enabledDistros = entries.filter((entry) => entry.kind === "wsl" && entry.enabled).map((entry) => entry.name);
      renderNotes();
    },
  });
  const settings = createSettings({ section: environments.element, onOpen: () => void environments.refresh() });
  const workspace = h("div", { class: "workspace" }, sidebar.element, panel.element);
  const live = h("p", { id: "status", class: "statusbar", role: "status", "aria-live": "polite" });
  root.replaceChildren(
    header.element, locations, errors, workspace, live, settings.element, dialog.element);

  const announce = (text: string) => { live.textContent = text; };
  const renderNotes = () => {
    renderLocationBanners(
      locations,
      repository ? locationBanners(repository.warnings, repository.environment, enabledDistros) : [],
      (opener) => settings.open(opener, true));
  };
  const dismissError = () => renderError(errors, undefined, dismissError);
  function showError(error: IpcError, path?: string) {
    renderError(errors, errorMessage(error, path), dismissError);
  }
  const renderSidebar = () => sidebar.render({
    items: worktreeItems(worktrees, selected), loading: opening, hasRepository: repository !== undefined,
  });
  const titleOf = (raw: string | undefined) =>
    worktreeItems(worktrees, raw).find((item) => item.key === raw)?.title ?? "worktree";

  async function loadStatus(prefix: string) {
    const current = repository;
    const key = selected;
    if (!current || !key) {
      panel.render(current ? { kind: "message", title: "No worktree selected" } : { kind: "empty" });
      return;
    }
    const epoch = ++statusEpoch;
    panel.render({ kind: "message", title: "Reading changes…" });
    const result = await ipc.worktreeStatus(current.id, key);
    if (epoch !== statusEpoch || current !== repository || key !== selected) return;
    if (!result.ok) {
      showError(result.error, current.root.display);
      panel.render({ kind: "message", title: "Changes unavailable", detail: titleOf(key) });
      announce(prefix.trim());
      return;
    }
    panel.render({ kind: "status", status: result.value });
    announce(`${prefix}Showing ${titleOf(key)}: ${changeSummary(result.value)}`);
  }

  async function open(typed: string) {
    const path = typed.trim();
    if (!path) return;
    const epoch = ++listEpoch;
    statusEpoch++;
    dismissError();
    opening = true;
    renderSidebar();
    panel.render({ kind: "message", title: "Reading worktrees…" });
    const opened = await ipc.openRepository(path);
    if (epoch !== listEpoch) {
      if (opened.ok) void ipc.closeRepository(opened.value.id);
      return;
    }
    if (!opened.ok) {
      opening = false;
      showError(opened.error, path);
      renderSidebar();
      void loadStatus("");
      return;
    }
    const previous = repository;
    repository = opened.value;
    if (previous && previous.id !== repository.id) void ipc.closeRepository(previous.id);
    header.setRepository(directoryName(repository.root.display));
    header.setEnvironment(environmentLabel(repository.environment, repository.root.display));
    renderNotes();
    worktrees = [];
    selected = undefined;
    const listed = await ipc.listWorktrees(repository.id);
    if (epoch !== listEpoch) return;
    opening = false;
    if (!listed.ok) {
      showError(listed.error, path);
      renderSidebar();
      panel.render({ kind: "message", title: "Worktrees unavailable" });
      return;
    }
    worktrees = listed.value;
    selected = initialSelection(worktrees);
    renderSidebar();
    await loadStatus(`Opened ${directoryName(repository.root.display)}. `);
  }

  async function refresh() {
    const current = repository;
    if (!current || opening) return;
    const epoch = ++listEpoch;
    dismissError();
    const listed = await ipc.listWorktrees(current.id);
    if (epoch !== listEpoch || current !== repository) return;
    if (!listed.ok) {
      showError(listed.error, current.root.display);
      return;
    }
    worktrees = listed.value;
    if (!worktrees.some((item) => item.path.raw === selected)) selected = initialSelection(worktrees);
    renderSidebar();
    await loadStatus("Refreshed. ");
  }

  async function select(key: string) {
    if (!repository || key === selected || opening) return;
    selected = key;
    dismissError();
    renderSidebar();
    await loadStatus("");
  }

  async function pick() {
    try {
      const path = await ipc.pickFolder();
      if (path === null) return;
      header.setPath(path);
      await open(path);
    } catch (error) {
      try { showError(parseIpcError(error)); } catch { showError({ code: "internal_error", message: "Folder picker failed" }); }
    }
  }

  document.addEventListener("keydown", (event) => {
    if (event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey && !event.isComposing && event.key === ",") {
      // Ctrl+, opens and closes Settings, as on the board.
      event.preventDefault();
      if (!event.repeat) settings.toggle(header.settingsButton);
    } else if (event.key === "F5") {
      event.preventDefault();
      void refresh();
    } else if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "o") {
      event.preventDefault();
      void pick();
    } else if (event.key === "Escape" && errors.firstChild && !document.querySelector("dialog[open]")) {
      event.preventDefault();
      dismissError();
    }
  });

  renderSidebar();
  panel.render({ kind: "empty" });
}
