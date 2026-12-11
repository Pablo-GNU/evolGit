import { createCommitComposer } from "./components/commit-composer";
import { createCommitsColumn } from "./components/commits";
import { createEnableDialog } from "./components/enable-dialog";
import { createEnvironmentsView } from "./components/environments";
import { createCommitSettingsGroup } from "./components/commit-settings";
import { createSettings } from "./components/settings";
import { createHeader } from "./components/header";
import { createMainPanel } from "./components/main-panel";
import { createCloneDialog } from "./components/clone-dialog";
import { createHostKeyDialog } from "./components/host-key-dialog";
import { createOpenDialog } from "./components/open-dialog";
import { createSidebar } from "./components/sidebar";
import { renderError, renderLocationBanners } from "./components/banners";
import { h } from "./dom";
import { createWriteGuard, installInputGate, type WriteGuard } from "./guard";
import { ipc } from "./ipc";
import type { CommitContextDto, IpcError, PathDto, RepositoryDto, WorktreeDto, WorktreeStatusDto } from "./ipc/types";
import { environmentLabel } from "./view/environments";
import { changeSummary } from "./view/status";
import { commitContextErrorBanner, commitsModel, isCommitShortcut } from "./view/commits";
import { createCommitSettings, draftDefaults } from "./view/commit-settings";
import { createDraftStore } from "./view/drafts";
import { errorMessage, locationBanners, openErrorMessage } from "./view/messages";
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
    onOpen: (from) => void openDialog.open(from),
    onClone: (from) => void cloneDialog.open(from),
    onRefresh: () => void refresh(),
    onSettings: () => settings.toggle(header.settingsButton),
  });
  const sidebar = createSidebar((key) => void select(key));
  const panel = createMainPanel();
  // Drafts are in memory only; the composer writes them (D14).
  // The Commits settings, in memory for the session only (Q6): Settings writes them, the composer and new drafts read them.
  const commitSettings = createCommitSettings();
  const drafts = createDraftStore(() => draftDefaults(commitSettings.get()));
  // What the Commits column shows for the selected worktree: its status and the commit context the composer opens with.
  let shownStatus: WorktreeStatusDto | undefined;
  let shownContext: CommitContextDto | undefined;
  // The write guards: the input gate sits on the whole document (M1); the cooldown and the pointer confirmation are the
  // composer's (M2, P2/P3).
  const guard: WriteGuard = { ...createWriteGuard(), fresh: installInputGate(document, window).fresh };
  const composer = createCommitComposer({
    api: ipc,
    drafts,
    settings: commitSettings.get,
    guard,
    onDraft: () => renderCommits(),
    onContext: (context) => { shownContext = context; renderCommits(); },
    onCommitted: (outcome) => {
      // The staged set changed: read the worktree again, then put focus back on the trigger it was hidden under.
      void loadStatus(`${outcome.announcement.replace(/\.$/, "")}. `).then(() => {
        if (!commits.trigger.hidden && document.activeElement === document.body) commits.opener.focus({ preventScroll: true });
      });
    },
    announce: (text) => announce(text),
  });
  const openComposer = (opener: HTMLElement): void => {
    if (!repository || !selected || !shownContext) return;
    composer.open(opener, { repositoryId: repository.id, worktreeRaw: selected, context: shownContext });
  };
  const commits = createCommitsColumn(openComposer);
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
  const settings = createSettings({
    section: environments.element, git: createCommitSettingsGroup(commitSettings).element, onOpen: () => void environments.refresh(),
  });
  // Open is a dialog from slice 4 on (D1): it owns the path, checks it without opening anything and opens the
  // repository the check found. The tab strip and the close confirmation are T12 and T13, so this view still shows
  // one repository and app.ts still closes the previous one on a new Open (T12 replaces that).
  const openDialog = createOpenDialog({
    api: ipc,
    current: () => repository,
    busy: () => opening,
    onOpen: (path) => void open(path),
    onEnableSettings: (from) => settings.open(from, true),
  });
  // Clone is its own dialog with its own control and shortcut (D1): it checks the destination without writing
  // anything, streams the clone's progress and keeps every input when the clone fails or is stopped.
  // The host-key confirmation (T11) opens over it from a failed SSH clone; accepting writes the exact key it showed
  // and continues that clone, rejecting leaves the failed clone retryable.
  let cloneDialog: ReturnType<typeof createCloneDialog>;
  const hostKeyDialog = createHostKeyDialog({
    api: ipc,
    guard,
    onAccepted: () => cloneDialog.hostKeyAccepted(),
    onRejected: () => cloneDialog.hostKeyRejected(),
    onWriteFailed: (_report, error) => cloneDialog.hostKeyWriteFailed(error),
  });
  cloneDialog = createCloneDialog({
    api: ipc,
    cooldown: guard.cooldown,
    onCloned: (clone, destination) => void cloned(clone, destination),
    onHostKey: (report, _source, environmentLabel) => hostKeyDialog.open(report, cloneDialog.retryButton, environmentLabel),
    onSettings: (from) => settings.open(from, true),
  });
  const workspace = h("div", { class: "workspace" }, sidebar.element, commits.element, panel.element);
  const live = h("p", { id: "status", class: "statusbar", role: "status", "aria-live": "polite" });
  root.replaceChildren(
    header.element, locations, errors, workspace, live, settings.element, openDialog.element, cloneDialog.element,
    hostKeyDialog.element, dialog.element, composer.element);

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

  // The Working tree row shows while a worktree is selected; the trigger waits for the commit context.
  const renderCommits = () => {
    commits.render(repository && selected
      ? commitsModel({
        ...(shownStatus && { status: shownStatus }), ...(shownContext && { context: shownContext }),
        draftSubject: drafts.get(repository.id).subject,
      })
      : undefined);
  };

  async function loadStatus(prefix: string, said?: string) {
    const current = repository;
    const key = selected;
    shownStatus = shownContext = undefined;
    if (!current || !key) {
      panel.render(current ? { kind: "message", title: "No worktree selected" } : { kind: "empty" });
      renderCommits();
      return;
    }
    const epoch = ++statusEpoch;
    panel.render({ kind: "message", title: "Reading changes…" });
    renderCommits();
    const result = await ipc.worktreeStatus(current.id, key);
    if (epoch !== statusEpoch || current !== repository || key !== selected) return;
    if (!result.ok) {
      showError(result.error, current.root.display);
      panel.render({ kind: "message", title: "Changes unavailable", detail: titleOf(key) });
      announce(said ?? prefix.trim());
      return;
    }
    panel.render({ kind: "status", status: result.value });
    shownStatus = result.value;
    renderCommits();
    announce(said ?? `${prefix}Showing ${titleOf(key)}: ${changeSummary(result.value)}`);
    const context = await ipc.commitContext(current.id, key);
    if (epoch !== statusEpoch || current !== repository || key !== selected) return;
    if (!context.ok) {
      const notes = locationBanners(current.warnings, current.environment, enabledDistros);
      if (commitContextErrorBanner(context.error, notes)) showError(context.error, current.root.display);
      return;
    }
    shownContext = context.value;
    renderCommits();
  }

  // The header, the notes and the worktrees of the repository the app shows now. Open and Clone both end here: the
  // backend registers the repository (D2) and this puts it on screen. False when the worktrees could not be read.
  async function showRepository(epoch: number): Promise<boolean> {
    const shown = repository;
    if (!shown) return false;
    header.setRepository(directoryName(shown.root.display));
    header.setEnvironment(environmentLabel(shown.environment, shown.root.display));
    renderNotes();
    worktrees = [];
    selected = undefined;
    shownStatus = shownContext = undefined;
    renderCommits();
    panel.render({ kind: "message", title: "Reading worktrees…" });
    renderSidebar();
    const listed = await ipc.listWorktrees(shown.id);
    if (epoch !== listEpoch) return false;
    opening = false;
    if (!listed.ok) {
      showError(listed.error, shown.root.display);
      renderSidebar();
      panel.render({ kind: "message", title: "Worktrees unavailable" });
      return false;
    }
    worktrees = listed.value;
    selected = initialSelection(worktrees);
    renderSidebar();
    return true;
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
      // A refused Open speaks the Open flow's own words (the board's "Distribution not enabled"), never the commit
      // path's copy of the code the two flows share; every other banner of this view keeps showError's message.
      renderError(errors, openErrorMessage(opened.error, path), dismissError);
      renderSidebar();
      void loadStatus("");
      return;
    }
    const previous = repository;
    repository = opened.value;
    if (previous && previous.id !== repository.id) void ipc.closeRepository(previous.id);
    // An Open of a repository the app already has registers nothing (D2): the board calls that "Switched to".
    const verb = opened.value.outcome === "alreadyOpen" ? "Switched to" : "Opened";
    if (await showRepository(epoch)) await loadStatus(`${verb} ${directoryName(repository.root.display)}. `);
  }

  // A clone the backend finished: the repository it wrote is registered already (D2), so the app shows it and says
  // where it went, as the board's #feedback does. Closing the previous one is the single-tab behaviour T12 replaces.
  async function cloned(clone: RepositoryDto, destination: PathDto) {
    const epoch = ++listEpoch;
    statusEpoch++;
    dismissError();
    opening = true;
    const previous = repository;
    repository = clone;
    if (previous && previous.id !== clone.id) void ipc.closeRepository(previous.id);
    if (!(await showRepository(epoch))) return;
    await loadStatus("", `Cloned ${directoryName(clone.root.display)} to ${destination.display}`);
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

  document.addEventListener("keydown", (event) => {
    // The composer is modal: the app's shortcuts stay inert behind it, and Ctrl+Enter is the composer's own.
    if (composer.isOpen) return;
    // So are the acquisition dialogs: the board keeps every repository shortcut inert while one asks for a repository.
    if (openDialog.isOpen || cloneDialog.isOpen) return;
    if (event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey && !event.isComposing && event.key === ",") {
      // Ctrl+, opens and closes Settings, as on the board.
      event.preventDefault();
      if (!event.repeat) settings.toggle(header.settingsButton);
    } else if (isCommitShortcut(event)) {
      // Ctrl+Enter opens the composer while the trigger shows, as on the board; never over another dialog.
      if (commits.trigger.hidden || document.querySelector("dialog[open]")) return;
      event.preventDefault();
      if (!event.repeat) openComposer(commits.opener);
    } else if (event.key === "F5") {
      event.preventDefault();
      void refresh();
    } else if (event.ctrlKey && !event.altKey && !event.metaKey && !event.isComposing && event.key.toLowerCase() === "o") {
      // Ctrl+Shift+O clones and Ctrl+O opens (D1): Open ran the folder picker before slice 4.
      event.preventDefault();
      if (!event.repeat) {
        if (event.shiftKey) void cloneDialog.open(header.cloneButton);
        else void openDialog.open(header.openButton);
      }
    } else if (event.key === "Escape" && errors.firstChild && !document.querySelector("dialog[open]")) {
      event.preventDefault();
      dismissError();
    }
  });

  renderSidebar();
  panel.render({ kind: "empty" });
}
