import { alertIcon, checkIcon, closeIcon, fill, h, infoIcon } from "../dom";
import type { IpcClient } from "../ipc/client";
import type { CommitContextDto, CommitEventDto } from "../ipc/types";
import { avatarBadge } from "../view/avatar";
import {
  amendCard, enableAmend, resolveSkip, setSkip, shortSha, type SkipChange, signingDefaultLabel, skipHelp, stagedNote, submitLabel, willSign, withoutAmend,
} from "../view/commit-options";
import { isCommitShortcut } from "../view/commits";
import {
  commitBlocked, commitOutcome, commitPlan, effectiveAllowEmpty, errorOutcome, parseCoAuthor, stagedRows, subjectCounter, type CommitOutcome,
} from "../view/composer";
import { emptyDraft, type CommitDraft, type DraftStore, type SigningChoice } from "../view/drafts";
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

// `attempt` is what the commit was asked to do, for the words of its outcome.
interface Run { session: ComposerSession; operationId?: string; stopping: boolean; attempt: { amendedFrom: string | undefined; signed: boolean } }

const coAuthorFormat = "Enter a name and email: Name <email>.";
// The preview's command does not depend on the message, and the preview refuses an empty one: it is asked for with this
// stand-in and only its command is shown. The typed message is never sent to the preview.
const previewSubject = "Preview";
const signingProgress = "Waiting for signing. If Git needs a passphrase or key, Cancel stops the commit.";

// The modal #commit-composer of design/evolgit-desktop/01-workbench.html: Message, Staged changes, Commit (amend, skip hooks),
// Signing, Advanced, the Command disclosure, Cancel and the primary button. Hook states, the write guards and the Settings
// come with T11–T13.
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
  const stagedNoteText = h("p", { class: "meta", id: "commit-staged-note", hidden: true });
  const stagedList = h("ul", { id: "commit-staged-list", "aria-labelledby": "commit-staged-title", hidden: true });

  const amendInput = h("input", { id: "commit-amend", type: "checkbox", "aria-describedby": "commit-amend-reason" });
  const amendReason = h("p", { class: "meta", id: "commit-amend-reason", hidden: true }, "This branch has no commit.");
  const replaces = h("p", { id: "commit-replaces" });
  const amendMode = h("select", { id: "commit-amend-mode" },
    h("option", { value: "include" }, "Include staged changes"), h("option", { value: "reword" }, "Reword only (ignore staged changes)"));
  const resetAuthor = h("input", { id: "commit-reset-author", type: "checkbox" });
  const amendOptions = h("div", { id: "commit-amend-options", role: "group", "aria-label": "Amend options", hidden: true },
    h("label", { class: "meta", for: "commit-amend-mode" }, "Changes to include"), amendMode,
    h("label", { class: "commit-check" }, resetAuthor, "Reset author to me (new author date)"));
  const upstream = h("p", { class: "status-note", id: "commit-upstream" });
  const amendTarget = h("div", { id: "commit-amend-target", hidden: true }, replaces, amendOptions, upstream);
  const skipInput = h("input", { id: "commit-skip-hooks", type: "checkbox", "aria-describedby": "commit-skip-help" });
  const skipHelpNote = h("p", { class: "meta", id: "commit-skip-help", hidden: true });
  const quick = h("fieldset", { class: "commit-quick", "aria-labelledby": "commit-actions-title" },
    h("label", { class: "commit-check" }, amendInput, "Amend previous commit"), amendReason, amendTarget,
    h("label", { class: "commit-check" }, skipInput, "Skip pre-commit and commit-msg hooks"), skipHelpNote);
  const confirmRewrite = h("span", { id: "commit-confirm-rewrite", hidden: true }, "; post-rewrite still runs when amending");
  const confirmSkip = h("button", { type: "button", class: "control outline", id: "commit-confirm-skip", "aria-describedby": "commit-skip-scope" }, "Skip hooks");
  const cancelSkip = h("button", { type: "button", class: "control", id: "commit-cancel-skip" }, "Cancel");
  const confirm = h("div", { class: "commit-inline", id: "commit-confirm", hidden: true },
    h("div", {}, h("strong", {}, "Skip hooks for this commit?"),
      h("p", { class: "meta", id: "commit-skip-scope" }, "Skip pre-commit and commit-msg hooks. prepare-commit-msg and post-commit still run", confirmRewrite, ".")),
    confirmSkip, cancelSkip);
  const signOffInput = h("input", { id: "commit-signoff", type: "checkbox" });
  const signDefault = h("option", { value: "follow", id: "commit-sign-default" });
  const signSelect = h("select", { id: "commit-sign" },
    signDefault, h("option", { value: "on" }, "Sign this commit"), h("option", { value: "off" }, "Do not sign this commit"));
  const signing = h("fieldset", { id: "commit-signing", "aria-labelledby": "commit-signing-title" },
    h("label", { class: "commit-check" }, signOffInput, "Add Signed-off-by (-s)"),
    h("div", { class: "commit-option" }, h("label", { class: "meta", for: "commit-sign" }, "Sign"), signSelect));
  const allowEmptyInput = h("input", { id: "commit-allow-empty", type: "checkbox" });
  const allowEmptyOption = h("label", { class: "commit-check", id: "commit-allow-empty-option", hidden: true }, allowEmptyInput, "Allow empty commit");
  const allowEmptyNote = h("p", { class: "meta", id: "commit-allow-empty-note", hidden: true }, "Allow empty is available for new commits with nothing staged.");
  const optionsList = h("fieldset", { class: "commit-options-list", "aria-label": "Advanced commit options" }, allowEmptyOption, allowEmptyNote);
  const advanced = h("details", { id: "commit-options" }, h("summary", {}, "Advanced"), optionsList);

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
          h("h3", { id: "commit-staged-title" }, "Staged changes"), stagedNoteText, stagedList),
        h("section", { "aria-labelledby": "commit-actions-title" }, h("h3", { id: "commit-actions-title" }, "Commit"), quick, confirm),
        h("section", { "aria-labelledby": "commit-signing-title" }, h("h3", { id: "commit-signing-title" }, "Signing"), signing),
        advanced)),
    h("footer", { class: "commit-footer" },
      announcement,
      h("div", { class: "commit-hook-feedback" }, hookStatus, hookConsequence, hooks),
      blocked, commandDetails,
      h("div", { class: "commit-actions" }, cancel, submit)));
  const element = h("dialog", { id: "commit-composer", "aria-labelledby": "commit-title" }, form);

  const draft = (): CommitDraft => (session ? drafts.get(session.repositoryId) : emptyDraft());
  function save(next: CommitDraft) {
    if (!session) return;
    drafts.set(session.repositoryId, next);
    deps.onDraft();
  }
  function edit(change: (draft: CommitDraft) => void) {
    if (!session || running) return;
    const next = draft();
    change(next);
    save(next);
    render();
  }
  const say = (text: string) => announcement.replaceChildren(text);
  const statusIcon = (kind: "check" | "alert" | "info") => (kind === "check" ? checkIcon() : kind === "alert" ? alertIcon() : infoIcon());

  // The staged rows are drawn when the editor opens or rereads them, not on every keystroke; render() shows or hides them.
  function renderStaged() {
    if (!session) return;
    fill(stagedList, ...stagedRows(session.context).map((row) => h("li", {},
      h("span", { class: "commit-staged-path", title: row.text }, row.text), h("span", { class: "meta" }, row.label))));
    render();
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
  const stagedTotal = () => session?.context.staged.counts.total ?? 0;
  const blockedReason = () => {
    const current = draft();
    return commitBlocked({
      running: running !== undefined, confirming: current.confirming, amend: current.amend !== null,
      tipChanged: current.amend !== null && session?.context.tip?.sha !== current.amend.sha,
      stagedTotal: stagedTotal(), allowEmpty: effectiveAllowEmpty(current, stagedTotal()), subject: current.subject,
    });
  };
  function render() {
    if (!session) return;
    const { context } = session;
    const current = draft();
    const locked = running !== undefined;
    for (const [field, text] of [[subject, current.subject], [body, current.body], [coAuthor, current.coAuthorInput]] as const) {
      if (field.value !== text) field.value = text;
      field.readOnly = locked;
    }
    for (const group of [quick, signing, optionsList]) group.disabled = locked;
    const counter = subjectCounter(current.subject);
    fill(length, counter.long && infoIcon(), counter.long ? ` ${counter.text}` : counter.text);

    const note = stagedNote(current, stagedTotal());
    stagedList.hidden = note !== undefined;
    stagedNoteText.hidden = note === undefined;
    stagedNoteText.textContent = note ?? "";
    syncScroll();

    amendInput.checked = current.amend !== null;
    amendInput.disabled = !context.tip;
    amendReason.hidden = context.tip !== undefined;
    amendTarget.hidden = amendOptions.hidden = current.amend === null;
    amendMode.value = current.reword ? "reword" : "include";
    resetAuthor.checked = current.resetAuthor;
    if (current.amend && context.tip) {
      const card = amendCard(context.tip, context.branch.upstream);
      const target = h("span", { class: "commit-target-title", title: card.title }, card.title);
      fill(replaces, h("span", { class: "acquire-live" }, "Replaces "), h("span", { class: "commit-target-verb", "aria-hidden": "true" }),
        h("code", {}, card.sha), h("span", { class: "acquire-live" }, " · "), target);
      fill(upstream, card.warning ? alertIcon() : infoIcon(), card.note);
    }
    skipInput.checked = current.skip;
    const help = skipHelp(current);
    skipHelpNote.hidden = help === undefined;
    fill(skipHelpNote, help?.text, help?.rewrite && h("span", { class: "acquire-live" }, "; post-rewrite still runs when amending"));
    confirm.hidden = !current.confirming;
    confirmRewrite.hidden = current.amend === null;
    signDefault.textContent = signingDefaultLabel(context.signing);
    signSelect.value = current.signing;
    signOffInput.checked = current.signOff;
    const canAllowEmpty = stagedTotal() === 0 && current.amend === null;
    allowEmptyOption.hidden = !canAllowEmpty;
    allowEmptyNote.hidden = canAllowEmpty;
    allowEmptyInput.checked = current.allowEmpty;
    advanced.open = current.advanced;

    const label = submitLabel(current);
    fill(submit, label.alert && alertIcon(), label.text);
    const reason = blockedReason();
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
    const result = await api.commitPreview(from.repositoryId, from.worktreeRaw, commitPlan({ ...draft(), subject: previewSubject, body: "" }, stagedTotal()));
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
    renderCoAuthors();
    renderStaged();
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
    renderStaged();
    void loadPreview();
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
    if (event.event === "finished") finish(run, commitOutcome(event.result, run.attempt));
    else if (event.event === "waitingForLock") {
      progress = `Another Git process holds the index lock. Waiting (attempt ${event.attempt} of ${event.max}).`;
      render();
      say(progress);
    }
    // Streamed hook output is T11's; a refused commit still carries the retained tail in its result.
  }

  async function start() {
    if (!session) return;
    const current = draft();
    const signed = willSign(current, session.context.signing);
    const run: Run = { session, stopping: false, attempt: { amendedFrom: current.amend ? shortSha(current.amend.sha) : undefined, signed } };
    running = run;
    outcome = undefined;
    // The IPC has no event for a pending signature: a signed commit says so for as long as it runs.
    progress = signed ? signingProgress : undefined;
    if (progress) say(progress);
    // Keep focus on a persistent control: starting a commit disables the co-author buttons.
    if (![subject, body, submit].some((control) => control === document.activeElement)) submit.focus({ preventScroll: true });
    renderCoAuthors();
    render();
    const started = await api.commit(
      session.repositoryId, session.worktreeRaw, commitPlan(current, stagedTotal()), session.context.snapshotToken, (event) => onEvent(run, event));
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
    const reason = blockedReason();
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
      save(next);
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
    save(next);
    coAuthor.focus({ preventScroll: true });
    renderCoAuthors();
    render();
    if (removed) say(`Co-author removed: ${removed}`);
  }

  // The options act on the draft when they change, as the board's form-level change handler; the command preview follows.
  function change(update: (next: CommitDraft) => CommitDraft | SkipChange) {
    if (!session || running) return;
    const result = update(draft());
    const skip = "draft" in result ? result : undefined;
    const next = skip ? skip.draft : (result as CommitDraft);
    save(next);
    renderCoAuthors();
    render();
    if (skip) {
      // Asking about the hooks puts focus on the answer, as the board does.
      if (next.confirming) confirmSkip.focus({ preventScroll: true });
      say(skip.announcement);
    }
    void loadPreview();
  }
  form.addEventListener("change", (event) => {
    const target = event.target;
    if (!(target instanceof HTMLInputElement || target instanceof HTMLSelectElement)) return;
    switch (target.id) {
      case "commit-amend":
        change((next) => (target instanceof HTMLInputElement && target.checked ? enableAmend(next, session?.context.tip) : withoutAmend(next)));
        break;
      case "commit-amend-mode": change((next) => ({ ...next, reword: target.value === "reword" })); break;
      case "commit-reset-author": change((next) => ({ ...next, resetAuthor: target instanceof HTMLInputElement && target.checked })); break;
      case "commit-skip-hooks":
        change((next) => setSkip(next, target instanceof HTMLInputElement && target.checked));
        break;
      case "commit-signoff": change((next) => ({ ...next, signOff: target instanceof HTMLInputElement && target.checked })); break;
      case "commit-sign": change((next) => ({ ...next, signing: target.value as SigningChoice })); break;
      case "commit-allow-empty": change((next) => ({ ...next, allowEmpty: target instanceof HTMLInputElement && target.checked })); break;
    }
  });
  // The Advanced group keeps its state in the draft, so it survives closing the editor.
  advanced.querySelector("summary")?.addEventListener("click", (event) => {
    event.preventDefault();
    if (!running) edit((next) => { next.advanced = !next.advanced; });
  });
  for (const [button, confirmed] of [[confirmSkip, true], [cancelSkip, false]] as const) {
    button.addEventListener("click", () => {
      if (!session || running || !draft().confirming) return;
      const result = resolveSkip(draft(), confirmed);
      save(result.draft);
      submit.focus({ preventScroll: true });
      render();
      say(result.announcement);
      void loadPreview();
    });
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
