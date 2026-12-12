import { alertIcon, checkIcon, closeIcon, fill, h, infoIcon, terminalIcon } from "../dom";
import type { IpcClient } from "../ipc/client";
import type { CommitContextDto, CommitEventDto } from "../ipc/types";
import { avatarBadge } from "../view/avatar";
import {
  amendCard, askWithoutHooks, enableAmend, resolveSkip, setSkip, shortSha, type SkipChange, signingDefaultLabel, skipHelp, stagedNote, submitLabel, willSign, withoutAmend,
  writeTarget,
} from "../view/commit-options";
import type { WriteGuard, CooldownKey } from "../guard";
import { isCommitShortcut } from "../view/commits";
import {
  commitBlocked, commitOutcome, commitPlan, effectiveAllowEmpty, errorOutcome, parseCoAuthor, runningView, stagedRows, subjectCounter,
  type Attempt, type CommitBlock, type CommitOutcome,
} from "../view/composer";
import type { CommitSettings } from "../view/commit-settings";
import { showHookOutput } from "../view/commit-settings";
import { emptyDraft, type CommitDraft, type DraftStore, type SigningChoice } from "../view/drafts";
import { emptyLog, liveText, logEvent, type HookLog } from "../view/hook-log";
import { errorMessage } from "../view/messages";

export interface ComposerSession { repositoryId: string; worktreeRaw: string; context: CommitContextDto }

export interface ComposerDeps {
  api: Pick<IpcClient, "commitContext" | "commitPreview" | "commit" | "cancelCommit">;
  drafts: DraftStore;
  // The Commits settings as they are now.
  settings: () => CommitSettings;
  // The write guards: the cooldown after a failure, the pointer confirmation, and the input gate's fresh keydowns.
  guard: WriteGuard;
  // The draft changed: the trigger shows its subject.
  onDraft: () => void;
  // The staged changes were read again (a stale snapshot): the Commits column shows the new count.
  onContext: (context: CommitContextDto) => void;
  // A commit went through; the draft is already cleared and the editor closed.
  onCommitted: (outcome: CommitOutcome) => void;
  // A message for the page's live region, used when the modal is not open to carry it.
  announce: (text: string) => void;
}

// `attempt` is what the commit was asked to do, for the words of its outcome; `log` is what it streamed so far and `lock`
// the wait for the index lock, if any.
interface Run {
  session: ComposerSession; operationId?: string; stopping: boolean; attempt: Omit<Attempt, "log">; log: HookLog; lock: string | undefined;
  // The cooldown this attempt arms when it fails or is stopped.
  key: CooldownKey;
}

const coAuthorFormat = "Enter a name and email: Name <email>.";
// The preview's command does not depend on the message, and the preview refuses an empty one: it is asked for with this
// stand-in and only its command is shown. The typed message is never sent to the preview.
const previewSubject = "Preview";

// The modal #commit-composer of design/evolgit-desktop/01-workbench.html: Message, Staged changes, Commit (amend, skip hooks),
// Signing, Advanced, the hook states over the streamed output (Stop, Retry, Commit without hooks…), the Command disclosure,
// Cancel and the primary button. The write guards and the Settings come with T12–T13.
export function createCommitComposer(deps: ComposerDeps) {
  const { api, drafts, guard } = deps;
  const { cooldown, confirmations } = guard;
  let session: ComposerSession | undefined;
  let opener: HTMLElement | undefined;
  let running: Run | undefined;
  // How the last commit ended (or the notice a hook left), shown until the next one starts; kept for the repository it was for.
  let outcome: CommitOutcome | undefined;
  let outcomeOf: string | undefined;
  let invalidCoAuthor = false;
  // The reason of the last refused attempt, shown in the banner while it still applies (the board's commit.refusal).
  let refusal = "";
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
  const confirmSkip = h("button", {
    type: "button", class: "control outline", id: "commit-confirm-skip", "data-write": "", "aria-describedby": "commit-skip-scope",
    onclick: (event: Event) => answerSkip(event, true),
  }, "Skip hooks");
  const cancelSkip = h("button", { type: "button", class: "control", id: "commit-cancel-skip", onclick: (event: Event) => answerSkip(event, false) }, "Cancel");
  const confirm = h("div", { class: "commit-inline", id: "commit-confirm", hidden: true },
    h("div", {}, h("strong", {}, "Skip hooks for this commit?"),
      h("p", { class: "meta", id: "commit-skip-scope" }, "Skip pre-commit and commit-msg hooks. prepare-commit-msg and post-commit still run", confirmRewrite, ".")),
    confirmSkip, cancelSkip, h("span", { class: "meta", role: "status", "data-confirm-hint": "" }));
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

  // A refused attempt shows its reason here, above Message: the banner is the announcement (the board's #commit-banner).
  const banner = h("div", { id: "commit-banner", role: "status", "aria-atomic": "true" });
  const announcement = h("span", { class: "acquire-live", id: "commit-announcement", role: "status", "aria-atomic": "true" });
  const hookStatus = h("p", { class: "status-note", id: "commit-hook-status", hidden: true });
  const hookConsequence = h("p", { id: "commit-hook-consequence", hidden: true });
  const stopButton = h("button", { type: "button", class: "control outline", id: "commit-hook-stop", hidden: true, onclick: () => stopClick() }, "Stop");
  const retryButton = h("button", { type: "button", class: "control outline", id: "commit-hook-retry", "data-write": "", hidden: true, onclick: (event: Event) => retryClick(event) }, "Retry");
  const withoutHooksButton = h("button", {
    type: "button", class: "control", id: "commit-hook-skip", "data-write": "", "aria-describedby": "commit-skip-help", hidden: true, onclick: () => withoutHooksClick(),
  }, "Commit without hooks…");
  const hookActions = h("div", { class: "commit-inline", id: "commit-hook-actions", hidden: true }, stopButton, retryButton, withoutHooksButton);
  const hookLog = h("pre", { id: "commit-hook-log", role: "log", "aria-label": "Hook output", "aria-live": "off", tabindex: "0" });
  const hooks = h("div", { id: "commit-hooks", hidden: true }, hookLog);
  const blocked = h("p", { class: "meta status-note", id: "commit-blocked", hidden: true });
  const command = h("code", { id: "commit-command" });
  const commandPreview = h("p", { id: "commit-preview" }, command);
  const commandDetails = h("details", { id: "commit-command-details" }, h("summary", {}, "Command"), commandPreview);
  const cancel = h("button", { type: "button", class: "control outline", id: "commit-cancel", onclick: () => requestClose() }, "Cancel");
  const submit = h("button", {
    type: "submit", class: "control primary", id: "commit-submit", "aria-keyshortcuts": "Control+Enter",
    "aria-describedby": "commit-blocked", title: "Ctrl+Enter", onclick: (event: Event) => clickSubmit(event),
  }, "Commit");
  // The footer's actions own the pointer confirmation of an amend: its hint is announced here (the board's .commit-actions).
  const actions = h("div", { class: "commit-actions" }, h("span", { class: "meta", role: "status", "data-confirm-hint": "" }), cancel, submit);

  const form = h("form", { id: "commit-form" },
    h("header", { class: "dialog-head" }, h("h2", { id: "commit-title" }, "Commit")),
    banner,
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
      h("div", { class: "commit-hook-feedback" }, hookStatus, hookConsequence, hookActions, hooks),
      blocked, commandDetails,
      actions));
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
  // The cooldown key of the commit or amend the draft would make (the board's commitKey).
  const writeKey = (from: ComposerSession) => {
    const target = writeTarget(drafts.get(from.repositoryId), from.context.branch);
    return cooldown.key(from.repositoryId, target.object, target.action);
  };
  const currentKey = (): CooldownKey | undefined => (session ? writeKey(session) : undefined);
  const isBlocked = () => { const key = currentKey(); return key !== undefined && cooldown.blocked(key); };
  // An amend rewrites history: a pointer click in the first 600 ms after Amend was turned on or the editor opened does not count.
  const confirmAmend = (event: Event) => draft().amend === null || confirmations.confirm(event as MouseEvent, actions, actions);
  const clearHint = (scope: Element) => { const hint = scope.querySelector("[data-confirm-hint]"); if (hint) hint.textContent = ""; };
  const statusIcon = (kind: "check" | "alert" | "info" | "terminal") =>
    (kind === "check" ? checkIcon() : kind === "alert" ? alertIcon() : kind === "terminal" ? terminalIcon() : infoIcon());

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
  const blockedReason = (): CommitBlock => {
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
      const card = amendCard(context.tip, context.branch.upstream, deps.settings().warnAmendRemote);
      const target = h("span", { class: "commit-target-title", title: card.title }, card.title);
      fill(replaces, h("span", { class: "acquire-live" }, "Replaces "), h("span", { class: "commit-target-verb", "aria-hidden": "true" }),
        h("code", {}, card.sha), h("span", { class: "acquire-live" }, " · "), target);
      fill(upstream, card.warning ? alertIcon() : infoIcon(), card.note);
    }
    skipInput.checked = current.skip;
    const help = skipHelp(current);
    skipHelpNote.hidden = help === undefined;
    fill(skipHelpNote, help?.text, help?.rewrite && h("span", { class: "acquire-live" }, "; post-rewrite still runs when amending"));
    confirm.hidden = current.confirming === "";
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
    const { reason } = blockedReason();
    submit.setAttribute("aria-disabled", String(Boolean(reason)));
    blocked.hidden = !reason;
    fill(blocked, reason && infoIcon(), reason && ` ${reason}`);
    // The banner goes as soon as its reason no longer applies. It is only redrawn when its text changes, so typing does not speak it again.
    if (refusal !== reason) refusal = "";
    if (banner.textContent !== refusal) fill(banner, refusal && h("p", { class: "status-note commit-banner" }, alertIcon(), refusal));
    coAuthorError.hidden = !invalidCoAuthor;
    coAuthor.setAttribute("aria-invalid", String(invalidCoAuthor));
    renderFeedback();
  }

  // The hook feedback of the footer (the board's #commit-hook-*): the status, its consequence, the actions that follow
  // and the log. Streamed output only needs this part redrawn.
  function renderFeedback() {
    const view = running ? runningView({ ...running.attempt, stopping: running.stopping, lock: running.lock }) : undefined;
    const shown = outcome ? { icon: outcome.icon, text: outcome.status } : view?.status;
    hookStatus.hidden = !shown;
    fill(hookStatus, shown && statusIcon(shown.icon), shown?.text);
    hookConsequence.hidden = !outcome?.consequence;
    hookConsequence.textContent = outcome?.consequence ?? "";
    // Show hook output decides what is displayed, never what is read; explanations of a refusal are not hook output.
    const mode = deps.settings().hookOutput;
    const raw = outcome ? outcome.detail?.text ?? "" : running ? liveText(running.log) : "";
    const isOutput = outcome ? outcome.detail?.label === "Hook output" : true;
    const source = outcome ? (outcome.refused ? "refused" : "other") : "running";
    const text = raw !== "" && (!isOutput || showHookOutput(mode, source)) ? raw : "";
    hooks.hidden = text === "";
    hookLog.setAttribute("aria-label", outcome?.detail?.label ?? "Hook output");
    if (hookLog.textContent !== text) hookLog.textContent = text;
    stopButton.hidden = !(view?.stop && !outcome);
    retryButton.hidden = running !== undefined || !outcome?.retry;
    withoutHooksButton.hidden = running !== undefined || !outcome?.withoutHooks;
    hookActions.hidden = (stopButton.hidden && retryButton.hidden && withoutHooksButton.hidden) || draft().confirming !== "";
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
    // After a failure the same repository, object and action waits, whatever the route that opens the editor.
    if (cooldown.blocked(writeKey(next))) return;
    session = { ...next };
    drafts.seed(next.repositoryId);
    opener = from;
    if (outcomeOf !== next.repositoryId) { outcome = undefined; outcomeOf = next.repositoryId; }
    invalidCoAuthor = false;
    refusal = "";
    commandDetails.open = false;
    announcement.replaceChildren();
    renderCoAuthors();
    renderStaged();
    // The browser restores focus to the element that had it when the modal opened.
    from.focus({ preventScroll: true });
    element.showModal();
    confirmations.arm(actions, actions);
    (draft().subject.trim() ? body : subject).focus({ preventScroll: true });
    syncScroll();
    void loadPreview();
  }
  const restoreFocus = () => { if (opener?.isConnected) opener.focus({ preventScroll: true }); };
  function hide() {
    if (element.open) element.close();
    restoreFocus();
  }
  // Cancel and Escape close the editor and keep the draft, as on the board; the commit goes on and its outcome shows when
  // the editor is opened again. Only while a signed commit waits for its signature do they stop it instead.
  function requestClose() {
    if (running?.attempt.signed) void stop(running);
    else hide();
  }
  element.addEventListener("cancel", (event) => { event.preventDefault(); requestClose(); });
  element.addEventListener("close", restoreFocus);

  async function stop(run: Run) {
    if (run.stopping) return;
    run.stopping = true;
    cooldown.arm(run.key);
    render();
    say("Stopping the commit…");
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
    if (result.committed) {
      drafts.clear(run.session.repositoryId);
      // A notice from a hook stays in the editor, as the board's, until the next commit starts.
      const { consequence, ...rest } = result;
      outcome = result.icon === "alert" ? { ...rest, status: consequence ?? result.status } : undefined;
      hide();
      deps.onCommitted(result);
      return;
    }
    // A failure, a refusal or a stop: the same action waits before it can be tried again.
    cooldown.arm(run.key);
    outcome = result;
    renderCoAuthors();
    render();
    if (element.open) say(result.announcement);
    else deps.announce(result.announcement);
    if (result.refresh) void reloadContext(run.session);
  }
  function onEvent(run: Run, event: CommitEventDto) {
    if (running !== run) return;
    if (event.event === "finished") {
      finish(run, commitOutcome(event.result, { ...run.attempt, log: run.log }));
    } else if (event.event === "waitingForLock") {
      run.lock = `Another Git process holds the index lock. Waiting (attempt ${event.attempt} of ${event.max}).`;
      renderFeedback();
      say(run.lock);
    } else {
      // The streamed output, up to its cap; the log follows the end while the commit runs.
      run.log = logEvent(run.log, event);
      renderFeedback();
      hookLog.scrollTop = hookLog.scrollHeight;
    }
  }

  async function start() {
    if (!session) return;
    const current = draft();
    const signed = willSign(current, session.context.signing);
    const run: Run = {
      session, stopping: false, log: emptyLog(), lock: undefined,
      attempt: { amendedFrom: current.amend ? shortSha(current.amend.sha) : undefined, signed, skipHooks: current.skip },
      key: writeKey(session),
    };
    running = run;
    outcome = undefined;
    const started = runningView({ ...run.attempt, stopping: false, lock: undefined }).status;
    if (started) say(started.text);
    // Keep focus on a persistent control: starting a commit disables the co-author buttons.
    if (![subject, body, submit].some((control) => control === document.activeElement)) submit.focus({ preventScroll: true });
    renderCoAuthors();
    render();
    hookLog.scrollTop = 0;
    const result = await api.commit(
      session.repositoryId, session.worktreeRaw, commitPlan(current, stagedTotal()), session.context.snapshotToken, (event) => onEvent(run, event));
    if (running !== run) return;
    if (!result.ok) {
      finish(run, errorOutcome(result.error));
      return;
    }
    run.operationId = result.value.operationId;
    if (run.stopping) await sendCancel(run, run.operationId);
  }
  function submitCommit() {
    if (!session || !element.open || isBlocked()) return;
    const { reason, focus } = blockedReason();
    if (reason) {
      // A refused attempt counts as a failure: the same action waits. The banner announces the reason; emptying it first
      // makes a repeated refusal speak again. Focus goes to the control that fixes it, if there is one.
      cooldown.arm(writeKey(session));
      refusal = reason;
      banner.replaceChildren();
      render();
      if (focus) ({ "commit-message": subject, "commit-confirm-skip": confirmSkip, "commit-amend": amendInput })[focus].focus({ preventScroll: true });
    } else void start();
  }
  function clickSubmit(event: Event) {
    if (isBlocked()) { event.preventDefault(); return; }
    confirmAmend(event);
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
      if (next.confirming) {
        confirmations.arm(confirm, confirm);
        confirmSkip.focus({ preventScroll: true });
      }
      if (skip.announcement) say(skip.announcement);
    }
    void loadPreview();
  }
  form.addEventListener("change", (event) => {
    const target = event.target;
    if (!(target instanceof HTMLInputElement || target instanceof HTMLSelectElement)) return;
    switch (target.id) {
      case "commit-amend": {
        const turnedOn = target instanceof HTMLInputElement && target.checked;
        change((next) => (turnedOn ? enableAmend(next, session?.context.tip) : withoutAmend(next)));
        // Turning Amend on starts the pointer guard of the primary button; turning it off clears its hint.
        if (turnedOn && draft().amend !== null) confirmations.arm(actions, actions);
        else if (!turnedOn) clearHint(actions);
        break;
      }
      case "commit-amend-mode": change((next) => ({ ...next, reword: target.value === "reword" })); break;
      case "commit-reset-author": change((next) => ({ ...next, resetAuthor: target instanceof HTMLInputElement && target.checked })); break;
      case "commit-skip-hooks":
        change((next) => setSkip(next, target instanceof HTMLInputElement && target.checked, deps.settings().confirmSkipHooks));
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
  // The answer to the Skip hooks question. A yes is guarded: it needs a fresh pointer press, and after a failure the
  // cooldown of "Commit without hooks…" applies. Cancel is never guarded.
  function answerSkip(event: Event, confirmed: boolean) {
    const intent = draft().confirming;
    if (!session || running || intent === "") return;
    if (confirmed && ((intent === "commit" && isBlocked()) || !confirmations.confirm(event as MouseEvent, confirm, confirm))) return;
    const result = resolveSkip(draft(), confirmed);
    save(result.draft);
    submit.focus({ preventScroll: true });
    render();
    if (result.announcement) say(result.announcement);
    void loadPreview();
    // A yes to "Commit without hooks…" commits at once.
    if (result.submit) submitCommit();
  }
  // Stop stops the running commit (the board moves focus to the primary button, since Stop goes away).
  function stopClick() {
    if (!running) return;
    submit.focus({ preventScroll: true });
    void stop(running);
  }
  function retryClick(event: Event) {
    if (running || isBlocked() || !confirmAmend(event)) return;
    submit.focus({ preventScroll: true });
    submitCommit();
  }
  // "Commit without hooks…" asks the question of Skip hooks without checking the box; a yes commits at once.
  function withoutHooksClick() {
    if (!session || running || isBlocked()) return;
    const result = askWithoutHooks(draft());
    save(result.draft);
    render();
    confirmations.arm(confirm, confirm);
    confirmSkip.focus({ preventScroll: true });
    if (result.announcement) say(result.announcement);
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
      // Only a fresh press commits: a held Ctrl+Enter does not repeat.
      if (guard.fresh(event)) form.requestSubmit();
    } else if (event.target === coAuthor) {
      event.preventDefault();
      addCoAuthor();
    }
  });

  return { element, open, get isOpen() { return element.open; } };
}
