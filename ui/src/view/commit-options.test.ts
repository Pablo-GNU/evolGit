import { describe, expect, it } from "vitest";
import type { BranchDto, SigningConfigDto, TipCommitDto } from "../ipc/types";
import {
  amendCard, askWithoutHooks, enableAmend, signingDefaultLabel, skipHelp, stagedNote, submitLabel, willSign, withoutAmend, resolveSkip, setSkip, writeTarget,
} from "./commit-options";
import { emptyDraft, type CommitDraft } from "./drafts";

const draft = (over: Partial<CommitDraft> = {}): CommitDraft => ({ ...emptyDraft(), ...over });
const tip: TipCommitDto = { sha: "0123456789abcdef0123456789abcdef01234567", subject: "Add the parser", body: "It reads the input.", published: false };
const signing = (gpgsign: boolean): SigningConfigDto => ({ gpgsign, format: { kind: "openpgp" }, hasSigningKey: true });

describe("Amend previous commit", () => {
  it("loads the tip's message and keeps what was typed, so turning Amend off brings it back", () => {
    const typed = draft({ subject: "wip", body: "notes", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Other" });
    const amending = enableAmend(typed, tip);
    expect(amending).toMatchObject({ subject: "Add the parser", body: "It reads the input.", coAuthors: [], coAuthorInput: "" });
    expect(amending.amend).toEqual({ sha: tip.sha, stash: { subject: "wip", body: "notes", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Other" } });
    const back = withoutAmend({ ...amending, reword: true, resetAuthor: true, subject: "edited" });
    expect(back).toMatchObject({ subject: "wip", body: "notes", coAuthors: ["Example User <a@b.c>"], coAuthorInput: "Other", amend: null, reword: false, resetAuthor: false });
  });
  it("does nothing without a tip, when already amending, or when not amending", () => {
    expect(enableAmend(draft({ subject: "x" }), undefined)).toEqual(draft({ subject: "x" }));
    const amending = enableAmend(draft(), tip);
    expect(enableAmend({ ...amending, subject: "edited" }, tip).subject).toBe("edited");
    expect(withoutAmend(draft({ subject: "x" }))).toEqual(draft({ subject: "x" }));
  });
  it("says a published tip is on the remote without the force-push warning when Warn before amending is off", () => {
    const published = { ...tip, published: true };
    expect(amendCard(published, "origin/topic", false)).toEqual({ sha: "0123456", title: "Add the parser", warning: false, note: "This commit is already on origin/topic." });
    expect(amendCard(published, undefined, false).note).toBe("This commit is already on its upstream.");
    expect(amendCard(published, "origin/topic", true).warning).toBe(true);
    expect(amendCard(tip, "origin/topic", false).note).toBe("Not on origin/topic");
  });
  it("shows the replaced commit and says whether it is on the upstream, as the board does", () => {
    expect(amendCard(tip, "origin/topic")).toEqual({
      sha: "0123456", title: "Add the parser", warning: false, note: "Not on origin/topic",
    });
    expect(amendCard(tip, undefined).note).toBe("No upstream configured");
    expect(amendCard({ ...tip, published: true }, "origin/topic")).toEqual({
      sha: "0123456", title: "Add the parser", warning: true,
      note: "This commit is already on origin/topic. Amending replaces it; pushing it afterwards needs a force push, which EvolGit never does without asking.",
    });
    expect(amendCard({ ...tip, published: true }, undefined).note).toMatch(/^This commit is already on its upstream\./);
  });
});

describe("Skip pre-commit and commit-msg hooks", () => {
  it("asks first, keeps the box checked while asking, and says what stays running", () => {
    const asked = setSkip(draft(), true);
    expect(asked.draft).toMatchObject({ skip: true, confirming: "skip", skipConfirmed: false });
    expect(asked.announcement).toBe("Skip hooks for this commit? This skips pre-commit and commit-msg hooks only.");
  });
  it("confirming skips the hooks and remembers it; cancelling turns the box off", () => {
    const asked = setSkip(draft(), true).draft;
    const confirmed = resolveSkip(asked, true);
    expect(confirmed.draft).toMatchObject({ skip: true, confirming: "", skipConfirmed: true });
    expect(confirmed.announcement).toBe("Pre-commit and commit-msg hooks will be skipped.");
    expect(confirmed.submit).toBe(false);
    const cancelled = resolveSkip(asked, false);
    expect(cancelled.draft).toMatchObject({ skip: false, confirming: "", skipConfirmed: false });
    expect(cancelled.announcement).toBe("Pre-commit and commit-msg hooks will run.");
  });
  it("does not ask when Confirm before skipping hooks is off, and says the hooks will be skipped", () => {
    const direct = setSkip(draft(), true, false);
    expect(direct.draft).toMatchObject({ skip: true, confirming: "", skipConfirmed: false });
    expect(direct.announcement).toBe("Pre-commit and commit-msg hooks will be skipped.");
    expect(setSkip(draft(), true, true).draft.confirming).toBe("skip");
    expect(setSkip(draft(), false, false).announcement).toBe("Pre-commit and commit-msg hooks will run.");
  });
  it("does not ask again once confirmed, and turning it off says the hooks will run", () => {
    const again = setSkip(draft({ skipConfirmed: true }), true);
    expect(again.draft).toMatchObject({ skip: true, confirming: "" });
    expect(again.announcement).toBe("Pre-commit and commit-msg hooks will be skipped.");
    const off = setSkip(again.draft, false);
    expect(off.draft).toMatchObject({ skip: false, confirming: "", skipConfirmed: true });
    expect(off.announcement).toBe("Pre-commit and commit-msg hooks will run.");
  });
  it("shows its help only while skipping or asking, with post-rewrite when amending", () => {
    expect(skipHelp(draft())).toBeUndefined();
    expect(skipHelp(draft({ skip: true }))).toEqual({ text: "prepare-commit-msg and post-commit still run", rewrite: false });
    expect(skipHelp(draft({ confirming: "skip", amend: { sha: "a", stash: draft() } }))).toEqual({ text: "prepare-commit-msg and post-commit still run", rewrite: true });
  });
});

describe("Commit without hooks… after a failure", () => {
  it("asks the same question without checking the box", () => {
    const asked = askWithoutHooks(draft());
    expect(asked.draft).toMatchObject({ skip: false, confirming: "commit", skipConfirmed: false });
    expect(asked.announcement).toBe("Skip hooks for this commit? This skips pre-commit and commit-msg hooks only.");
  });
  it("a yes skips the hooks and commits at once, without a second announcement", () => {
    const yes = resolveSkip(askWithoutHooks(draft()).draft, true);
    expect(yes.draft).toMatchObject({ skip: true, skipConfirmed: true, confirming: "" });
    expect(yes.submit).toBe(true);
    expect(yes.announcement).toBeUndefined();
  });
  it("a no leaves the hooks on, and says nothing", () => {
    const no = resolveSkip(askWithoutHooks(draft()).draft, false);
    expect(no.draft).toMatchObject({ skip: false, skipConfirmed: false, confirming: "" });
    expect(no.submit).toBe(false);
    expect(no.announcement).toBeUndefined();
  });
  it("a no to the box's own question still says the hooks will run", () => {
    const no = resolveSkip(setSkip(draft(), true).draft, false);
    expect(no.announcement).toBe("Pre-commit and commit-msg hooks will run.");
  });
});

describe("primary button and staged note", () => {
  it("labels as the board: Commit or Amend commit, and says when hooks are skipped", () => {
    expect(submitLabel(draft())).toEqual({ text: "Commit", alert: false });
    expect(submitLabel(draft({ skip: true }))).toEqual({ text: "Commit · hooks skipped", alert: true });
    const amend = { sha: "a", stash: draft() };
    expect(submitLabel(draft({ amend }))).toEqual({ text: "Amend commit", alert: false });
    expect(submitLabel(draft({ amend, reword: true }))).toEqual({ text: "Amend commit", alert: false });
    expect(submitLabel(draft({ amend, skip: true }))).toEqual({ text: "Amend commit · hooks skipped", alert: true });
  });
  it("replaces the staged list by a note when nothing is staged or the commit only rewords", () => {
    expect(stagedNote(draft(), 2)).toBeUndefined();
    expect(stagedNote(draft(), 0)).toBe("Nothing staged");
    expect(stagedNote(draft({ amend: { sha: "a", stash: draft() }, reword: true }), 2)).toBe("Reword only · staged changes are not included");
    expect(stagedNote(draft({ amend: { sha: "a", stash: draft() }, reword: true }), 0)).toBe("Reword only · staged changes are not included");
  });
});

describe("Signing", () => {
  it("names what 'Follow Git configuration' does from the repository's own configuration", () => {
    expect(signingDefaultLabel(signing(false))).toBe("Follow Git configuration (signing is off)");
    expect(signingDefaultLabel(signing(true))).toBe("Follow Git configuration (signing is on)");
  });
  it("says whether the commit will be signed: forced on, forced off, or what Git's configuration says", () => {
    expect(willSign(draft({ signing: "on" }), signing(false))).toBe(true);
    expect(willSign(draft({ signing: "off" }), signing(true))).toBe(false);
    expect(willSign(draft(), signing(true))).toBe(true);
    expect(willSign(draft(), signing(false))).toBe(false);
  });
});

describe("what the cooldown is keyed by", () => {
  const named: BranchDto = { head: { kind: "named", name: "feature/course-progress" } };
  it("a new commit is keyed by its branch and the action commit", () => {
    expect(writeTarget(draft(), named)).toEqual({ object: "feature/course-progress", action: "commit" });
  });
  it("an amend is keyed by the commit it replaces and the action amend, whatever the branch", () => {
    expect(writeTarget(draft({ amend: { sha: "0123456789abcdef", stash: draft() } }), named)).toEqual({ object: "0123456789abcdef", action: "amend" });
  });
  it("a branch without a name is keyed by its kind", () => {
    expect(writeTarget(draft(), { head: { kind: "detached" } })).toEqual({ object: "detached", action: "commit" });
    expect(writeTarget(draft(), { head: { kind: "unknown" } })).toEqual({ object: "unknown", action: "commit" });
  });
});
