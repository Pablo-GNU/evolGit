import { alertIcon, checkIcon, closeIcon, fill, h, infoIcon } from "../dom";
import type { IpcClient } from "../ipc/client";
import type { CommitContextDto, CommitEventDto } from "../ipc/types";
import { avatarBadge } from "../view/avatar";
import { isCommitShortcut } from "../view/commits";
import {
  commitBlocked, commitOutcome, commitPlan, errorOutcome, parseCoAuthor, stagedRows, subjectCounter, type CommitOutcome,
} from "../view/composer";
import type { CommitDraft, DraftStore } from "../view/drafts";
import { errorMessage } from "../view/messages";

export interface ComposerSession { repositoryId: string; worktreeRaw: string; context: CommitContextDto }

export interface ComposerDeps {
  api: Pick<IpcClient, "commitContext" | "commitPreview" | "commit" | "cancelCommit">;
  drafts: DraftStore;
  // The draft changed: the trigger shows its subject.
  onDraft: () => void;
  // The staged changes were read again (a stale snapshot): the Commits column shows the new count.
  onContext: (context: CommitContextDto) => void;
  // A commit went through; the draft is already cleared and the editor closed.
  onCommitted: (outcome: CommitOutcome) => void;
  // A message for the page's live region, used when the modal is not open to carry it.
  announce: (text: string) => void;
}

interface Run { session: ComposerSession; operationId?: string; stopping: boolean }

const coAuthorFormat = "Enter a name and email: Name <email>.";
// The preview's command does not depend on the message, and the preview refuses an empty one: it is asked for with this
// stand-in and only its command is shown. The typed message is never sent to the preview.
const previewSubject = "Preview";

// The modal #commit-composer of design/evolgit-desktop/01-workbench.html: Message, Staged changes, the Command disclosure,
// Cancel and the primary button. The Commit group, Signing, Advanced, hook states and the write guards come with T10–T13.
export function createCommitComposer(deps: ComposerDeps) {
  const { api, drafts } = deps;
  let session: ComposerSession | undefined;
  let opener: HTMLElement | undefined;
  let running: Run | undefined;
  let outcome: CommitOutcome | undefined;
  let progress: string | undefined;
  let invalidCoAuthor = false;
  let previewEpoch = 0;

  const subject = h("input", {
    type: "text", id: "commit-message", "aria-required": "true", "aria-describedby": "commit-length", autocomplete: "off",
    oninput: () => edit((draft) => { draft.subject = subject.value; }),
  });
  const length = h("p", { id: "commit-length" });
  const body = h("textarea", { id: "commit-body", rows: "10", oninput: () => edit((draft) => { draft.body = body.value; }) });
  const coAuthor = h("input", {
    id: "commit-coauthor", type: "text", placeholder: "Name <email>", "aria-describedby": "commit-coauthor-error", autocomplete: "off",
    oninput: () => { invalidCoAuthor = false; edit((draft) => { draft.coAuthorInput = coAuthor.value; }); },
  });
  const addCoAuthorButton = h("button", { type: "button", class: "control outline", id: "commit-add-coauthor", onclick: () => addCoAuthor() }, "Add co-author");
  const coAuthorError = h("p", { class: "status-note", id: "commit-coauthor-error", hidden: true }, alertIcon(), coAuthorFormat);
  const coAuthors = h("div", { id: "commit-coauthors", onclick: (event: Event) => removeCoAuthor(event) });
  const stagedNote = h("p", { class: "meta", id: "commit-staged-note", hidden: true });
  const stagedList = h("ul", { id: "commit-staged-list", "aria-labelledby": "commit-staged-title", hidden: true });

  const announcement = h("span", { class: "acquire-live", id: "commit-announcement", role: "status", "aria-atomic": "true" });
  const hookStatus = h("p", { class: "status-note", id: "commit-hook-status", hidden: true });
  const hookConsequence = h("p", { id: "commit-hook-consequence", hidden: true });
  const hookLog = h("pre", { id: "commit-hook-log", role: "log", "aria-label": "Output", "aria-live": "off", tabindex: "0" });
  const hooks = h("div", { id: "commit-hooks", hidden: true }, hookLog);
  const blocked = h("p", { class: "meta status-note", id: "commit-blocked", hidden: true });
  const command = h("code", { id: "commit-command" });
  const commandPreview = h("p", { id: "commit-preview" }, command);
  const commandDetails = h("details", { id: "commit-command-details" }, h("summary", {}, "Command"), commandPreview);
  const cancel = h("button", { type: "button", class: "control outline", id: "commit-cancel", onclick: () => requestClose() }, "Cancel");
  const submit = h("button", {
    type: "submit", class: "control primary", id: "commit-submit", "aria-keyshortcuts": "Control+Enter",
    "aria-describedby": "commit-blocked", title: "Ctrl+Enter",
  }, "Commit");

  const form = h("form", { id: "commit-form" },
    h("header", { class: "dialog-head" }, h("h2", { id: "commit-title" }, "Commit")),
    h("div", { class: "commit-scroll", id: "commit-scroll" },
      h("section", { class: "commit-message", "aria-labelledby": "commit-message-title" },
        h("h3", { id: "commit-message-title" }, "Message"),
        h("div", { class: "commit-subject" },
          h("label", { id: "commit-subject-label", for: "commit-message" }, "Subject"), length, subject),
        h("div", { id: "commit-expanded" }, h("label", { class: "meta", for: "commit-body" }, "Body"), body),
        h("div", { class: "commit-option" },
          h("label", { class: "meta", for: "commit-coauthor" }, "Co-authors"),
          h("div", { class: "commit-coauthor" }, coAuthor, addCoAuthorButton),
          coAuthorError, coAuthors)),
      h("div", { class: "commit-sidebar" },
        h("section", { class: "commit-staged-group", "aria-labelledby": "commit-staged-title" },
          h("h3", { id: "commit-staged-title" }, "Staged changes"), stagedNote, stagedList))),
    h("footer", { class: "commit-footer" },
      announcement,
      h("div", { class: "commit-hook-feedback" }, hookStatus, hookConsequence, hooks),
      blocked, commandDetails,
      h("div", { class: "commit-actions" }, cancel, submit)));
  const element = h("dialog", { id: "commit-composer", "aria-labelledby": "commit-title" }, form);

  const draft = (): CommitDraft => (session ? drafts.get(session.repositoryId) : { subject: "", body: "", coAuthors: [], coAuthorInput: "" });
  function edit(change: (draft: CommitDraft) => void) {
    if (!session || running) return;
    const next = draft();
    change(next);
    drafts.set(session.repositoryId, next);
    deps.onDraft();
    render();
  }
  const say = (text: string) => announcement.replaceChildren(text);
  const statusIcon = (kind: "check" | "alert" | "info") => (kind === "check" ? checkIcon() : kind === "alert" ? alertIcon() : infoIcon());

  // The pieces that depend on the staged set are drawn when the editor opens or rereads it, not on every keystroke.
  function renderStaged() {
    if (!session) return;
    const rows = stagedRows(session.context);
    stagedList.hidden = rows.length === 0;
    stagedNote.hidden = !stagedList.hidden;
    stagedNote.textContent = "Nothing staged";
    fill(stagedList, ...rows.map((row) => h("li", {},
      h("span", { class: "commit-staged-path", title: row.text }, row.text), h("span", { class: "meta" }, row.label))));
    syncScroll();
  }
  // A long list scrolls inside the modal, so it takes a tab stop to be reachable from the keyboard.
  function syncScroll() {
    if (element.open && stagedList.scrollHeight > stagedList.clientHeight) stagedList.setAttribute("tabindex", "0");
    else stagedList.removeAttribute("tabindex");
  }
  function chip(author: string, index: number) {
    const badge = avatarBadge(author.slice(0, author.lastIndexOf(" <")));
    const mark = h("span", { class: "profile-avatar", "aria-hidden": "true", "data-initials": badge.initials });
    mark.style.setProperty("--avatar-size", "16px");
    mark.style.setProperty("--avatar-bg", badge.background);
    mark.style.setProperty("--avatar-ink", badge.ink);
    return h("button", {
      type: "button", class: "control outline", "data-coauthor": String(index), "aria-label": `Remove co-author ${author}`,
      disabled: running !== undefined,
    }, closeIcon(), h("span", { class: "profile-person" }, mark, h("span", { class: "profile-name" }, author)));
  }
  function renderCoAuthors() {
    fill(coAuthors, ...draft().coAuthors.map(chip));
    addCoAuthorButton.disabled = running !== undefined;
  }
  function render() {
    if (!session) return;
    const current = draft();
    for (const [field, text] of [[subject, current.subject], [body, current.body], [coAuthor, current.coAuthorInput]] as const) {
      if (field.value !== text) field.value = text;
      field.readOnly = running !== undefined;
    }
    const counter = subjectCounter(current.subject);
    fill(length, counter.long && infoIcon(), counter.long ? ` ${counter.text}` : counter.text);
    const reason = commitBlocked({ running: running !== undefined, stagedTotal: session.context.staged.counts.total, subject: current.subject });
    submit.setAttribute("aria-disabled", String(Boolean(reason)));
    blocked.hidden = !reason;
    fill(blocked, reason && infoIcon(), reason && ` ${reason}`);
    coAuthorError.hidden = !invalidCoAuthor;
    coAuthor.setAttribute("aria-invalid", String(invalidCoAuthor));
    const shown = outcome ? { icon: outcome.icon, text: outcome.status } : progress ? { icon: "info" as const, text: progress } : undefined;
    hookStatus.hidden = !shown;
    fill(hookStatus, shown && statusIcon(shown.icon), shown?.text);
    hookConsequence.hidden = !outcome?.consequence;
    hookConsequence.textContent = outcome?.consequence ?? "";
    hooks.hidden = !outcome?.detail;
    hookLog.setAttribute("aria-label", outcome?.detail?.label ?? "Output");
    hookLog.textContent = outcome?.detail?.text ?? "";
  }

  async function loadPreview() {
    const from = session;
    if (!from) return;
    const epoch = ++previewEpoch;
    command.textContent = "";
    commandPreview.title = "";
    const result = await api.commitPreview(from.repositoryId, from.worktreeRaw, commitPlan({ ...draft(), subject: previewSubject, body: "" }));
    if (epoch !== previewEpoch || session !== from) return;
    const text = result.ok ? result.value.command : `Unavailable: ${errorMessage(result.error).title}`;
    command.textContent = text;
    commandPreview.title = text;
  }

  function open(from: HTMLElement, next: ComposerSession) {
    if (element.open) return;
    session = { ...next };
    opener = from;
    outcome = undefined;
    progress = undefined;
    invalidCoAuthor = false;
    commandDetails.open = false;
    announcement.replaceChildren();
    render();
    renderStaged();
    renderCoAuthors();
    // The browser restores focus to the element that had it when the modal opened.
    from.focus({ preventScroll: true });
    element.showModal();
    (draft().subject.trim() ? body : subject).focus({ preventScroll: true });
    syncScroll();
    void loadPreview();
  }
  const restoreFocus = () => { if (opener?.isConnected) opener.focus({ preventScroll: true }); };
  function hide() {
    if (element.open) element.close();
    restoreFocus();
  }
  // While a commit runs, Cancel and Escape stop it (the modal stays open to show how it ended); otherwise they close.
  function requestClose() {
    if (running) void stop(running);
    else hide();
  }
  element.addEventListener("cancel", (event) => { event.preventDefault(); requestClose(); });
  element.addEventListener("close", restoreFocus);

  async function stop(run: Run) {
    if (run.stopping) return;
    run.stopping = true;
    progress = "Stopping the commit…";
    render();
    say(progress);
    if (run.operationId) await sendCancel(run, run.operationId);
  }
  async function sendCancel(run: Run, operationId: string) {
    const result = await api.cancelCommit(operationId);
    // unknown_operation: it already finished and its result is on the way.
    if (!result.ok && result.error.code !== "unknown_operation" && running === run) {
      outcome = errorOutcome(result.error);
      render();
    }
  }

  async function reloadContext(from: ComposerSession) {
    const result = await api.commitContext(from.repositoryId, from.worktreeRaw);
    if (session !== from) return;
    if (!result.ok) {
      outcome = errorOutcome(result.error);
      render();
      return;
    }
    from.context = result.value;
    deps.onContext(result.value);
    render();
    renderStaged();
  }

  function finish(run: Run, result: CommitOutcome) {
    if (running !== run) return;
    running = undefined;
    progress = undefined;
    if (result.committed) {
      drafts.clear(run.session.repositoryId);
      outcome = undefined;
      hide();
      deps.onCommitted(result);
      return;
    }
    outcome = result;
    renderCoAuthors();
    render();
    if (element.open) say(result.announcement);
    else deps.announce(result.announcement);
    if (result.refresh) void reloadContext(run.session);
  }
  function onEvent(run: Run, event: CommitEventDto) {
    if (running !== run) return;
    if (event.event === "finished") finish(run, commitOutcome(event.result));
    else if (event.event === "waitingForLock") {
      progress = `Another Git process holds the index lock. Waiting (attempt ${event.attempt} of ${event.max}).`;
      render();
      say(progress);
    }
    // Streamed hook output is T11's; a refused commit still carries the retained tail in its result.
  }

  async function start() {
    if (!session) return;
    const run: Run = { session, stopping: false };
    running = run;
    outcome = undefined;
    progress = undefined;
    // Keep focus on a persistent control: starting a commit disables the co-author buttons.
    if (![subject, body, submit].some((control) => control === document.activeElement)) submit.focus({ preventScroll: true });
    renderCoAuthors();
    render();
    const started = await api.commit(
      session.repositoryId, session.worktreeRaw, commitPlan(draft()), session.context.snapshotToken, (event) => onEvent(run, event));
    if (running !== run) return;
    if (!started.ok) {
      finish(run, errorOutcome(started.error));
      return;
    }
    run.operationId = started.value.operationId;
    if (run.stopping) await sendCancel(run, run.operationId);
  }
  function submitCommit() {
    if (!session || !element.open) return;
    const reason = commitBlocked({ running: running !== undefined, stagedTotal: session.context.staged.counts.total, subject: draft().subject });
    if (reason) say(reason);
    else void start();
  }
  form.addEventListener("submit", (event) => { event.preventDefault(); submitCommit(); });

  function addCoAuthor() {
    if (!session || running) return;
    const author = parseCoAuthor(coAuthor.value);
    invalidCoAuthor = author === undefined;
    if (author === undefined) {
      say(coAuthorFormat);
    } else {
      const next = draft();
      if (!next.coAuthors.includes(author)) next.coAuthors.push(author);
      next.coAuthorInput = "";
      drafts.set(session.repositoryId, next);
      deps.onDraft();
      say(`Co-author added: ${author}`);
    }
    render();
    renderCoAuthors();
    coAuthor.focus({ preventScroll: true });
  }
  function removeCoAuthor(event: Event) {
    const target = event.target instanceof Element ? event.target.closest<HTMLElement>("[data-coauthor]") : null;
    if (!target || !session || running) return;
    const next = draft();
    const [removed] = next.coAuthors.splice(Number(target.dataset["coauthor"]), 1);
    drafts.set(session.repositoryId, next);
    deps.onDraft();
    coAuthor.focus({ preventScroll: true });
    renderCoAuthors();
    render();
    if (removed) say(`Co-author removed: ${removed}`);
  }

  form.addEventListener("keydown", (event) => {
    // The modal already keeps focus inside; the edges wrap explicitly, as on the board.
    if (event.key === "Tab" && !event.altKey && !event.metaKey && !event.ctrlKey) {
      const [edge, wrap] = event.shiftKey ? [subject, submit] : [submit, subject];
      if (event.target === edge) { event.preventDefault(); wrap.focus(); }
      return;
    }
    if (event.key !== "Enter" || event.isComposing) return;
    if (isCommitShortcut(event)) {
      event.preventDefault();
      form.requestSubmit();
    } else if (event.target === coAuthor) {
      event.preventDefault();
      addCoAuthor();
    }
  });

  return { element, open, get isOpen() { return element.open; } };
}
