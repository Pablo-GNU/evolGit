import { alertIcon, checkIcon, folderIcon, h, infoIcon, repoIcon, fill } from "../dom";
import type { IpcClient } from "../ipc/client";
import { parseIpcError } from "../ipc/guards";
import type { EnvironmentDto, EnvironmentEntryDto, IpcError, LocationCheckDto, RecentRepositoryDto, RepositoryDto } from "../ipc/types";
import { openErrorMessage } from "../view/messages";
import {
  environmentOptions, locatedPath, optionValue, recentRows, validationView, type StatusItem, type Validation,
} from "../view/open-dialog";

type Api = Pick<IpcClient, "checkLocation" | "recentRepositories" | "listEnvironments" | "pickFolder">;

export interface OpenDialogDeps {
  api: Api;
  // Every repository the app has open, one per tab: a Recent row whose repository one of them holds reads
  // "Open tab" and goes to that tab (D2).
  open: () => readonly RepositoryDto[];
  // A repository is still being opened or read: Open waits for it (S13).
  busy: () => boolean;
  // Opens one repository, exactly the path the dialog validated.
  onOpen: (path: string) => void;
  // "Enable in Settings": the app's Settings overlay at SSH & Environments, from the control that opened Open.
  onEnableSettings: (opener: HTMLElement) => void;
}

// The Open dialog of design/evolgit-desktop/01-workbench.html (#open-repository-dialog): the Recent list, Location
// (environment, path and Browse…), the polite validation line and Cancel/Open. The path is checked without
// opening anything, through check_location (D4); the dialog never registers a repository, open_repository does.
// What the board's Browse… lists in #open-folders is the native folder picker here.
export function createOpenDialog(deps: OpenDialogDeps) {
  let recent: RecentRepositoryDto[] = [];
  // The environments the app knows; undefined while none could be listed, when nothing is disabled for its
  // distribution and the select offers no environment.
  let environments: EnvironmentEntryDto[] | undefined;
  let check: LocationCheckDto | undefined;
  let failure: { message: string; settings?: true } | undefined;
  let pending = false;
  // The path the current answer is about, as the environment reaches it: the one Open would open.
  let checkedPath: string | undefined;
  let checkEpoch = 0;
  let listEpoch = 0;
  let opener: HTMLElement | undefined;

  const recents = h("ul", { class: "acquire-list", id: "recent-repositories" });
  const environment = h("select", { id: "open-environment" });
  const path = h("input", {
    type: "text", id: "open-path", class: "mono", spellcheck: "false", autocomplete: "off", "aria-describedby": "open-validation",
  });
  const browse = h("button", { type: "button", class: "control outline", id: "open-browse", onclick: () => void browseFolder() }, "Browse…");
  const validation = h("div", { class: "acquire-status", id: "open-validation", role: "status", "aria-atomic": "true" });
  const cancel = h("button", { type: "button", class: "control outline", id: "open-cancel", onclick: () => hide() }, "Cancel");
  const submit = h("button", { type: "submit", class: "control primary", id: "open-submit", disabled: true }, "Open");
  const form = h("form", { id: "open-repository-form", novalidate: true },
    h("header", { class: "dialog-head" },
      h("div", {}, folderIcon(), h("h2", { id: "open-repository-title" }, "Open repository"))),
    h("div", { class: "acquire-body" },
      h("section", { "aria-labelledby": "recent-repositories-title" },
        h("h3", { id: "recent-repositories-title" }, "Recent"), recents),
      h("section", { "aria-labelledby": "open-location-title" },
        h("h3", { id: "open-location-title" }, "Location"),
        h("div", { class: "acquire-fields" },
          h("label", {}, "Environment", environment),
          h("label", {}, "Path", path),
          browse),
        validation)),
    h("footer", { class: "dialog-foot" }, cancel, submit));
  const element = h("dialog", { class: "acquire", id: "open-repository-dialog", "aria-labelledby": "open-repository-title" }, form);

  const iconOf = (symbol: StatusItem["symbol"]) =>
    symbol === "check" ? checkIcon() : symbol === "info" ? infoIcon() : alertIcon();

  // A refused path in the Open flow's own words: a distribution that is not enabled is the board's state, with its
  // Enable in Settings link, never the commit path's words for the code the two flows share.
  function openFailure(error: IpcError, typed: string): { message: string; settings?: true } {
    const { title, settings } = openErrorMessage(error, typed);
    return settings ? { message: title, settings } : { message: title };
  }

  // The board's themed "Enable in Settings": a distribution that is not enabled is enabled in Settings, never from
  // here. It leaves this dialog the way the board leaves the page, and returns to the control that opened it.
  const settingsLink = () => h("button", {
    type: "button", class: "acquire-link", "aria-haspopup": "dialog", "data-settings": "ssh-environments",
    onclick: () => {
      const from = opener;
      hide();
      deps.onEnableSettings(from ?? element);
    },
  }, "Enable in Settings");

  function renderValidation(view: Validation = currentValidation()) {
    submit.disabled = !view.enabled;
    submit.textContent = view.label;
    fill(validation, ...view.items.map((item) => h("span", { class: "acquire-status-item" },
      iconOf(item.symbol),
      h("span", {}, item.message, item.settings ? " " : "", item.settings ? settingsLink() : null))));
  }

  function currentValidation(): Validation {
    return validationView({
      typed: path.value,
      ...(pending && { pending: true }),
      ...(check !== undefined && { check }),
      ...(failure !== undefined && { failure }),
    });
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

  function renderRecents() {
    const rows = recentRows({
      recent, now: Date.now(), ...(environments !== undefined && { environments }), open: deps.open(),
    });
    fill(recents, ...rows.map((row, index) => {
      const button = h("button", { type: "button", class: "acquire-row", disabled: row.disabled },
        row.disabled ? alertIcon() : repoIcon(),
        h("span", {}, h("strong", {}, row.name), h("span", { class: "meta" }, row.environment), h("code", {}, row.path)),
        h("span", { class: "meta" }, row.opened, h("span", { class: "meta" }, row.state)));
      button.addEventListener("click", () => openRecent(index));
      return h("li", row.enableLink ? { class: "acquire-unavailable" } : {}, button, row.enableLink ? settingsLink() : null);
    }));
  }

  // A Recent row names its environment too: a distribution's repository is reached through its own filesystem.
  function openRecent(index: number) {
    const entry = recent[index];
    if (!entry) return;
    hide();
    deps.onOpen(locatedPath(entry.environment, entry.path.display));
  }

  // #open-environment follows the answer: a path that names its own environment (a UNC share, a drive) says so.
  function syncEnvironment(answered: EnvironmentDto) {
    const value = optionValue(answered);
    if (environment.value === value) return;
    if ([...environment.options].some((option) => option.value === value)) environment.value = value;
  }

  async function validate() {
    const typed = path.value.trim();
    const epoch = ++checkEpoch;
    check = undefined;
    failure = undefined;
    checkedPath = undefined;
    pending = typed !== "";
    renderValidation();
    if (!pending) return;
    const resolved = locatedPath(selectedEnvironment(), typed);
    const result = await deps.api.checkLocation(resolved);
    if (epoch !== checkEpoch) return;
    pending = false;
    if (!result.ok) {
      failure = openFailure(result.error, resolved);
    } else {
      check = result.value;
      checkedPath = resolved;
      syncEnvironment(result.value.environment);
    }
    renderValidation();
  }

  async function browseFolder() {
    let picked: string | null;
    try {
      picked = await deps.api.pickFolder();
    } catch (error) {
      check = undefined;
      checkedPath = undefined;
      pending = false;
      try {
        failure = openFailure(parseIpcError(error), path.value);
      } catch {
        failure = { message: "Folder picker failed" };
      }
      renderValidation();
      return;
    }
    if (picked === null) return;
    path.value = picked;
    await validate();
    path.focus({ preventScroll: true });
  }

  // Only the rows are a tab stop: a disabled row's "Enable in Settings" link is not one of them.
  const firstEnabledRecent = () => recents.querySelector<HTMLElement>("button.acquire-row:not(:disabled)");

  async function open(from: HTMLElement) {
    if (element.open || deps.busy()) return;
    // Several dialogs never open at once, and the app's shortcuts stay inert behind one.
    if (document.querySelector("dialog[open]")) return;
    opener = from;
    const epoch = ++listEpoch;
    const [listed, known] = await Promise.all([deps.api.recentRepositories(), deps.api.listEnvironments(false)]);
    if (epoch !== listEpoch || element.open) return;
    recent = listed.ok ? listed.value : [];
    if (known.ok) environments = known.value;
    check = undefined;
    failure = undefined;
    checkedPath = undefined;
    renderOptions();
    renderRecents();
    from.focus({ preventScroll: true });
    element.showModal();
    renderValidation();
    if (path.value.trim()) void validate();
    (firstEnabledRecent() ?? path).focus({ preventScroll: true });
  }

  function hide() {
    checkEpoch++;
    if (element.open) element.close();
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (!currentValidation().enabled || checkedPath === undefined) return;
    const resolved = checkedPath;
    hide();
    deps.onOpen(resolved);
  });
  path.addEventListener("input", () => void validate());
  environment.addEventListener("change", () => void validate());
  // Escape closes; the board returns focus to the control that opened the dialog.
  element.addEventListener("cancel", (event) => { event.preventDefault(); hide(); });
  element.addEventListener("close", () => {
    if (opener?.isConnected) opener.focus({ preventScroll: true });
  });
  // One tab stop per row, as the board's Recent list: arrows wrap, Home and End go to the edges.
  recents.addEventListener("keydown", (event) => {
    if (!["ArrowDown", "ArrowUp", "Home", "End"].includes(event.key)) return;
    const buttons = [...recents.querySelectorAll<HTMLButtonElement>("button.acquire-row:not(:disabled)")];
    const index = buttons.indexOf(event.target as HTMLButtonElement);
    if (index < 0) return;
    event.preventDefault();
    const next = event.key === "Home" ? 0
      : event.key === "End" ? buttons.length - 1
        : (index + (event.key === "ArrowDown" ? 1 : -1) + buttons.length) % buttons.length;
    buttons[next]?.focus();
  });

  return { element, open, get isOpen() { return element.open; } };
}
