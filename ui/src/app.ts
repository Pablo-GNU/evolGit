import { createCommitComposer } from "./components/commit-composer";
import { createCommitsColumn } from "./components/commits";
import { createEnableDialog } from "./components/enable-dialog";
import { createEnvironmentsView } from "./components/environments";
import { createCommitSettingsGroup } from "./components/commit-settings";
import { createSettings } from "./components/settings";
import { createHeader } from "./components/header";
import { createMainPanel, type PanelModel } from "./components/main-panel";
import { createCloneDialog } from "./components/clone-dialog";
import { createCloseDialog } from "./components/close-dialog";
import { createHostKeyDialog } from "./components/host-key-dialog";
import { createOpenDialog } from "./components/open-dialog";
import { createRepoTabs } from "./components/repo-tabs";
import { createSidebar } from "./components/sidebar";
import { renderError, renderLocationBanners } from "./components/banners";
import { downloadIcon, folderIcon, h, repoIcon } from "./dom";
import { createWriteGuard, installInputGate, type WriteGuard } from "./guard";
import { ipc } from "./ipc";
import type { CommitContextDto, IpcError, PathDto, RepositoryDto, WorktreeDto, WorktreeStatusDto } from "./ipc/types";
import { environmentLabel } from "./view/environments";
import { changeSummary, changedPaths } from "./view/status";
import { commitContextErrorBanner, commitsModel, isCommitShortcut, stagedLabel } from "./view/commits";
import { createStaging, type Staging } from "./view/staging";
import { bulkAction, createWorkingTree, type WorkingTree } from "./view/working-tree";
import { createCommitSettings, draftDefaults } from "./view/commit-settings";
import { createDraftStore } from "./view/drafts";
import { closeCopy, closedMessage, hasDraft } from "./view/close-dialog";
import { errorMessage, locationBanners, openErrorMessage } from "./view/messages";
import { createTabModel } from "./view/tabs";
import { directoryName, initialSelection, worktreeItems } from "./view/worktrees";

// One open repository and everything its tab keeps while another tab is shown (S6, D9): the environment is the
// repository's own, and the worktree, the changes, the commit context and what the panel says belong to this tab
// alone. Drafts stay keyed per repository in the draft store, so a tab gets its own draft back as slice 3 had it.
interface TabSession {
  repository: RepositoryDto;
  worktrees: WorktreeDto[];
  selected: string | undefined;
  shownStatus: WorktreeStatusDto | undefined;
  shownContext: CommitContextDto | undefined;
  stageSnapshot: string | undefined;
  panel: PanelModel;
  trees: Map<string, { tree: WorkingTree; staging: Staging }>;
  // The worktree list has answered for this tab: until it has, the sidebar says it is being read.
  listed: boolean;
  // A newer read of this tab's worktrees or status supersedes an older one.
  listEpoch: number;
  statusEpoch: number;
}

export function startApp(root: HTMLElement) {
  // The open repositories are tabs in the order they were opened (S4, D19); each owns one session, so switching
  // restores that tab exactly and never reuses another tab's state.
  const tabs = createTabModel<TabSession>();
  // A repository is being opened, cloned or read: the Open dialog waits for it (S13).
  let opening = false;
  // Distributions known to be enabled (from the environments view), for the repository notes.
  let enabledDistros: string[] = [];

  const sessionOf = (): TabSession | undefined => tabs.active()?.session;
  const newSession = (repository: RepositoryDto): TabSession => ({
    repository,
    worktrees: [],
    selected: undefined,
    shownStatus: undefined,
    shownContext: undefined,
    stageSnapshot: undefined,
    panel: { kind: "message", title: "Reading worktrees…" },
    trees: new Map(),
    listed: false,
    listEpoch: 0,
    statusEpoch: 0,
  });

  const header = createHeader({
    onOpen: (from) => void openDialog.open(from),
    onClone: (from) => void cloneDialog.open(from),
    onRefresh: () => void refresh(),
    onSettings: () => settings.toggle(header.settingsButton),
  });
  const repoTabs = createRepoTabs({
    onSelect: (id) => switchTo(id),
    // The close button, Delete on a focused tab and Ctrl+W all open the board's close confirmation (T13, D17).
    onClose: (id, trigger) => requestClose(id, trigger),
  });
  const sidebar = createSidebar((key) => void select(key));
  const panel = createMainPanel();
  // Drafts are in memory only; the composer writes them (D14).
  // The Commits settings, in memory for the session only (Q6): Settings writes them, the composer and new drafts read them.
  const commitSettings = createCommitSettings();
  const drafts = createDraftStore(() => draftDefaults(commitSettings.get()));
  // The write guards: the input gate sits on the whole document (M1); the cooldown and the pointer confirmation are the
  // composer's (M2, P2/P3).
  const guard: WriteGuard = { ...createWriteGuard(), fresh: installInputGate(document, window).fresh };
  const composer = createCommitComposer({
    api: ipc,
    drafts,
    settings: commitSettings.get,
    guard,
    onDraft: () => renderCommits(),
    onContext: (context) => {
      const session = sessionOf();
      if (session) void loadStatus(session, "", undefined, { context });
    },
    onCommitted: (outcome) => {
      // The staged set changed: read that tab's worktree again, then put focus back on the trigger it was hidden under.
      const session = sessionOf();
      if (!session) return;
      void loadStatus(session, `${outcome.announcement.replace(/\.$/, "")}. `).then(() => {
        if (!commits.trigger.hidden && document.activeElement === document.body) commits.opener.focus({ preventScroll: true });
      });
    },
    announce: (text) => announce(text),
  });
  const openComposer = (opener: HTMLElement): void => {
    const session = sessionOf();
    if (!session || !session.selected || !session.shownContext || session.trees.get(session.selected)?.staging.running()) return;
    composer.open(opener, { repositoryId: session.repository.id, worktreeRaw: session.selected, context: session.shownContext });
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
      renderNotes(sessionOf());
    },
  });
  const settings = createSettings({
    section: environments.element, git: createCommitSettingsGroup(commitSettings).element, onOpen: () => void environments.refresh(),
  });
  // Open is a dialog from slice 4 on (D1): it owns the path, checks it without opening anything and opens the
  // repository the check found. A successful Open adds a tab or focuses the tab that already has it (D2).
  const openDialog = createOpenDialog({
    api: ipc,
    // Every tab's repository, not only the one shown: a repository open in a background tab is an open tab too, so
    // its Recent row says so and goes to it (D2).
    open: () => tabs.list().map((tab) => tab.session.repository),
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
    // The destination already held that clone (T14): the board's "Open" shows it, or goes to its tab, like any Open.
    onOpenExisting: (path) => void open(path),
    onHostKey: (report, _source, environmentLabel) => hostKeyDialog.open(report, cloneDialog.retryButton, environmentLabel),
    onSettings: (from) => settings.open(from, true),
  });
  const workspace = h("div", {
    class: "workspace", id: "repo-workspace", role: "tabpanel", "aria-label": "Active repository",
  }, sidebar.element, commits.element, panel.element);
  // The board's empty state (#repo-empty): Open and Clone, shown instead of the workspace when no tab is open (S4).
  const emptyOpen = h("button", {
    type: "button", class: "control outline", id: "empty-open", "aria-haspopup": "dialog",
    "aria-controls": "open-repository-dialog",
    onclick: (event: Event) => {
      if (event.currentTarget instanceof HTMLElement) void openDialog.open(event.currentTarget);
    },
  }, folderIcon(), "Open repository");
  const emptyClone = h("button", {
    type: "button", class: "control outline", id: "empty-clone", "aria-haspopup": "dialog",
    "aria-controls": "clone-repository-dialog",
    onclick: (event: Event) => {
      if (event.currentTarget instanceof HTMLElement) void cloneDialog.open(event.currentTarget);
    },
  }, downloadIcon(), "Clone repository");
  const emptyIcon = repoIcon();
  emptyIcon.setAttribute("class", "icon muted");
  const empty = h("div", { class: "repo-empty", id: "repo-empty", hidden: true },
    emptyIcon, h("h2", {}, "No repository open"), h("div", { class: "tools" }, emptyOpen, emptyClone));
  // The close confirmation (T13): the tab, its draft and its strip entry go only after it, and close_repository
  // closes that one repository's handle — nothing is deleted from disk and no worktree is pruned (D3, S4).
  const closeDialog = createCloseDialog({
    api: ipc,
    guard,
    onClosed: (tabId) => closedTab(tabId),
    onFailed: (tabId, error) => {
      const session = tabs.list().find((tab) => tab.id === tabId)?.session;
      showError(error, session?.repository.root.display);
    },
  });
  // The board's <main class="repo-panel"> holds the workspace and its empty state, and is the app's main landmark.
  const repositoryPanel = h("main", { class: "repo-panel", "aria-label": "Git workbench" }, workspace, empty);
  const indexSummary = h("span", { id: "index-summary", class: "muted", hidden: true });
  const live = h("p", { id: "status", role: "status", "aria-live": "polite" });
  const statusbar = h("footer", { class: "statusbar" }, indexSummary, live);
  // The title bar and the repository strip share the board's header band.
  const headerBand = h("header", { class: "app-header" }, header.element, repoTabs.element);
  root.replaceChildren(
    headerBand, locations, errors, repositoryPanel, statusbar, settings.element, openDialog.element, cloneDialog.element,
    hostKeyDialog.element, closeDialog.element, dialog.element, composer.element);

  const announce = (text: string) => { live.textContent = text; };
  function renderNotes(session: TabSession | undefined) {
    renderLocationBanners(
      locations,
      session ? locationBanners(session.repository.warnings, session.repository.environment, enabledDistros) : [],
      (opener) => settings.open(opener, true));
  }
  const dismissError = () => renderError(errors, undefined, dismissError);
  function showError(error: IpcError, path?: string) {
    renderError(errors, errorMessage(error, path), dismissError);
  }
  const renderSidebar = () => {
    const session = sessionOf();
    sidebar.render({
      items: worktreeItems(session?.worktrees ?? [], session?.selected),
      loading: session !== undefined && !session.listed,
      hasRepository: session !== undefined,
    });
  };

  // The Working tree row shows while a worktree is selected; the trigger waits for the commit context.
  const renderCommits = () => {
    const session = sessionOf();
    const staging = session?.selected ? session.trees.get(session.selected)?.staging.running() : undefined;
    commits.render(session && session.selected
      ? commitsModel({
        ...(session.shownStatus && { status: session.shownStatus }), ...(session.shownContext && { context: session.shownContext }),
        draftSubject: drafts.get(session.repository.id).subject,
      })
      : undefined, staging);
    const total = session?.shownContext?.staged.counts.total;
    indexSummary.hidden = total === undefined;
    indexSummary.textContent = total === undefined ? "" : stagedLabel(total).text;
  };
  const renderPanel = (changedPath?: string) => {
    const session = sessionOf();
    const entry = session?.selected ? session.trees.get(session.selected) : undefined;
    panel.render(session ? session.panel : { kind: "empty" },
      entry && { ...entry, canStage: Boolean(session?.stageSnapshot) }, changedPath);
  };
  // Whatever belongs to the active tab's session and to no other tab.
  function renderSession() {
    renderSidebar();
    renderCommits();
    renderPanel();
  }
  // Whatever belongs to the tab strip rather than to one session: its selection, the header, the workspace and the
  // empty state (S4). Called only when the tabs or their selection change, so the strip never redraws under a read.
  function renderTabChrome() {
    const session = sessionOf();
    repoTabs.render(tabs.list().map((tab, index) => ({
      id: tab.id,
      name: directoryName(tab.session.repository.root.display),
      environment: environmentLabel(tab.session.repository.environment, tab.session.repository.root.display),
      selected: index === tabs.index(),
    })));
    header.setRepository(session ? directoryName(session.repository.root.display) : undefined);
    header.setEnvironment(session ? environmentLabel(session.repository.environment, session.repository.root.display) : undefined);
    renderNotes(session);
    workspace.hidden = session === undefined;
    empty.hidden = session !== undefined;
    if (session) workspace.setAttribute("aria-labelledby", `repo-tab-${tabs.index()}`);
    else workspace.removeAttribute("aria-labelledby");
  }
  // Puts the active tab on screen from its own session alone, and focuses its tab when the selection moved.
  function showActive(focusTab = false): void {
    dismissError();
    renderTabChrome();
    renderSession();
    if (!focusTab) return;
    const active = tabs.active();
    if (active) repoTabs.focus(active.id);
  }

  function titleOf(session: TabSession, raw: string | undefined): string {
    return worktreeItems(session.worktrees, raw).find((item) => item.key === raw)?.title ?? "worktree";
  }

  // Reads the worktrees of one session and selects its worktree; a newer read of that session supersedes this one.
  async function readWorktrees(session: TabSession): Promise<boolean> {
    const epoch = ++session.listEpoch;
    session.worktrees = [];
    session.selected = undefined;
    session.shownStatus = session.shownContext = session.stageSnapshot = undefined;
    session.listed = false;
    session.panel = { kind: "message", title: "Reading worktrees…" };
    if (session === sessionOf()) renderSession();
    const listed = await ipc.listWorktrees(session.repository.id);
    if (epoch !== session.listEpoch) return false;
    session.listed = true;
    if (!listed.ok) {
      session.panel = { kind: "message", title: "Worktrees unavailable" };
      if (session === sessionOf()) {
        showError(listed.error, session.repository.root.display);
        renderSession();
      }
      return false;
    }
    session.worktrees = listed.value;
    session.selected = initialSelection(session.worktrees);
    if (session === sessionOf()) renderSession();
    return true;
  }

  function treeFor(session: TabSession, key: string) {
    const existing = session.trees.get(key);
    if (existing) return existing;
    const target = { repositoryId: session.repository.id, worktreePathRaw: key };
    const selected = () => session.selected === key && tabs.list().some((tab) => tab.session === session);
    const displayed = () => selected() && session === sessionOf();
    const tree = createWorkingTree(target, ipc.worktreeDiff, (changedPath) => { if (displayed()) renderPanel(changedPath); });
    const staging = createStaging({
      target, write: ipc.worktreeStage, cooldown: guard.cooldown,
      snapshot: () => selected() ? session.stageSnapshot : undefined,
      bulk: () => bulkAction(tree.files()),
      refresh: async (status) => { if (selected()) await loadStatus(session, "", undefined, status ? { status } : {}); },
      changed: (announcement) => {
        if (!displayed()) return;
        renderCommits();
        renderPanel();
        if (announcement) announce(announcement);
      },
    });
    const entry = { tree, staging };
    session.trees.set(key, entry);
    return entry;
  }

  // The status returned by staging follows this same read path. Refresh the composer context without touching its draft.
  async function loadStatus(session: TabSession, prefix: string, said?: string, writeRefresh?: {
    status?: WorktreeStatusDto; context?: CommitContextDto;
  }) {
    const key = session.selected;
    const epoch = ++session.statusEpoch;
    const current = () => epoch === session.statusEpoch && key === session.selected;
    session.stageSnapshot = undefined;
    session.shownContext = writeRefresh?.context;
    if (!key) {
      session.shownStatus = undefined;
      session.panel = { kind: "message", title: "No worktree selected" };
      if (session === sessionOf()) renderSession();
      return;
    }
    const entry = treeFor(session, key);
    if (!writeRefresh) entry.staging.clear();
    // Keep an already visible tree in place through a refresh, so keyboard focus doesn't fall back to the page.
    if (session.shownStatus?.worktree.path.raw !== key) {
      session.shownStatus = undefined;
      session.panel = { kind: "message", title: "Reading changes…" };
    }
    if (session === sessionOf()) renderSession();
    // Take the token before reading the set the user can act on. Otherwise a change between the status read and
    // commitContext could silently authorize staging a path that was never shown. The write rechecks this token.
    const context = writeRefresh?.context ? { ok: true as const, value: writeRefresh.context } : await ipc.commitContext(session.repository.id, key);
    if (!current()) return;
    const result = await ipc.worktreeStatus(session.repository.id, key);
    if (!current()) return;
    // If the reread failed after a successful write, still show the observed write result, but don't authorize staging.
    const status = result.ok ? result.value : writeRefresh?.status;
    if (status) {
      session.shownStatus = status;
      session.panel = { kind: "status", status };
      session.stageSnapshot = context.ok && result.ok ? context.value.snapshotToken : undefined;
      session.shownContext = context.ok && result.ok ? context.value : undefined;
    } else {
      session.shownStatus = undefined;
      session.panel = { kind: "message", title: "Changes unavailable", detail: titleOf(session, key) };
    }
    const diffs = status && entry.tree.update(status);
    if (session === sessionOf()) {
      if (!result.ok) showError(result.error, session.repository.root.display);
      else if (!context.ok) {
        const notes = locationBanners(session.repository.warnings, session.repository.environment, enabledDistros);
        if (commitContextErrorBanner(context.error, notes)) showError(context.error, session.repository.root.display);
      }
      renderCommits();
      if (!status) renderPanel();
      if (!writeRefresh) announce(said ?? (status ? `${prefix}Showing ${titleOf(session, key)}: ${changeSummary(status)}` : prefix.trim()));
    }
    if (writeRefresh) await diffs;
  }

  // Selecting another tab restores that tab's own session (S6, D9) and focuses the tab the board would focus.
  function switchTo(id: string) {
    const index = tabs.list().findIndex((tab) => tab.id === id);
    if (index < 0) return;
    if (index !== tabs.index()) {
      tabs.focus(index);
      showActive(true);
      return;
    }
    repoTabs.focus(id);
  }

  function cycle(step: number) {
    if (!tabs.cycle(step)) return;
    showActive(true);
  }

  // The one close entry point the close button, Delete on a focused tab and Ctrl+W all call (D17). It opens the
  // board's #close-repository-dialog with that tab's own copy: the changed files it shows, a paused merge and the
  // draft it holds (S4, D18). Nothing closes until the confirmation's submit (S13).
  const requestClose = (tabId: string, trigger?: HTMLElement): void => {
    const tab = tabs.list().find((item) => item.id === tabId);
    if (!tab) return;
    const from = trigger ?? repoTabs.closeButton(tabId);
    if (!from) return;
    const status = tab.session.shownStatus;
    // The app's read model has no separate merge state: a paused merge is the selected worktree's unmerged entries,
    // which the panel already calls Merge conflicts. The line names that worktree's branch, as the board does.
    const merge = status && status.groups.conflicted.length > 0 && status.branch.head.kind === "named"
      ? status.branch.head.name
      : undefined;
    closeDialog.open(tabId, closeCopy({
      name: directoryName(tab.session.repository.root.display),
      changed: status ? changedPaths(status).size : 0,
      ...(merge !== undefined && { merge }),
      draft: hasDraft(drafts.get(tab.session.repository.id)),
    }), from);
  };

  // A confirmed close (T13): only that tab's handle, its draft and its strip entry go (D3, D18). The neighbour —
  // the next tab, else the previous one — is selected and focused, or the empty state takes focus on Open (S4).
  function closedTab(tabId: string): void {
    const index = tabs.list().findIndex((tab) => tab.id === tabId);
    if (index < 0) return;
    const session = tabs.list()[index]!.session;
    const name = directoryName(session.repository.root.display);
    drafts.clear(session.repository.id);
    const next = tabs.close(index);
    showActive();
    if (next) repoTabs.focus(next.id);
    else emptyOpen.focus({ preventScroll: true });
    announce(closedMessage(name));
  }

  async function open(typed: string) {
    const path = typed.trim();
    if (!path) return;
    dismissError();
    // Open waits until the repository it opened has been registered and its worktrees read (S13).
    opening = true;
    const opened = await ipc.openRepository(path);
    if (!opened.ok) {
      opening = false;
      // A refused Open speaks the Open flow's own words (the board's "Distribution not enabled"), never the commit
      // path's copy of the code the two flows share; every other banner of this view keeps showError's message.
      renderError(errors, openErrorMessage(opened.error, path), dismissError);
      return;
    }
    const existing = tabs.list().some((tab) => tab.id === opened.value.id);
    // Opening a repository that already has a tab focuses that tab and keeps it as it was (D2): the board's
    // "Go to tab" reads the tab, it does not read the repository again.
    const tab = tabs.open(opened.value.id, () => newSession(opened.value));
    showActive(true);
    const name = directoryName(opened.value.root.display);
    if (existing) {
      opening = false;
      announce(`Switched to ${name}. `);
      return;
    }
    // An Open of a repository the app already has registers nothing (D2); a new one is read now. Once its worktrees
    // are known the repository is open, and Open is free again while its status and commit context arrive.
    const listed = await readWorktrees(tab.session);
    opening = false;
    if (listed) await loadStatus(tab.session, `Opened ${name}. `);
  }

  // A clone the backend finished: the repository it wrote is registered already (D2), so its tab joins the strip and
  // the app says where it went, as the board's #feedback does.
  async function cloned(clone: RepositoryDto, destination: PathDto) {
    dismissError();
    const existing = tabs.list().some((tab) => tab.id === clone.id);
    const tab = tabs.open(clone.id, () => newSession(clone));
    showActive(true);
    const said = `Cloned ${directoryName(clone.root.display)} to ${destination.display}`;
    if (existing) {
      announce(said);
      return;
    }
    opening = true;
    const listed = await readWorktrees(tab.session);
    opening = false;
    if (listed) await loadStatus(tab.session, "", said);
  }

  async function refresh() {
    const session = sessionOf();
    if (!session || opening || (session.selected && session.trees.get(session.selected)?.staging.running())) return;
    dismissError();
    const epoch = ++session.listEpoch;
    const listed = await ipc.listWorktrees(session.repository.id);
    if (epoch !== session.listEpoch) return;
    if (!listed.ok) {
      if (session === sessionOf()) showError(listed.error, session.repository.root.display);
      return;
    }
    if (session.selected && session.trees.get(session.selected)?.staging.running()) return;
    session.worktrees = listed.value;
    if (!session.worktrees.some((item) => item.path.raw === session.selected)) {
      session.selected = initialSelection(session.worktrees);
    }
    if (session === sessionOf()) renderSidebar();
    await loadStatus(session, "Refreshed. ");
  }

  async function select(key: string) {
    const session = sessionOf();
    if (!session || key === session.selected || opening) return;
    session.selected = key;
    dismissError();
    renderSidebar();
    await loadStatus(session, "");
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
    } else if (event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey
      && (event.key === "PageUp" || event.key === "PageDown")) {
      // Alt+PageUp and Alt+PageDown switch tabs, as the board's global shortcut does (D8, D19).
      event.preventDefault();
      if (!event.repeat) cycle(event.key === "PageUp" ? -1 : 1);
    } else if (event.ctrlKey && !event.altKey && !event.metaKey && !event.shiftKey && !event.isComposing
      && event.key.toLowerCase() === "w") {
      // Ctrl+W asks to close the current tab through the same entry point as Delete and the close button (D17).
      const active = tabs.active();
      if (!active) return;
      event.preventDefault();
      if (!event.repeat) requestClose(active.id);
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

  // The app starts with no tab open (D15): the board's empty state, never a stale repository.
  showActive();
}
