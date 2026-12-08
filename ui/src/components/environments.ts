import { h } from "../dom";
import type { IpcClient } from "../ipc";
import type { EnvironmentEntryDto, IpcError } from "../ipc/types";
import {
  agentStatusText, environmentRows, runEnable, scanStatus, type EnablePlan, type EnvironmentRow,
} from "../view/environments";
import { errorMessage } from "../view/messages";

type Api = Pick<IpcClient, "listEnvironments" | "rescanEnvironments" | "enableEnvironment" | "disableEnvironment">;

export interface EnvironmentsDeps {
  api: Api;
  ask: (plan: EnablePlan, opener: HTMLElement) => Promise<boolean>;
  onEntries: (entries: EnvironmentEntryDto[]) => void;
  onError: (error: IpcError) => void;
  announce: (text: string) => void;
  onBack: () => void;
}

// The "SSH & Environments" part of the Settings board that slice 2 supports: host and WSL distributions.
export function createEnvironmentsView(deps: EnvironmentsDeps) {
  let entries: EnvironmentEntryDto[] = [];
  let unavailable: IpcError | undefined;
  let includeToolOwned = false;
  let scanning = false;
  const pending = new Set<string>();

  const back = h("button", { type: "button", class: "control outline", onclick: () => deps.onBack() }, "Back to worktrees");
  const rescan = h("button", { type: "button", class: "control outline", id: "wsl-rescan", onclick: () => void rescanNow() }, "Rescan");
  const showTool = h("input", { type: "checkbox", class: "setting-check", id: "wsl-show-tool", onchange: () => void toggleTool() });
  const status = h("p", { class: "help", id: "wsl-scan-status", role: "status", "aria-live": "polite" });
  const hostList = h("ul", { class: "env-list", "aria-label": "Host environment" });
  const wslList = h("ul", { class: "env-list", id: "wsl-list", "aria-label": "Detected WSL distributions" });
  const missing = h("div", { class: "setting-row", id: "wsl-missing", hidden: true });
  const none = h("div", { class: "setting-row", id: "wsl-none", hidden: true },
    h("p", {}, h("strong", {}, "No distributions installed")));
  const linuxNote = h("p", { class: "help", id: "wsl-linux-note", hidden: true },
    "WSL distributions exist only on Windows. On Linux, EvolGit uses this computer's Git.");
  const toolbar = h("div", { class: "row-controls wsl-toolbar" }, rescan);
  const toolOption = h("label", { class: "inline-check", id: "wsl-show-tool-option" }, showTool, " Show tool-owned distributions");
  const results = h("div", { id: "wsl-scan-results" }, wslList, missing, none);
  const title = h("h2", { class: "section-heading", id: "env-title", tabindex: "-1" }, "Environments");
  const element = h("main", { class: "env-view", id: "environments", "aria-labelledby": "env-title", hidden: true },
    h("div", { class: "row-controls env-head" }, title, back),
    h("p", { class: "muted section-intro" },
      "A repository's location decides which environment Git uses. Only the environments you turn on here are used."),
    h("section", { "aria-labelledby": "host-environment" },
      h("h3", { class: "group-title", id: "host-environment" }, "This computer"), hostList),
    h("section", { "aria-labelledby": "wsl-distributions" },
      h("h3", { class: "group-title", id: "wsl-distributions", tabindex: "-1" }, "WSL distributions"),
      h("p", { class: "help", id: "wsl-disable-help" },
        "Turning off a distribution removes it from the available environments but leaves its agent installed."),
      linuxNote, toolbar, toolOption, status, results));

  function row(item: EnvironmentRow, opener: () => HTMLElement): HTMLElement {
    const toggle = h("input", {
      type: "checkbox", class: "setting-check", role: "switch", "aria-describedby": "wsl-disable-help",
      "data-name": item.name, disabled: item.switchDisabled,
    });
    toggle.checked = item.enabled;
    toggle.addEventListener("change", () => {
      if (toggle.checked) {
        toggle.checked = false;
        void enable(item.name, toggle);
      } else {
        void disable(item.name, toggle);
      }
    });
    const repair = item.repair && h("button", {
      type: "button", class: "control outline", "data-repair": item.name, onclick: () => void enable(item.name, opener()),
    }, item.repair, h("span", { class: "sr-only" }, item.switchLabel));
    const first = h("div", {},
      h("div", { class: "row-controls" },
        h("h4", { class: "group-title" }, item.name),
        h("span", { class: "wsl-state" }, h("span", { "aria-hidden": "true" }, item.stateIcon), h("span", {}, item.stateText)),
        item.version && h("span", { class: "wsl-version" }, item.version),
        item.isDefault && h("span", { class: "muted hint" }, "Default"),
        item.suggested && h("span", { class: "muted hint" }, "Suggested")),
      item.agent !== undefined && h("p", { class: "help" }, "Agent: ", h("span", {}, item.agent)));
    const li = h("li", { class: "setting-row wsl-row", "aria-busy": String(item.busy) }, first,
      item.host
        ? h("span", { class: "muted hint" }, item.note ?? "")
        : h("div", { class: "row-controls" }, repair,
          h("label", { class: "inline-check" }, toggle, " ", h("span", {}, "Use with EvolGit", h("span", { class: "sr-only" }, item.switchLabel)))));
    return li;
  }

  function render() {
    const rows = environmentRows(entries, pending);
    const host = rows.filter((item) => item.host);
    const wsl = rows.filter((item) => !item.host);
    const linux = host[0]?.name === "Linux";
    const opener = (name: string) => () => findToggle(name) ?? back;
    hostList.replaceChildren(...host.map((item) => row(item, opener(item.name))));
    wslList.replaceChildren(...wsl.map((item) => row(item, opener(item.name))));
    missing.replaceChildren(
      h("div", {}, h("p", {}, h("strong", {}, "WSL isn't available on this PC")),
        unavailable && h("p", { class: "help" }, errorMessage(unavailable).hint ?? ""),
        unavailable && h("p", { class: "help" }, unavailable.message)));
    missing.hidden = unavailable === undefined;
    none.hidden = unavailable !== undefined || linux || entries.length === 0 || wsl.length > 0;
    linuxNote.hidden = !linux;
    toolbar.hidden = toolOption.hidden = linux || unavailable !== undefined;
    wslList.hidden = wsl.length === 0;
    results.setAttribute("aria-busy", String(scanning));
    rescan.toggleAttribute("aria-disabled", scanning);
    if (scanning) rescan.setAttribute("aria-disabled", "true");
    status.textContent = unavailable || linux ? "" : scanStatus(wsl.length, scanning);
  }

  const findToggle = (name: string) =>
    [...element.querySelectorAll<HTMLElement>("[data-name]")].find((item) => item.dataset.name === name);

  async function load(rescanFirst: boolean) {
    scanning = rescanFirst;
    render();
    const result = await (rescanFirst ? deps.api.rescanEnvironments(includeToolOwned) : deps.api.listEnvironments(includeToolOwned));
    scanning = false;
    if (result.ok) {
      entries = result.value;
      unavailable = undefined;
      deps.onEntries(entries);
    } else if (result.error.code === "wsl_unavailable") {
      entries = [];
      unavailable = result.error;
    } else {
      deps.onError(result.error);
    }
    render();
    return result.ok;
  }

  async function rescanNow() {
    if (scanning) return;
    const ok = await load(true);
    if (ok) deps.announce(status.textContent ?? "");
  }
  async function toggleTool() {
    includeToolOwned = showTool.checked;
    await load(false);
  }

  async function enable(name: string, opener: HTMLElement) {
    if (pending.has(name)) return;
    const outcome = await runEnable(deps.api, name, (plan) => deps.ask(plan, opener), () => {
      pending.add(name);
      render();
      deps.announce(`Enabling ${name}…`);
    });
    pending.delete(name);
    if (outcome.kind === "failed") {
      deps.onError(outcome.error);
      deps.announce(`${name} was not enabled.`);
    } else if (outcome.kind === "enabled") {
      deps.announce(`${name} is enabled. Agent: ${agentStatusText(outcome.environment) ?? "ready"}.`);
    }
    if (outcome.kind !== "cancelled") await load(false);
    else render();
    // The rows were redrawn: put focus back on this distribution's switch (only when the view is showing).
    if (!element.hidden) (findToggle(name) ?? back).focus();
  }

  async function disable(name: string, toggle: HTMLInputElement) {
    toggle.disabled = true;
    const result = await deps.api.disableEnvironment(name);
    if (!result.ok) deps.onError(result.error);
    else deps.announce(`${name} is turned off. Its agent stays installed.`);
    await load(false);
    (findToggle(name) ?? back).focus();
  }

  return {
    element,
    // Starts the same confirmation flow from outside the view (the "Enable <distro>" note action).
    enable,
    async show() {
      element.hidden = false;
      title.focus();
      await load(false);
    },
    hide() { element.hidden = true; },
  };
}
