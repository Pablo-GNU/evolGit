import { h } from "../dom";
import {
  hookOutputOptions, settingStatus, signCommitsOptions, type CommitSettings, type CommitSettingsStore, type HookOutput, type SignCommits,
} from "../view/commit-settings";

// A switch as the board draws it: a visually hidden checkbox with role="switch", its track, and On and Off words.
function toggle(id: string, checked: boolean, extra: Record<string, string> = {}) {
  const input = h("input", { class: "sr-only", type: "checkbox", role: "switch", id, ...extra });
  input.checked = checked;
  return {
    input,
    control: h("span", { class: "refresh-control" }, input, h("span", { class: "refresh-track", "aria-hidden": "true" }),
      h("span", { class: "refresh-state refresh-on", "aria-hidden": "true" }, "On"),
      h("span", { class: "refresh-state refresh-off", "aria-hidden": "true" }, "Off")),
  };
}

// The "Commits" group of design/evolgit-desktop/02-settings.html (#commit-settings), over the session store. The board's sign-off
// switch is #commit-signoff, which in this single document is the composer's checkbox: the switch is #signoff-default here. Each change
// updates the store, which the commit composer reads, and says "Title: State." in the group's polite status.
export function createCommitSettingsGroup(store: CommitSettingsStore) {
  const current = store.get();
  const confirm = toggle("confirm-skip-hooks", current.confirmSkipHooks);
  const warn = toggle("warn-amend-remote", current.warnAmendRemote);
  const signoff = toggle("signoff-default", current.signOffByDefault, { "aria-labelledby": "commit-signoff-label", "aria-describedby": "commit-signoff-help" });
  const hookOutput = h("select", { class: "setting-input", id: "hook-output" }, ...hookOutputOptions.map((option) => h("option", {}, option.label)));
  hookOutput.selectedIndex = hookOutputOptions.findIndex((option) => option.value === current.hookOutput);
  const signCommits = h("select", { class: "setting-input", id: "sign-commits" }, ...signCommitsOptions.map((option) => h("option", {}, option.label)));
  signCommits.selectedIndex = signCommitsOptions.findIndex((option) => option.value === current.signCommits);
  const status = h("p", { class: "sr-only", id: "commit-settings-status", role: "status", "aria-live": "polite", "aria-atomic": "true" });

  const element = h("section", { id: "commit-settings", "aria-labelledby": "commits-title" },
    h("h3", { class: "group-title", id: "commits-title" }, "Commits"),
    h("label", { class: "setting-row refresh-toggle" }, h("span", { class: "group-title" }, "Confirm before skipping hooks"), confirm.control),
    h("div", { class: "setting-row" }, h("label", { class: "group-title", for: "hook-output" }, "Show hook output"), hookOutput),
    h("label", { class: "setting-row refresh-toggle" },
      h("span", { class: "group-title" }, "Warn before amending a commit that is already on the remote"), warn.control),
    h("label", { class: "setting-row refresh-toggle" },
      h("span", { class: "commit-signoff-copy" },
        h("span", { class: "group-title", id: "commit-signoff-label" }, "Add Signed-off-by to commits by default"),
        h("span", { class: "help", id: "commit-signoff-help" }, "Git has no setting for this, so EvolGit adds the option itself.")),
      signoff.control),
    h("div", { class: "setting-row" }, h("label", { class: "group-title", for: "sign-commits" }, "Sign commits"), signCommits),
    h("p", { class: "help", id: "commit-environment-help" }, "Hooks run with the Git of the repository's environment (Windows, or the WSL distribution)."),
    status);

  // The board's generic handler: the title is the label's .group-title, the state On or Off, or the chosen option.
  element.addEventListener("change", (event) => {
    const setting = event.target;
    if (!(setting instanceof HTMLInputElement || setting instanceof HTMLSelectElement)) return;
    const label = setting.labels?.[0];
    if (!label) return;
    const title = (label.querySelector(".group-title") ?? label).textContent ?? "";
    let change: Partial<CommitSettings> | undefined;
    let state: string;
    if (setting instanceof HTMLInputElement) {
      state = setting.checked ? "On" : "Off";
      if (setting === confirm.input) change = { confirmSkipHooks: setting.checked };
      else if (setting === warn.input) change = { warnAmendRemote: setting.checked };
      else if (setting === signoff.input) change = { signOffByDefault: setting.checked };
    } else {
      state = setting.selectedOptions[0]?.textContent ?? "";
      if (setting === hookOutput) change = { hookOutput: (hookOutputOptions[setting.selectedIndex]?.value ?? "failure") as HookOutput };
      else if (setting === signCommits) change = { signCommits: (signCommitsOptions[setting.selectedIndex]?.value ?? "follow") as SignCommits };
    }
    if (change) store.set(change);
    status.textContent = settingStatus(title, state);
  });
  return { element };
}
