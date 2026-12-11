import { alertIcon, checkIcon, downloadIcon, fill, h, infoIcon } from "../dom";
import type { WriteGuard } from "../guard";
import type { IpcClient } from "../ipc/client";
import { parseIpcError } from "../ipc/guards";
import type {
  CloneEventDto, ClonePlanDto, EnvironmentDto, EnvironmentEntryDto, HostKeyReportDto, IpcError, PathDto, RepositoryDto,
} from "../ipc/types";
import { errorMessage } from "../view/messages";
import { credentialLine, destinationParts, destinationView, disabledEnvironment, milestoneOf, parseCloneSource, phaseCaption, progressOf, resultView, sourceFacts, sourceStatus, type CloneItem, type CloneSource, type DestinationInput } from "../view/clone-dialog";
import { hostKeyAcceptFailure } from "../view/host-key-dialog";
import { environmentLabel } from "../view/environments";
import { environmentOptions, optionValue } from "../view/open-dialog";

type Api = Pick<IpcClient, "clone" | "cancelClone" | "checkLocation" | "listEnvironments" | "pickFolder">;

export interface CloneDialogDeps {
  api: Api;
  // The clone's own cooldown (M2): after a failure the same clone waits 600 ms, from any route.
  cooldown: WriteGuard["cooldown"];
  // The backend registered the repository the clone wrote: the app shows it, focuses it and says where it went.
  onCloned: (repository: RepositoryDto, destination: PathDto) => void;
  // The destination already held this clone (T14): the board's "Open" opens it in a tab of its own, or goes to the tab
  // that already has it, and never clones over it.
  onOpenExisting: (path: string) => void;
  // The host-key confirmation of T11: it shows the report and, only after an explicit acceptance, writes the key.
  // This dialog never accepts one by itself (D11). `environmentLabel` is the destination environment's own name, for
  // a report that carries no known_hosts path to read it from.
  onHostKey: (report: HostKeyReportDto, source: CloneSource, environmentLabel?: string) => void;
  // Every Settings link of the dialog (a distribution that is not enabled, the accounts source, a refused sign-in).
  onSettings: (from: HTMLElement) => void;
}

// The Clone dialog of design/evolgit-desktop/01-workbench.html (#clone-repository-dialog): the source tablist with its
// disabled accounts source, the URL facts, the destination (environment, folder and Browse…), the single muted line
// about the destination environment's keys, the clone's progress with Stop, and the outcomes that keep every input.
// The destination path decides the environment (T7): check_location answers which one reaches it, and the clone plan
// is the path split into the folder Git runs in and the one name it creates there.
export function createCloneDialog(deps: CloneDialogDeps) {
  let environments: EnvironmentEntryDto[] | undefined;
  let source: CloneSource = parseCloneSource("");
  let check: DestinationInput["check"];
  let parentCheck: DestinationInput["parentCheck"];
  let failure: string | undefined;
  let pending = false;
  // The last clone of this source failed or was stopped: the button offers it again.
  let retry = false;
  let running = false;
  let stopRequested = false;
  // The label of the environment the running clone went to, for the result's own words.
  let runLabel: string | undefined;
  let operationId: string | undefined;
  let checkEpoch = 0;
  let listEpoch = 0;
  let opener: HTMLElement | undefined;
  // Whether closing the dialog returns the focus to the control that opened it. A successful clone does not: the app
  // shows and focuses the new tab, and the dialog's queued close event must not take that focus away (T10, T14).
  let returnFocus = true;

  const urlTab = h("button", {
    type: "button", class: "control outline", id: "clone-url-tab", role: "tab", "aria-selected": "true", "aria-controls": "clone-url-panel",
  }, "From URL");
  const accountsTab = h("button", {
    type: "button", class: "control outline", id: "clone-accounts-tab", role: "tab", "aria-selected": "false",
    "aria-controls": "clone-accounts-panel", "aria-describedby": "clone-accounts-reason", tabindex: "-1", disabled: true,
  }, "From my accounts");
  const url = h("input", {
    type: "text", inputmode: "url", id: "clone-url", class: "mono", spellcheck: "false", autocomplete: "off",
    placeholder: "https://host/owner/repository.git", "aria-describedby": "clone-source-description",
  });
  const facts = h("dl", { class: "source-facts", id: "clone-source-facts", hidden: true });
  const sourceStatusLine = h("div", { class: "acquire-status", id: "clone-source-status" });
  const environment = h("select", { id: "clone-environment" });
  const path = h("input", {
    type: "text", id: "clone-path", class: "mono", spellcheck: "false", autocomplete: "off", "aria-describedby": "clone-validation",
  });
  const browse = h("button", { type: "button", class: "control outline", id: "clone-browse", onclick: () => void browseFolder() }, "Browse…");
  const environmentNote = h("p", { class: "meta acquire-environment-note", id: "clone-environment-settings", hidden: true });
  const validation = h("div", { class: "acquire-status", id: "clone-validation", role: "status", "aria-atomic": "true" });
  const credentials = h("p", { class: "meta", id: "clone-credentials" });
  const milestone = h("span", { class: "acquire-live", id: "clone-milestone", role: "status" });
  const operationTitle = h("h3", { id: "clone-operation-title", tabindex: "-1" }, "Clone progress");
  const phase = h("p", { id: "clone-phase", hidden: true });
  const meterFill = h("div", { id: "clone-fill" });
  const meter = h("div", {
    class: "clone-meter", id: "clone-meter", role: "progressbar", "aria-label": "Clone progress",
    "aria-valuemin": "0", "aria-valuemax": "100", "aria-valuenow": "0", hidden: true,
  }, meterFill);
  const result = h("div", { class: "acquire-status", id: "clone-result", role: "status", "aria-atomic": "true" });
  const cancel = h("button", { type: "button", class: "control outline", id: "clone-cancel", onclick: () => hide() }, "Cancel");
  const stop = h("button", { type: "button", class: "control outline", id: "clone-stop", hidden: true, onclick: () => requestStop() }, "Stop");
  const submit = h("button", { type: "submit", class: "control primary", id: "clone-submit", disabled: true }, "Clone");
  const fields = h("div", { id: "clone-fields" },
    h("section", { "aria-labelledby": "clone-source-title" },
      h("h3", { id: "clone-source-title" }, "Source"),
      h("div", { class: "source-tabs", role: "tablist", "aria-label": "Clone source" }, urlTab, accountsTab),
      h("p", { class: "meta", id: "clone-accounts-reason" },
        "Unavailable until a connection exists · ", settingsLink("Add a connection")),
      h("div", { id: "clone-url-panel", role: "tabpanel", "aria-labelledby": "clone-url-tab" },
        h("label", {}, "Repository URL", url),
        h("div", { id: "clone-source-description", role: "status", "aria-atomic": "true" }, facts, sourceStatusLine)),
      h("div", { id: "clone-accounts-panel", role: "tabpanel", "aria-labelledby": "clone-accounts-tab", hidden: true },
        h("p", { class: "meta" }, "Repositories from a connected account appear here."))),
    h("section", { "aria-labelledby": "clone-destination-title" },
      h("h3", { id: "clone-destination-title" }, "Destination"),
      h("div", { class: "acquire-fields" },
        h("label", {}, "Environment", environment),
        h("label", {}, "Folder", path),
        browse),
      environmentNote,
      validation,
      credentials));
  const operation = h("section", { id: "clone-operation", "aria-labelledby": "clone-operation-title", hidden: true },
    operationTitle, phase, meter, result);
  const form = h("form", { id: "clone-repository-form", novalidate: true },
    h("header", { class: "dialog-head" },
      h("div", {}, downloadIcon(), h("h2", { id: "clone-repository-title" }, "Clone repository"))),
    h("div", { class: "acquire-body", id: "clone-body" }, fields, milestone, operation),
    h("footer", { class: "dialog-foot" }, cancel, stop, submit));
  const element = h("dialog", { class: "acquire", id: "clone-repository-dialog", "aria-labelledby": "clone-repository-title" }, form);

  const iconOf = (symbol: CloneItem["symbol"]) =>
    symbol === "check" ? checkIcon() : symbol === "info" ? infoIcon() : alertIcon();

  // Every Settings link of the board targets a section of 02-settings.html; the app's overlay is the same screen, and
  // it is left the way the board leaves the page: from here, and back to the control that opened this dialog.
  function settingsLink(label: string) {
    return h("button", {
      type: "button", class: "acquire-link", "aria-haspopup": "dialog",
      onclick: () => {
        const from = opener;
        hide();
        deps.onSettings(from ?? element);
      },
    }, label);
  }

  function renderItems(target: HTMLElement, items: CloneItem[]) {
    fill(target, ...items.map((item) => h("span", { class: "acquire-status-item" },
      iconOf(item.symbol),
      h("span", {}, item.message, item.settings || item.link ? " " : "",
        item.settings ? settingsLink("Enable in Settings") : item.link ? settingsLink(item.link) : null))));
  }

  function selectedEnvironment(): EnvironmentDto | undefined {
    const value = environment.value;
    return environmentOptions(environments).find((option) => option.value === value)?.environment;
  }

  function renderOptions() {
    const previous = environment.value;
    fill(environment, ...environmentOptions(environments).map((option) => h("option",
      { value: option.value, disabled: option.disabled }, option.label)));
    if (previous && [...environment.options].some((option) => option.value === previous)) environment.value = previous;
  }

  // #clone-environment follows the answer, as the destination path decides the environment (T7).
  function syncEnvironment(answered: EnvironmentDto) {
    const value = optionValue(answered);
    if (environment.value === value) return;
    if ([...environment.options].some((option) => option.value === value)) environment.value = value;
  }

  function renderSource() {
    const rows = sourceFacts(source);
    facts.hidden = rows.length === 0;
    fill(facts, ...rows.map((row) => h("div", {}, h("dt", {}, row.label), h("dd", {}, row.value))));
    renderItems(sourceStatusLine, [sourceStatus(source, url.value)]);
  }

  function currentInput(): DestinationInput {
    const selected = selectedEnvironment();
    return {
      typed: path.value,
      source,
      ...(selected !== undefined && { environment: selected }),
      ...(environments !== undefined && { environments }),
      ...(check !== undefined && { check }),
      ...(parentCheck !== undefined && { parentCheck }),
      ...(failure !== undefined && { failure }),
      ...(pending && { pending: true }),
      ...(retry && { retry: true }),
    };
  }

  function renderDestination() {
    const view = destinationView(currentInput());
    renderItems(validation, view.items);
    submit.disabled = !view.enabled;
    submit.textContent = view.label;
  }

  // The board's single muted line, and its note about a distribution that is not enabled.
  function renderEnvironment() {    const selected = selectedEnvironment();
    const resolved = destinationParts(path.value, selected).resolved;
    const line = credentialLine(selected, resolved);
    credentials.textContent = line ?? "";
    const disabled = disabledEnvironment(selected, environments);
    environmentNote.hidden = disabled === undefined;
    if (disabled === undefined) fill(environmentNote);
    else fill(environmentNote, `${disabled} `, settingsLink("Enable in Settings"));
  }

  function setMeter(percent: number) {
    meter.setAttribute("aria-valuenow", String(percent));
    meterFill.style.width = `${percent}%`;
  }

  function renderPhase(event: Extract<CloneEventDto, { event: "phase" }>) {
    phase.textContent = phaseCaption(event.phase, event.percent, event.done, event.total);
    setMeter(progressOf(event.phase, event.percent));
    // Only the milestones are announced, and only when the phase changes: the percent inside a phase is not.
    const announced = milestoneOf(event.phase);
    if (milestone.textContent !== announced) milestone.textContent = announced;
  }

  function setRunning(next: boolean) {
    running = next;
    fields.hidden = next;
    phase.hidden = !next;
    meter.hidden = !next;
    cancel.hidden = next;
    stop.hidden = !next;
    submit.hidden = next;
    operationTitle.textContent = next ? "Clone progress" : "Clone result";
    if (!next) milestone.textContent = "";
  }

  function resetResult() {
    retry = false;
    operation.hidden = true;
    renderItems(result, []);
  }

  async function validate() {
    const typed = path.value.trim();
    const epoch = ++checkEpoch;
    check = parentCheck = failure = undefined;
    pending = typed !== "";
    renderEnvironment();
    renderDestination();
    if (!pending) return;
    const parts = destinationParts(typed, selectedEnvironment());
    // The URL is what lets the check answer "Already cloned here" (T14). A source it cannot read names no clone, and
    // the destination is still checked on its own.
    const url = source.name === undefined ? undefined : source.text;
    const answer = await deps.api.checkLocation(parts.resolved, url);
    if (epoch !== checkEpoch) return;
    if (!answer.ok) {
      pending = false;
      failure = errorMessage(answer.error).title;
      renderDestination();
      return;
    }
    check = answer.value;
    syncEnvironment(answer.value.environment);
    // A destination that is not there is only a destination if its parent is: the board says which of the two it is.
    if (check.state === "missingFolder" && parts.parent !== undefined) {
      const parent = await deps.api.checkLocation(parts.parent);
      if (epoch !== checkEpoch) return;
      if (parent.ok) parentCheck = parent.value;
      else failure = errorMessage(parent.error).title;
    }
    pending = false;
    renderEnvironment();
    renderDestination();
  }

  async function browseFolder() {
    let picked: string | null;
    try {
      picked = await deps.api.pickFolder();
    } catch (error) {
      pending = false;
      try {
        failure = errorMessage(parseIpcError(error)).title;
      } catch {
        failure = "Folder picker failed";
      }
      renderDestination();
      return;
    }
    if (picked === null) return;
    // Browse… picks the folder the clone goes into, as the board's root entry does: the source names the folder
    // inside it (without one, the field is left naming a parent).
    const sep = picked.includes("\\") ? "\\" : "/";
    const parent = picked.replace(/[\\/]+$/, "");
    path.value = source.name === undefined ? `${parent}${sep}` : `${parent}${sep}${source.name}`;
    retry = false;
    resetResult();
    await validate();
    path.focus();
  }

  function armCooldown() {
    deps.cooldown.arm(deps.cooldown.key("clone", source.text, "clone"));
  }

  function finish(result_: Parameters<typeof resultView>[0]) {
    const wasStopped = stopRequested;
    running = false;
    stopRequested = false;
    operationId = undefined;
    stop.disabled = false;
    setRunning(false);
    operation.hidden = false;
    let view: ReturnType<typeof resultView> = resultView(result_, source, runLabel);
    if (view.kind === "cloned") {
      // The clone's own tab is what gets the focus (T10): onCloned shows and focuses it, so the close that the app
      // performs here must leave the focus where the app put it.
      returnFocus = false;
      hide();
      deps.onCloned(view.repository, view.destination);
      return;
    }
    renderItems(result, view.items);
    // A stop is not a failure: the board offers the same clone again without turning the button into Try again.
    // A host key keeps the clone retryable (the board calls the button Try again), and the failure arms the same
    // cooldown as any other refused clone.
    retry = view.kind === "hostKey" || view.kind === "failed" || view.kind === "error";
    renderDestination();
    if (view.kind === "hostKey") {
      // T11 owns what follows: the confirmation shows this report and accepts only the key the user saw.
      armCooldown();
      deps.onHostKey(view.report, source, runLabel);
      return;
    }
    if (retry) armCooldown();
    if (wasStopped) submit.focus({ preventScroll: true });
    else operationTitle.focus({ preventScroll: true });
  }

  function fail(error: IpcError) {
    finish({ outcome: "error", code: error.code, message: error.message });
  }

  async function start(plan: ClonePlanDto) {
    retry = false;
    stopRequested = false;
    operationId = undefined;
    const selected = selectedEnvironment();
    runLabel = selected === undefined
      ? undefined
      : environmentLabel(selected, destinationParts(path.value, selected).resolved);
    operation.hidden = false;
    renderItems(result, []);
    phase.textContent = "";
    setMeter(0);
    setRunning(true);
    stop.focus({ preventScroll: true });
    const started = await deps.api.clone(plan, (event) => {
      if (event.event === "phase") renderPhase(event);
      // Git's own output is not shown: the board's dialog has no console (the result carries its tail).
      else if (event.event === "finished") finish(event.result);
    });
    if (!started.ok) {
      fail(started.error);
      return;
    }
    operationId = started.value.operationId;
    // Stop pressed while the answer was on its way: the clone it names is the one to stop.
    if (stopRequested) void deps.api.cancelClone(operationId);
  }

  function requestStop() {
    if (!running || stopRequested) return;
    stopRequested = true;
    stop.disabled = true;
    // The final event is what says what the stop left at the destination, so the dialog keeps its progress state.
    if (operationId !== undefined) void deps.api.cancelClone(operationId);
  }

  // ---- the host-key confirmation (T11) -----------------------------------------------------------------------------

  // The key was accepted: the same clone continues at once, without the user pressing Try again. Accepting normally
  // follows the 600 ms pointer guard, so the clone cooldown of the failure has ended; M2 still refuses an earlier
  // keyboard acceptance and leaves Try again in place.
  function hostKeyAccepted() {
    milestone.textContent = "Host key accepted · The clone can be retried.";
    const view = destinationView(currentInput());
    const { parent, folder } = view.parts;
    const blocked = deps.cooldown.blocked(deps.cooldown.key("clone", source.text, "clone"));
    if (running || blocked || parent === undefined || folder === undefined || !source.text) {
      submit.focus({ preventScroll: true });
      return;
    }
    void start({ parent, folder, url: source.text });
  }

  // Reject (or Escape): the failed clone stays exactly as it was, retryable and with its inputs.
  function hostKeyRejected() {
    milestone.textContent = "Host key rejected · The clone was not retried.";
    submit.focus({ preventScroll: true });
  }

  // Accepting wrote nothing: the refusal is reported here, in the Clone dialog's result, and Try again stays available.
  function hostKeyWriteFailed(error: IpcError) {
    setRunning(false);
    operation.hidden = false;
    renderItems(result, hostKeyAcceptFailure(error));
    retry = true;
    renderDestination();
    armCooldown();
    operationTitle.focus({ preventScroll: true });
  }

  function openCurrent() {
    const view = destinationView(currentInput());
    if (!view.enabled) return;
    // The board's "Open" (T14): the destination already holds this clone, so the app opens it — in a tab of its own or
    // the tab that already has it — and nothing is cloned over it.
    if (view.alreadyCloned) {
      hide();
      deps.onOpenExisting(view.parts.resolved);
      return;
    }
    const { parent, folder } = view.parts;
    if (parent === undefined || folder === undefined) return;
    if (!source.text) return;
    if (deps.cooldown.blocked(deps.cooldown.key("clone", source.text, "clone"))) return;
    void start({ parent, folder, url: source.text });
  }

  async function open(from: HTMLElement) {
    if (element.open) return;
    // Several dialogs never open at once, and the app's shortcuts stay inert behind one.
    if (document.querySelector("dialog[open]")) return;
    opener = from;
    returnFocus = true;
    const epoch = ++listEpoch;
    const known = await deps.api.listEnvironments(false);
    if (epoch !== listEpoch || element.open) return;
    if (known.ok) environments = known.value;
    check = parentCheck = failure = undefined;
    pending = false;
    stopRequested = false;
    operationId = undefined;
    running = false;
    retry = false;
    stop.disabled = false;
    setRunning(false);
    operation.hidden = true;
    renderItems(result, []);
    renderOptions();
    renderSource();
    renderEnvironment();
    renderDestination();
    from.focus({ preventScroll: true });
    element.showModal();
    url.focus({ preventScroll: true });
    if (path.value.trim()) void validate();
  }

  function hide() {
    checkEpoch++;
    if (element.open) element.close();
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (running) return;
    openCurrent();
  });
  url.addEventListener("input", () => {
    source = parseCloneSource(url.value);
    retry = false;
    resetResult();
    renderSource();
    void validate();
  });
  path.addEventListener("input", () => {
    retry = false;
    resetResult();
    void validate();
  });
  environment.addEventListener("change", () => {
    retry = false;
    resetResult();
    void validate();
  });
  // Escape closes, as on the board; while a clone runs it stops that clone instead, and the dialog stays.
  element.addEventListener("cancel", (event) => {
    event.preventDefault();
    if (running) requestStop();
    else hide();
  });
  element.addEventListener("close", () => {
    if (returnFocus && opener?.isConnected) opener.focus({ preventScroll: true });
  });

  return {
    element, open, hostKeyAccepted, hostKeyRejected, hostKeyWriteFailed,
    // The control the host-key confirmation returns focus to (the board returns it to #clone-submit).
    get retryButton() { return submit; },
    get isOpen() { return element.open; },
  };
}
