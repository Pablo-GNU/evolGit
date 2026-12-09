import type { SigningChoice } from "./drafts";

// The "Commits" group of design/evolgit-desktop/02-settings.html. The board gives the five controls, their texts and defaults,
// and the status the group announces on each change; what each one does to the composer is wired here. The settings live in
// memory for the session only: nothing is written to disk (Q6, D14).
export type HookOutput = "failure" | "always" | "never";
export type SignCommits = "follow" | "always" | "never";

export interface CommitSettings {
  confirmSkipHooks: boolean;
  hookOutput: HookOutput;
  warnAmendRemote: boolean;
  signOffByDefault: boolean;
  signCommits: SignCommits;
}

export const defaultCommitSettings: CommitSettings = {
  confirmSkipHooks: true, hookOutput: "failure", warnAmendRemote: true, signOffByDefault: false, signCommits: "follow",
};

// The options of the two selects, in the board's order.
export const hookOutputOptions: { value: HookOutput; label: string }[] = [
  { value: "failure", label: "Only when a hook fails" }, { value: "always", label: "Always" }, { value: "never", label: "Never" },
];
export const signCommitsOptions: { value: SignCommits; label: string }[] = [
  { value: "follow", label: "Follow Git configuration" }, { value: "always", label: "Always" }, { value: "never", label: "Never" },
];

export function createCommitSettings(initial: CommitSettings = defaultCommitSettings) {
  let current: CommitSettings = { ...initial };
  return {
    get: (): CommitSettings => ({ ...current }),
    set(change: Partial<CommitSettings>): void { current = { ...current, ...change }; },
  };
}
export type CommitSettingsStore = ReturnType<typeof createCommitSettings>;

// What the group says after a change: "Title: State." (the board's change handler).
export const settingStatus = (title: string, state: string) => `${title}: ${state}.`;

const signingChoice: Record<SignCommits, SigningChoice> = { follow: "follow", always: "on", never: "off" };
// What a new draft starts with: Signed-off-by pre-checked, and the Sign select on the chosen value.
export const draftDefaults = (settings: CommitSettings): { signOff: boolean; signing: SigningChoice } =>
  ({ signOff: settings.signOffByDefault, signing: signingChoice[settings.signCommits] });

// Where hook output could be shown: while the commit runs, after Git refused it, or after any other end (a stop, a notice).
// The setting decides what is displayed, never what is read.
export function showHookOutput(mode: HookOutput, source: "running" | "refused" | "other"): boolean {
  if (mode === "never") return false;
  return mode === "always" || source === "refused";
}
