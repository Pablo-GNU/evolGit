import { h } from "../dom";
import type { IpcClient } from "../ipc";
import type { EnvironmentEntryDto, IpcError } from "../ipc/types";
import {
  environmentRows, hostOf, runEnable, runInstall, scanStatus, type ConfirmPurpose, type EnablePlan,
  type EnvironmentRow, type ListProblem,
} from "../view/environments";
import { agentRepairFeedback, errorMessage, type ErrorMessage } from "../view/messages";
import { renderError } from "./banners";

type Api = Pick<IpcClient, "listEnvironments" | "rescanEnvironments" | "enableEnvironment" | "installAgent" | "disableEnvironment">;

export interface EnvironmentsDeps {
  api: Api;
  ask: (plan: EnablePlan, purpose: ConfirmPurpose, opener: HTMLElement) => Promise<boolean>;
  onEntries: (entries: EnvironmentEntryDto[]) => void;
}

// The "SSH & Environments" section of the Settings board (02-settings.html). Only its "WSL distributions"
// part exists in this slice: the SSH, Git executable and "WSL paths" parts are not built.
export function createEnvironmentsView(deps: EnvironmentsDeps) {
  let entries: EnvironmentEntryDto[] = [];
  // WSL missing, or present but not listable (with the real message): the board's two failure rows.
  let problem: ListProblem | undefined;
  let includeToolOwned = false;
  let scanning = false;
  let loaded = false;
  // A result worth announcing (enabled, turned off, not enabled); the scan line shows it until the next scan.
  let notice: string | undefined;
  const pending = new Set<string>();

  const rescan = h("button", { type: "button", class: "action", id: "wsl-rescan", onclick: () => void rescanNow() }, "Rescan");
  const showTool = h("input", { type: "checkbox", class: "setting-check", id: "wsl-show-tool", onchange: () => void toggleTool() });
  const status = h("p", { class: "help", id: "wsl-scan-status", role: "status", "aria-live": "polite" });
  const wslList = h("ul", { id: "wsl-list", "aria-label": "Detected WSL distributions" });
  const missing = h("div", { class: "setting-row", id: "wsl-missing", hidden: true },
    h("p", {}, h("strong", {}, "WSL isn't installed on this PC")),
    h("button", { class: "action", type: "button", disabled: true }, "Install WSL"));
  const listError = h("code", { class: "wsl-error" });
  const listFailed = h("div", { class: "setting-row", id: "wsl-list-failed", hidden: true },
    h("p", {}, h("strong", {}, "WSL couldn't be listed")),
    h("p", { class: "help" }, "WSL is installed, but listing its distributions failed. Fix the problem, then use Rescan."),
    listError);
  const none = h("div", { class: "setting-row", id: "wsl-none", hidden: true },
    h("p", {}, h("strong", {}, "No distributions installed")),
    h("button", { class: "action", type: "button", disabled: true }, "Install a distribution"));
  const linuxNote = h("p", { class: "help", id: "wsl-linux-note", hidden: true },
    "WSL distributions exist only on Windows. On Linux, EvolGit uses this computer's Git.");
  const toolbar = h("div", { class: "row-controls wsl-toolbar" }, rescan);
  const toolOption = h("label", { class: "inline-check", id: "wsl-show-tool-option" }, showTool, " Show tool-owned distributions");
  const results = h("div", { id: "wsl-scan-results" }, wslList, missing, listFailed, none);
  const errors = h("div", { id: "env-errors" });
  const wslHeading = h("h3", { class: "group-title", id: "wsl-distributions", tabindex: "-1" }, "WSL distributions");
  const element = h("section", { id: "ssh-environments", class: "settings-section", "aria-labelledby": "ssh-environments-title" },
    h("h2", { class: "section-heading", id: "ssh-environments-title" }, "SSH & Environments"),
    h("p", { class: "section-intro muted" }, "A repository’s location determines which environment and SSH tools Git uses."),
    errors,
    h("section", { "aria-labelledby": "wsl-distributions" },
      wslHeading,
      h("p", { class: "help", id: "wsl-disable-help" },
        "Turning off a distribution removes it from the available environments but leaves its agent installed."),
      linuxNote, toolbar, toolOption, status, results));

  const clearError = () => renderError(errors, undefined, () => {});
  const showError = (error: IpcError | ErrorMessage) =>
    renderError(errors, "code" in error ? errorMessage(error) : error, clearError, false);

  function row(item: EnvironmentRow): HTMLElement {
    const toggle = h("input", {
      type: "checkbox", class: "setting-check", role: "switch", "aria-describedby": "wsl-disable-help",
      "data-name": item.name, disabled: item.switchDisabled,
    });
    toggle.checked = item.enabled;
    toggle.addEventListener("change", () => {
      if (toggle.checked) {
        toggle.checked = false;
        void enable(item.name, toggle, { kind: "enable" });
      } else {
        void disable(item.name, toggle);
      }
    });
    const repair = item.repair && h("button", {
      type: "button", class: "action", "data-repair": item.name, "aria-haspopup": "dialog", "aria-label": item.repairLabel ?? item.repair,
      onclick: (event: Event) => {
        if (event.currentTarget instanceof HTMLElement && item.repair) {
          void install(item.name, event.currentTarget, item.repair);
        }
      },
    }, item.repair);
    return h("li", { class: "setting-row wsl-row", "aria-busy": String(item.busy) },
      h("div", {},
        h("div", { class: "row-controls" },
          h("h4", { class: "group-title" }, item.name),
          h("span", { class: "wsl-state" }, h("span", { "aria-hidden": "true" }, item.stateIcon), h("span", {}, item.stateText)),
          item.version && h("span", { class: "wsl-version" }, item.version),
          item.isDefault && h("span", { class: "muted hint" }, "Default"),
          item.suggested && h("span", { class: "muted hint" }, "Suggested"),
          item.owner && h("span", { class: "muted hint" }, item.owner)),
        h("p", { class: "help" }, "Agent: ", h("span", {}, item.agent), item.agentHint && h("span", {}, item.agentHint)),
        item.git && h("p", { class: "help" }, "Git: ", h("span", {}, item.git))),
      h("div", { class: "row-controls" }, repair,
        h("label", { class: "inline-check" }, toggle, " ",
          h("span", {}, "Use with EvolGit", h("span", { class: "sr-only" }, item.switchLabel)))));
  }

  function render() {
    const rows = environmentRows(entries, pending);
    const host = hostOf(entries);
    const linux = host?.linux === true;
    const hidden = host?.hidden ?? 0;
    const found = rows.length + hidden;
    const isMissing = problem?.kind === "missing";
    const isFailed = problem?.kind === "failed";
    wslList.replaceChildren(...rows.map(row));
    listError.textContent = problem?.kind === "failed" ? problem.detail : "";
    missing.hidden = !isMissing;
    listFailed.hidden = !isFailed;
    none.hidden = !loaded || problem !== undefined || linux || found > 0;
    linuxNote.hidden = !linux;
    toolbar.hidden = linux;
    toolOption.hidden = linux || problem !== undefined || found === 0;
    wslList.hidden = rows.length === 0;
    results.setAttribute("aria-busy", String(scanning));
    if (scanning) rescan.setAttribute("aria-disabled", "true");
    else rescan.removeAttribute("aria-disabled");
    if (!loaded || linux) status.textContent = "";
    else if (isMissing) status.textContent = "No distributions scanned.";
    else if (isFailed) status.textContent = "WSL couldn't list distributions.";
    else status.textContent = notice ?? scanStatus(found, hidden, scanning);
  }

  const findToggle = (name: string) =>
    [...element.querySelectorAll<HTMLElement>("[data-name]")].find((item) => item.dataset.name === name);

  async function load(rescanFirst: boolean) {
    scanning = rescanFirst;
    notice = undefined;
    render();
    const result = await (rescanFirst ? deps.api.rescanEnvironments(includeToolOwned) : deps.api.listEnvironments(includeToolOwned));
    scanning = false;
    loaded = true;
    if (result.ok) {
      entries = result.value;
      // A Windows whose WSL cannot be listed still answers: its host entry says why.
      problem = hostOf(entries)?.problem;
      deps.onEntries(entries);
    } else {
      showError(result.error);
    }
    render();
    return result.ok;
  }

  async function rescanNow() {
    if (scanning) return;
    clearError();
    await load(true);
  }
  async function toggleTool() {
    includeToolOwned = showTool.checked;
    await load(false);
  }

  async function enable(name: string, opener: HTMLElement, purpose: ConfirmPurpose) {
    if (pending.has(name)) return;
    clearError();
    const outcome = await runEnable(deps.api, name, (plan) => deps.ask(plan, purpose, opener), () => {
      pending.add(name);
      notice = `Enabling ${name}…`;
      render();
    });
    pending.delete(name);
    if (outcome.kind === "cancelled") {
      notice = undefined;
      render();
    } else {
      if (outcome.kind === "failed") showError(outcome.error);
      const failed = outcome.kind === "failed";
      await load(false);
      notice = failed ? `${name} was not enabled.` : `${name} is enabled.`;
      render();
    }
    // The rows were redrawn: put focus back on this distribution's switch.
    findToggle(name)?.focus();
  }

  // Install/Reinstall agent: installs without enabling the distribution; the switch is left as it was.
  async function install(name: string, opener: HTMLElement, action: "Install agent" | "Reinstall agent") {
    if (pending.has(name)) return;
    clearError();
    const outcome = await runInstall(deps.api, name, (plan) => deps.ask(plan, { kind: "repair", action }, opener), () => {
      pending.add(name);
      notice = `${action === "Install agent" ? "Installing" : "Reinstalling"} the agent in ${name}…`;
      render();
    });
    pending.delete(name);
    if (outcome.kind === "cancelled") {
      notice = undefined;
      render();
    } else {
      const feedback = agentRepairFeedback(name, action, outcome.kind === "failed" ? outcome.error : undefined);
      if (feedback.error) showError(feedback.error);
      // The list only reads: installing never checks other agents.
      await load(false);
      notice = feedback.notice;
      render();
    }
    findToggle(name)?.focus();
  }

  async function disable(name: string, toggle: HTMLInputElement) {
    clearError();
    toggle.disabled = true;
    const result = await deps.api.disableEnvironment(name);
    if (!result.ok) showError(result.error);
    await load(false);
    if (result.ok) {
      notice = `${name} is turned off. Its agent stays installed.`;
      render();
    }
    findToggle(name)?.focus();
  }

  return {
    element,
    // Called when Settings opens: lists what the app knows.
    refresh: () => load(false),
    focusHeading: () => wslHeading.focus(),
  };
}
