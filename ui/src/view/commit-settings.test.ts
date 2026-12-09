import { describe, expect, it } from "vitest";
import {
  createCommitSettings, defaultCommitSettings, draftDefaults, hookOutputOptions, settingStatus, showHookOutput, signCommitsOptions,
} from "./commit-settings";

// The "Commits" group of design/evolgit-desktop/02-settings.html, held in memory for the session (Q6).
describe("defaults", () => {
  it("are the board's: confirm before skipping, hook output only on failure, warn before amending, no sign-off, follow Git", () => {
    expect(defaultCommitSettings).toEqual({
      confirmSkipHooks: true, hookOutput: "failure", warnAmendRemote: true, signOffByDefault: false, signCommits: "follow",
    });
  });
  it("name the select options as the board does, in its order", () => {
    expect(hookOutputOptions.map((option) => option.label)).toEqual(["Only when a hook fails", "Always", "Never"]);
    expect(hookOutputOptions.map((option) => option.value)).toEqual(["failure", "always", "never"]);
    expect(signCommitsOptions.map((option) => option.label)).toEqual(["Follow Git configuration", "Always", "Never"]);
    expect(signCommitsOptions.map((option) => option.value)).toEqual(["follow", "always", "never"]);
  });
});

describe("the session store", () => {
  it("starts at the defaults and keeps what is set, for the session only", () => {
    const store = createCommitSettings();
    expect(store.get()).toEqual(defaultCommitSettings);
    store.set({ confirmSkipHooks: false, hookOutput: "never" });
    expect(store.get()).toMatchObject({ confirmSkipHooks: false, hookOutput: "never", warnAmendRemote: true });
    expect(createCommitSettings().get()).toEqual(defaultCommitSettings);
  });
  it("hands out copies, so a caller cannot change the stored settings", () => {
    const store = createCommitSettings();
    const read = store.get();
    read.signOffByDefault = true;
    expect(store.get().signOffByDefault).toBe(false);
  });
});

describe("status announcement", () => {
  it("reads 'Title: State.' as the board's change handler does", () => {
    expect(settingStatus("Confirm before skipping hooks", "Off")).toBe("Confirm before skipping hooks: Off.");
    expect(settingStatus("Show hook output", "Only when a hook fails")).toBe("Show hook output: Only when a hook fails.");
  });
});

describe("what a new draft starts with", () => {
  it("pre-checks Signed-off-by when the setting is on, and takes the Sign choice from Sign commits", () => {
    expect(draftDefaults(defaultCommitSettings)).toEqual({ signOff: false, signing: "follow" });
    expect(draftDefaults({ ...defaultCommitSettings, signOffByDefault: true, signCommits: "always" })).toEqual({ signOff: true, signing: "on" });
    expect(draftDefaults({ ...defaultCommitSettings, signCommits: "never" })).toEqual({ signOff: false, signing: "off" });
  });
});

describe("Show hook output", () => {
  it("shows the output of a hook that failed unless Never, and the rest only when Always", () => {
    expect(showHookOutput("failure", "refused")).toBe(true);
    expect(showHookOutput("failure", "running")).toBe(false);
    expect(showHookOutput("failure", "other")).toBe(false);
    expect(showHookOutput("always", "running")).toBe(true);
    expect(showHookOutput("always", "refused")).toBe(true);
    expect(showHookOutput("always", "other")).toBe(true);
    expect(showHookOutput("never", "refused")).toBe(false);
    expect(showHookOutput("never", "running")).toBe(false);
    expect(showHookOutput("never", "other")).toBe(false);
  });
});
