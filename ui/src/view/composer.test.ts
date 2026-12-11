import { describe, expect, it } from "vitest";
import contextFixture from "../../../src-tauri/tests/fixtures/ipc/commit-context.json";
import eventsFixture from "../../../src-tauri/tests/fixtures/ipc/commit-events.json";
import { parseCommitContextDto, parseCommitEventDto } from "../ipc/guards";
import type { CommitFinalDto } from "../ipc/types";
import { avatarBadge } from "./avatar";
import { commitBlocked, commitOutcome, commitPlan, errorOutcome, parseCoAuthor, runningView, stagedRows, subjectCounter } from "./composer";
import { emptyLog, logEvent } from "./hook-log";
import { emptyDraft, type CommitDraft } from "./drafts";

const draft = (over: Partial<CommitDraft> = {}): CommitDraft => ({ ...emptyDraft(), ...over });
const plain = { amendedFrom: undefined, signed: false, skipHooks: false, log: emptyLog() };
const amending = { sha: "0123456789abcdef", stash: emptyDraft() };
const context = Array.from(contextFixture, parseCommitContextDto)[0];
if (!context) throw new Error("fixture commit-context.json is empty");
// Every final result of the wire fixture, in order.
const finals = Array.from(eventsFixture, parseCommitEventDto).flatMap((event) => (event.event === "finished" ? [event.result] : []));
const final = (outcome: CommitFinalDto["outcome"], pick: (item: CommitFinalDto) => boolean = () => true): CommitFinalDto => {
  const found = finals.find((item) => item.outcome === outcome && pick(item));
  if (!found) throw new Error(`fixture has no ${outcome}`);
  return found;
};

describe("subject counter", () => {
  it("counts code points against 72 and says when the subject is long, as the board does", () => {
    expect(subjectCounter("")).toEqual({ text: "0 / 72", long: false });
    expect(subjectCounter("a".repeat(72))).toEqual({ text: "72 / 72", long: false });
    expect(subjectCounter("a".repeat(73))).toEqual({ text: "Subject is long · 73 / 72", long: true });
    expect(subjectCounter("😀".repeat(3))).toEqual({ text: "3 / 72", long: false });
  });
});

describe("what blocks the commit", () => {
  const ok = { running: false, confirming: "" as "" | "skip" | "commit", amend: false, tipChanged: false, stagedTotal: 1, allowEmpty: false, subject: "Fix" };
  const reason = (input: Parameters<typeof commitBlocked>[0]) => commitBlocked(input).reason;
  it("reads as the board: running, asking about hooks, a changed tip, nothing staged, no subject", () => {
    expect(reason(ok)).toBe("");
    expect(reason({ ...ok, running: true })).toBe("Commit in progress");
    expect(reason({ ...ok, confirming: "skip" })).toBe("Confirm whether to skip hooks");
    expect(reason({ ...ok, amend: true, tipChanged: true })).toBe("Branch tip changed. Turn Amend off and on to load the new commit.");
    expect(reason({ ...ok, stagedTotal: 0 })).toBe("Stage changes to commit");
    expect(reason({ ...ok, subject: "  \t" })).toBe("Enter a commit subject");
  });
  it("names the first cause: running, then asking, then the tip, then nothing staged, then the subject", () => {
    expect(reason({ running: true, confirming: "skip", amend: true, tipChanged: true, stagedTotal: 0, allowEmpty: false, subject: "" })).toBe("Commit in progress");
    expect(reason({ ...ok, confirming: "commit", amend: true, tipChanged: true, stagedTotal: 0, subject: "" })).toBe("Confirm whether to skip hooks");
    expect(reason({ ...ok, amend: true, tipChanged: true, stagedTotal: 0, subject: "" })).toMatch(/^Branch tip changed/);
    expect(reason({ ...ok, stagedTotal: 0, subject: "" })).toBe("Stage changes to commit");
  });
  it("lets an amend and an allowed empty commit go ahead with nothing staged, but still wants a subject", () => {
    expect(reason({ ...ok, amend: true, stagedTotal: 0 })).toBe("");
    expect(reason({ ...ok, stagedTotal: 0, allowEmpty: true })).toBe("");
    expect(reason({ ...ok, stagedTotal: 0, allowEmpty: true, subject: "" })).toBe("Enter a commit subject");
  });
  it("names the control that fixes the reason, and none when no control in the editor does", () => {
    expect(commitBlocked(ok)).toEqual({ reason: "" });
    expect(commitBlocked({ ...ok, subject: " " })).toEqual({ reason: "Enter a commit subject", focus: "commit-message" });
    expect(commitBlocked({ ...ok, confirming: "skip" })).toEqual({ reason: "Confirm whether to skip hooks", focus: "commit-confirm-skip" });
    expect(commitBlocked({ ...ok, confirming: "commit" }).focus).toBe("commit-confirm-skip");
    expect(commitBlocked({ ...ok, amend: true, tipChanged: true }))
      .toEqual({ reason: "Branch tip changed. Turn Amend off and on to load the new commit.", focus: "commit-amend" });
    expect(commitBlocked({ ...ok, stagedTotal: 0 })).toEqual({ reason: "Stage changes to commit" });
    expect(commitBlocked({ ...ok, running: true })).toEqual({ reason: "Commit in progress" });
  });
});

describe("co-authors", () => {
  it("accepts Name <email> and returns the form Rust re-validates", () => {
    expect(parseCoAuthor("Example User <user@example.test>")).toBe("Example User <user@example.test>");
    expect(parseCoAuthor("  Example Usér   <user@example.invalid>  ")).toBe("Example Usér <user@example.invalid>");
  });
  it.each(["", "Not an email", "<a@b.c>", "Example User <user>", "Example User <a b@c.d>", "Example User <a@b.c> extra", "Example <User <a@b.c>", "Example User\u0007 <a@b.c>", "Example User <a@b.c\u0000>"])(
    "refuses %j", (text) => expect(parseCoAuthor(text)).toBeUndefined());
});

describe("commit plan", () => {
  it("joins subject and body with a blank line and sends the co-authors as typed", () => {
    expect(commitPlan(draft({ subject: "  Fix the parser ", body: "\n Why.\n\n", coAuthors: ["Example User <a@b.c>"] }), 1)).toEqual({
      message: "Fix the parser\n\nWhy.", mode: "new", resetAuthor: false, skipHooks: false, signOff: false,
      signing: "followConfig", allowEmpty: false, coAuthors: ["Example User <a@b.c>"],
    });
    expect(commitPlan(draft({ subject: "Only a subject" }), 1).message).toBe("Only a subject");
  });
  it("does not share the draft's co-author array", () => {
    const source = draft({ subject: "x", coAuthors: ["Example User <a@b.c>"] });
    commitPlan(source, 1).coAuthors.push("Other <o@b.c>");
    expect(source.coAuthors).toEqual(["Example User <a@b.c>"]);
  });
  it("turns every option of the editor into its field of the plan", () => {
    const plan = (over: Partial<CommitDraft>, staged = 1) => commitPlan(draft({ subject: "x", ...over }), staged);
    expect(plan({ amend: amending })).toMatchObject({ mode: "amend", resetAuthor: false });
    expect(plan({ amend: amending, reword: true, resetAuthor: true })).toMatchObject({ mode: "reword", resetAuthor: true });
    expect(plan({ skip: true })).toMatchObject({ skipHooks: true });
    expect(plan({ signOff: true })).toMatchObject({ signOff: true });
    expect(plan({ signing: "on" })).toMatchObject({ signing: "sign" });
    expect(plan({ signing: "off" })).toMatchObject({ signing: "noSign" });
    expect(plan({ signing: "follow" })).toMatchObject({ signing: "followConfig" });
  });
  it("allows an empty commit only for a new commit with nothing staged, and a reset author only when amending", () => {
    expect(commitPlan(draft({ subject: "x", allowEmpty: true }), 0).allowEmpty).toBe(true);
    expect(commitPlan(draft({ subject: "x", allowEmpty: true }), 2).allowEmpty).toBe(false);
    expect(commitPlan(draft({ subject: "x", allowEmpty: true, amend: amending }), 0).allowEmpty).toBe(false);
    expect(commitPlan(draft({ subject: "x", resetAuthor: true }), 1).resetAuthor).toBe(false);
  });
});

describe("staged rows", () => {
  it("lists the staged files with the status words of the Working tree list", () => {
    expect(stagedRows(context).map(({ text, label }) => [text, label])).toEqual([
      ["src/parser.rs", "Added"], ["README.md", "Modified"], ["old.txt", "Deleted"],
    ]);
  });
  it("shows a rename as old → new", () => {
    const renamed = { ...context, staged: { ...context.staged, files: [{
      kind: "renamed" as const, path: { display: "b.txt", raw: "Yi50eHQ=" }, originalPath: { display: "a.txt", raw: "YS50eHQ=" },
    }] } };
    expect(stagedRows(renamed).map(({ text, label }) => [text, label])).toEqual([["a.txt → b.txt", "Renamed"]]);
  });
});

describe("outcome of a commit", () => {
  const head = { state: "commit", oid: "0123456789" } as const;
  const committed = { outcome: "committed", head, cancelIncomplete: false, treeCheckFailed: false } as const;
  it("a commit that happened closes the editor and says which one", () => {
    const outcome = commitOutcome(final("committed", (item) => item.outcome === "committed" && !item.cancelIncomplete && !item.treeCheckFailed), plain);
    expect(outcome).toMatchObject({ committed: true, icon: "check", status: "Committed 0123456", refresh: false, retry: false, withoutHooks: false });
    expect(outcome.consequence).toBeUndefined();
    expect(commitOutcome({ ...committed, head: { state: "unreadable" } }, plain).status).toBe("Committed");
  });
  it("says when the hooks were skipped, as the board does", () => {
    expect(commitOutcome(committed, { ...plain, skipHooks: true }).status).toBe("Committed 0123456 · hooks skipped");
    expect(commitOutcome(committed, { ...plain, skipHooks: true, amendedFrom: "abcdef0" }).status).toBe("Amended abcdef0 → 0123456 · hooks skipped");
  });
  it("a commit that finished while Cancel was pending still closes, and says part of Git may still run", () => {
    const outcome = commitOutcome({ ...committed, cancelIncomplete: true }, plain);
    expect(outcome.committed).toBe(true);
    expect(outcome.icon).toBe("alert");
    expect(outcome.consequence).toMatch(/still running/);
    expect(outcome.announcement).toBe("Committed 0123456 · Cancel was requested, but part of Git is still running.");
  });
  it("a refused commit keeps the editor, offers Retry and Commit without hooks, and shows the output", () => {
    const outcome = commitOutcome(final("failed", (item) => item.outcome === "failed" && item.code === 1), plain);
    expect(outcome).toMatchObject({
      committed: false, icon: "alert", status: "Git refused the commit (exit 1)", consequence: "Nothing was committed", refresh: false, retry: true, withoutHooks: true,
    });
    expect(outcome.detail).toEqual({ label: "Hook output", text: "running pre-commit\nlint: 2 problems\n" });
    expect(commitOutcome(final("failed", (item) => item.outcome === "failed" && item.code === undefined), plain).status).toBe("Git refused the commit");
  });
  it("marks a refusal of Git, for the Show hook output setting, and no other outcome", () => {
    expect(commitOutcome(final("failed"), plain).refused).toBe(true);
    expect(commitOutcome({ outcome: "cancelled", head: { state: "commit", oid: "0123456789" }, headMoved: false }, plain).refused).toBe(false);
    expect(commitOutcome(committed, plain).refused).toBe(false);
    expect(errorOutcome({ code: "index_locked", message: "m" }).refused).toBe(false);
  });
  it("does not offer to skip hooks that were already skipped, or after a signed commit, where hooks may not be the cause", () => {
    const refused = final("failed", (item) => item.outcome === "failed" && item.code === 1);
    expect(commitOutcome(refused, { ...plain, skipHooks: true })).toMatchObject({ retry: true, withoutHooks: false });
    expect(commitOutcome(refused, { ...plain, signed: true })).toMatchObject({ retry: true, withoutHooks: false });
  });
  it("shows the streamed output with its true order, and the end of it after a cap", () => {
    const streamed = ["a\n", "b\n"].reduce((log, text, seq) => logEvent(log, { event: "output", seq, stream: "stderr", text }), emptyLog());
    const refused = { outcome: "failed", code: 1, output: { stdout: "", stderr: "b\n", truncated: false } } as const;
    expect(commitOutcome(refused, { ...plain, log: streamed }).detail?.text).toBe("a\nb\n");
    const cut = logEvent(streamed, { event: "outputCapped", limitBytes: 4 });
    expect(commitOutcome(refused, { ...plain, log: cut }).detail?.text).toBe("… showing the end of the output (live output stopped after 4 bytes)\nb\n");
  });
  it("says when older output was dropped", () => {
    const outcome = commitOutcome({ outcome: "failed", code: 2, output: { stdout: "tail", stderr: "", truncated: true } }, plain);
    expect(outcome.detail?.text).toBe("… earlier output was dropped\ntail");
  });
  it("a hook that was stopped says so in the board's words, and a stopped signature or skipped-hooks commit says the commit", () => {
    const stopped = { outcome: "cancelled", head, headMoved: false } as const;
    expect(commitOutcome(stopped, plain)).toMatchObject({ committed: false, icon: "alert", status: "Hook stopped. Nothing was committed.", retry: false, withoutHooks: false });
    expect(commitOutcome(stopped, plain).consequence).toBeUndefined();
    expect(commitOutcome(stopped, { ...plain, signed: true }).status).toBe("Commit stopped. Nothing was committed.");
    expect(commitOutcome(stopped, { ...plain, skipHooks: true }).status).toBe("Commit stopped. Nothing was committed.");
    expect(commitOutcome(stopped, plain).announcement).toBe("Hook stopped. Nothing was committed.");
  });
  it("a stopped commit says what happened to HEAD and to the staged files, and never reads as success", () => {
    const stopped = (extra: object) => commitOutcome({ outcome: "cancelled", head, ...extra } as CommitFinalDto, plain);
    expect(stopped({ headMoved: true })).toMatchObject({ status: "Hook stopped", icon: "alert" });
    expect(stopped({ headMoved: true }).consequence).toMatch(/HEAD moved/);
    expect(stopped({}).consequence).toMatch(/could not read whether HEAD moved/);
    expect(stopped({ headMoved: false, indexChanged: true })).toMatchObject({ status: "Hook stopped" });
    expect(stopped({ headMoved: false, indexChanged: true }).consequence).toMatch(/Nothing was committed.*staged files changed/);
    const unfinished = commitOutcome(final("cancelIncomplete"), plain);
    expect(unfinished).toMatchObject({ committed: false, icon: "alert" });
    expect(unfinished.consequence).toMatch(/may still be running/);
  });
  it("keeps what was streamed before a stop", () => {
    const log = logEvent(emptyLog(), { event: "output", seq: 0, stream: "stdout", text: "Waiting for lint checks…\n" });
    expect(commitOutcome({ outcome: "cancelled", head, headMoved: false }, { ...plain, log }).detail)
      .toEqual({ label: "Hook output", text: "Waiting for lint checks…\n" });
  });
  it("a refusal before writing reuses the message texts, with its details on separate lines", () => {
    const identity = commitOutcome(final("error", (item) => item.outcome === "error" && item.code === "identity_unset"), plain);
    expect(identity).toMatchObject({ committed: false, icon: "alert", status: "Git does not know who you are", refresh: false, retry: false });
    expect(identity.detail?.label).toBe("Details");
    expect(identity.detail?.text).toContain("\ngit config --global user.email");
    expect(identity.consequence).toMatch(/Run the commands in the details/);
  });
  it("a locked index offers Retry, and only that", () => {
    const locked = commitOutcome(final("error", (item) => item.outcome === "error" && item.code === "index_locked"), plain);
    expect(locked).toMatchObject({ status: "Another Git process is using this repository", retry: true, withoutHooks: false });
  });
  it("a stale snapshot asks to review again and reads the staged changes again", () => {
    const stale = errorOutcome({ code: "stale_snapshot", message: "changed" });
    expect(stale).toMatchObject({ committed: false, status: "The staged changes changed", refresh: true, retry: false });
    expect(errorOutcome({ code: "commit_busy", message: "m" }).refresh).toBe(false);
  });
  it("announces the status with its consequence", () => {
    expect(commitOutcome(final("failed"), plain).announcement).toBe("Git refused the commit (exit 1) Nothing was committed");
    expect(commitOutcome(committed, plain).announcement).toBe("Committed 0123456");
  });
});

describe("outcome of an amend or a signed commit", () => {
  const head = { state: "commit", oid: "abcdef0123456789" } as const;
  const amended = { ...plain, amendedFrom: "0123456" };
  it("says which commit an amend replaced and with what", () => {
    const outcome = commitOutcome({ outcome: "committed", head, cancelIncomplete: false, treeCheckFailed: false }, amended);
    expect(outcome).toMatchObject({ committed: true, icon: "check", status: "Amended 0123456 → abcdef0" });
    expect(commitOutcome({ outcome: "committed", head: { state: "unreadable" }, cancelIncomplete: false, treeCheckFailed: false }, amended).status)
      .toBe("Amended 0123456");
  });
  it("says a reword could not be checked, and warns that a hook modified files in the board's words", () => {
    const unchecked = commitOutcome({ outcome: "committed", head, cancelIncomplete: false, treeCheckFailed: true }, amended);
    expect(unchecked.committed).toBe(true);
    expect(unchecked.icon).toBe("alert");
    expect(unchecked.consequence).toMatch(/could not check whether a hook changed the files/);
    const changed = commitOutcome({ outcome: "rewordChangedTree", newHead: "abcdef0123456789" }, amended);
    expect(changed).toMatchObject({ committed: true, icon: "alert", status: "Amended 0123456 → abcdef0" });
    expect(changed.consequence).toBe("A hook modified files while committing. Check what the commit contains.");
    expect(changed.announcement).toBe("Amended 0123456 → abcdef0 · A hook modified files while committing. Check what the commit contains.");
  });
  it("reports a signed commit that Git refused as a failure that points at the signature, never as success", () => {
    const refused = commitOutcome({ outcome: "failed", code: 128, output: { stdout: "", stderr: "error: gpg failed to sign the data\n", truncated: false } }, { ...plain, signed: true });
    expect(refused).toMatchObject({ committed: false, icon: "alert", status: "Git refused the commit (exit 128)", retry: true, withoutHooks: false });
    expect(refused.consequence).toBe("Nothing was committed. Signing was on: check the output for the signature error.");
    expect(refused.detail?.text).toContain("gpg failed to sign");
    const unsigned = commitOutcome({ outcome: "failed", code: 1, output: { stdout: "x", stderr: "", truncated: false } }, plain);
    expect(unsigned.consequence).toBe("Nothing was committed");
  });
});

describe("what the editor shows while a commit runs", () => {
  const run = { signed: false, skipHooks: false, stopping: false, lock: undefined };
  it("says hooks are running, with Stop, as the board does without naming them", () => {
    expect(runningView(run)).toEqual({ status: { icon: "terminal", text: "Running hooks…" }, stop: true });
  });
  it("says nothing when the hooks are skipped, but still offers Stop", () => {
    expect(runningView({ ...run, skipHooks: true })).toEqual({ status: undefined, stop: true });
  });
  it("a signed commit waits for the signature: Cancel stops it and there is no Stop", () => {
    const waiting = { status: { icon: "info", text: "Waiting for signing. If Git needs a passphrase or key, Cancel stops the commit." }, stop: false };
    expect(runningView({ ...run, signed: true })).toEqual(waiting);
    expect(runningView({ ...run, signed: true, skipHooks: true })).toEqual(waiting);
  });
  it("shows the index lock counter above everything but a stop, and keeps Stop for an unsigned commit", () => {
    const lock = "Another Git process holds the index lock. Waiting (attempt 2 of 5).";
    expect(runningView({ ...run, lock })).toEqual({ status: { icon: "info", text: lock }, stop: true });
    expect(runningView({ ...run, signed: true, lock }).stop).toBe(false);
    expect(runningView({ ...run, lock, stopping: true })).toEqual({ status: { icon: "info", text: "Stopping the commit…" }, stop: false });
  });
});

describe("co-author badge", () => {
  it("takes the initials of the first two words, as the board's avatar", () => {
    expect(avatarBadge("Example User").initials).toBe("EU");
    expect(avatarBadge("  example usér label ").initials).toBe("EU");
    expect(avatarBadge("Example").initials).toBe("E");
    expect(avatarBadge("1234").initials).toBe("U");
  });
  it("is stable for a name and picks black or white ink for contrast", () => {
    expect(avatarBadge("Example User")).toEqual(avatarBadge("EXAMPLE USER"));
    const inks = new Set(["User A", "User B", "User C", "User D", "User E", "User F", "User G", "User H"].map((name) => avatarBadge(name).ink));
    expect([...inks].every((ink) => ink === "#000" || ink === "#fff")).toBe(true);
    expect(["#34326a", "#b9dbcf", "#6a3a2a", "#c4cee1"]).toContain(avatarBadge("Example User").background);
  });
});
