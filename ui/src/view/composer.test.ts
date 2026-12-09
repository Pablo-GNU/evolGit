import { describe, expect, it } from "vitest";
import contextFixture from "../../../src-tauri/tests/fixtures/ipc/commit-context.json";
import eventsFixture from "../../../src-tauri/tests/fixtures/ipc/commit-events.json";
import { parseCommitContextDto, parseCommitEventDto } from "../ipc/guards";
import type { CommitFinalDto } from "../ipc/types";
import { avatarBadge } from "./avatar";
import { commitBlocked, commitOutcome, commitPlan, errorOutcome, parseCoAuthor, stagedRows, subjectCounter } from "./composer";
import { emptyDraft, type CommitDraft } from "./drafts";

const draft = (over: Partial<CommitDraft> = {}): CommitDraft => ({ ...emptyDraft(), ...over });
const plain = { amendedFrom: undefined, signed: false };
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
  const ok = { running: false, confirming: false, amend: false, tipChanged: false, stagedTotal: 1, allowEmpty: false, subject: "Fix" };
  it("reads as the board: running, asking about hooks, a changed tip, nothing staged, no subject", () => {
    expect(commitBlocked(ok)).toBe("");
    expect(commitBlocked({ ...ok, running: true })).toBe("Commit in progress");
    expect(commitBlocked({ ...ok, confirming: true })).toBe("Confirm whether to skip hooks");
    expect(commitBlocked({ ...ok, amend: true, tipChanged: true })).toBe("Branch tip changed. Turn Amend off and on to load the new commit.");
    expect(commitBlocked({ ...ok, stagedTotal: 0 })).toBe("Stage changes to commit");
    expect(commitBlocked({ ...ok, subject: "  \t" })).toBe("Enter a commit subject");
  });
  it("names the first cause: running, then asking, then the tip, then nothing staged, then the subject", () => {
    expect(commitBlocked({ running: true, confirming: true, amend: true, tipChanged: true, stagedTotal: 0, allowEmpty: false, subject: "" })).toBe("Commit in progress");
    expect(commitBlocked({ ...ok, confirming: true, amend: true, tipChanged: true, stagedTotal: 0, subject: "" })).toBe("Confirm whether to skip hooks");
    expect(commitBlocked({ ...ok, amend: true, tipChanged: true, stagedTotal: 0, subject: "" })).toMatch(/^Branch tip changed/);
    expect(commitBlocked({ ...ok, stagedTotal: 0, subject: "" })).toBe("Stage changes to commit");
  });
  it("lets an amend and an allowed empty commit go ahead with nothing staged, but still wants a subject", () => {
    expect(commitBlocked({ ...ok, amend: true, stagedTotal: 0 })).toBe("");
    expect(commitBlocked({ ...ok, stagedTotal: 0, allowEmpty: true })).toBe("");
    expect(commitBlocked({ ...ok, stagedTotal: 0, allowEmpty: true, subject: "" })).toBe("Enter a commit subject");
  });
});

describe("co-authors", () => {
  it("accepts Name <email> and returns the form Rust re-validates", () => {
    expect(parseCoAuthor("Example User <user@example.invalid>")).toBe("Example User <user@example.invalid>");
    expect(parseCoAuthor("  Example User   <user@example.invalid>  ")).toBe("Example User <user@example.invalid>");
  });
  it.each(["", "Not an email", "<a@b.c>", "Example User <user>", "Example User <a b@c.d>", "Example User <a@b.c> extra", "A<na <a@b.c>", "Example User\u0007 <a@b.c>", "Example User <a@b.c\u0000>"])(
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
  it("a commit that happened closes the editor and says which one", () => {
    const outcome = commitOutcome(final("committed", (item) => item.outcome === "committed" && !item.cancelIncomplete && !item.treeCheckFailed), plain);
    expect(outcome).toMatchObject({ committed: true, icon: "check", status: "Committed 0123456", refresh: false });
    expect(outcome.consequence).toBeUndefined();
    expect(commitOutcome({ outcome: "committed", head: { state: "unreadable" }, cancelIncomplete: false, treeCheckFailed: false }, plain).status)
      .toBe("Committed");
  });
  it("a commit that finished while Cancel was pending still closes, and says part of Git may still run", () => {
    const outcome = commitOutcome({ outcome: "committed", head: { state: "commit", oid: "abcdef0123" }, cancelIncomplete: true, treeCheckFailed: false }, plain);
    expect(outcome.committed).toBe(true);
    expect(outcome.consequence).toMatch(/still running/);
  });
  it("a refused commit keeps the editor, says nothing was committed and shows the retained output", () => {
    const outcome = commitOutcome(final("failed", (item) => item.outcome === "failed" && item.code === 1), plain);
    expect(outcome).toMatchObject({ committed: false, icon: "alert", status: "Git refused the commit (exit 1)", consequence: "Nothing was committed", refresh: false });
    expect(outcome.detail).toEqual({ label: "Output", text: "running pre-commit\nlint: 2 problems\n" });
    const signalled = commitOutcome(final("failed", (item) => item.outcome === "failed" && item.code === undefined), plain);
    expect(signalled.status).toBe("Git refused the commit");
  });
  it("says when older output was dropped", () => {
    const outcome = commitOutcome({ outcome: "failed", code: 2, output: { stdout: "tail", stderr: "", truncated: true } }, plain);
    expect(outcome.detail?.text).toBe("… earlier output was dropped\ntail");
  });
  it("a stopped commit says what happened to HEAD and to the staged files, and never reads as success", () => {
    const stopped = (extra: object) => commitOutcome({ outcome: "cancelled", head: { state: "commit", oid: "0123456789" }, ...extra } as CommitFinalDto, plain);
    expect(stopped({ headMoved: false })).toMatchObject({ committed: false, icon: "alert", status: "Commit stopped", consequence: "Nothing was committed" });
    expect(stopped({ headMoved: true }).consequence).toMatch(/HEAD moved/);
    expect(stopped({}).consequence).toMatch(/could not read whether HEAD moved/);
    expect(stopped({ headMoved: false, indexChanged: true }).consequence).toMatch(/Nothing was committed.*staged files changed/);
    const unfinished = commitOutcome(final("cancelIncomplete"), plain);
    expect(unfinished).toMatchObject({ committed: false, icon: "alert" });
    expect(unfinished.consequence).toMatch(/may still be running/);
  });
  it("a refusal before writing reuses the message texts, with its details on separate lines", () => {
    const identity = commitOutcome(final("error", (item) => item.outcome === "error" && item.code === "identity_unset"), plain);
    expect(identity).toMatchObject({ committed: false, icon: "alert", status: "Git does not know who you are", refresh: false });
    expect(identity.detail?.label).toBe("Details");
    expect(identity.detail?.text).toContain("\ngit config --global user.email");
    expect(identity.consequence).toMatch(/Run the commands in the details/);
    const locked = commitOutcome(final("error", (item) => item.outcome === "error" && item.code === "index_locked"), plain);
    expect(locked.status).toBe("Another Git process is using this repository");
  });
  it("a stale snapshot asks to review again and reads the staged changes again", () => {
    const stale = errorOutcome({ code: "stale_snapshot", message: "changed" });
    expect(stale).toMatchObject({ committed: false, status: "The staged changes changed", refresh: true });
    expect(errorOutcome({ code: "commit_busy", message: "m" }).refresh).toBe(false);
  });
  it("announces the status with its consequence", () => {
    expect(commitOutcome(final("failed"), plain).announcement).toBe("Git refused the commit (exit 1) Nothing was committed");
    expect(commitOutcome({ outcome: "committed", head: { state: "commit", oid: "0123456789" }, cancelIncomplete: false, treeCheckFailed: false }, plain).announcement)
      .toBe("Committed 0123456");
  });
});

describe("outcome of an amend or a signed commit", () => {
  const head = { state: "commit", oid: "abcdef0123456789" } as const;
  it("says which commit an amend replaced and with what", () => {
    const outcome = commitOutcome({ outcome: "committed", head, cancelIncomplete: false, treeCheckFailed: false }, { amendedFrom: "0123456", signed: false });
    expect(outcome).toMatchObject({ committed: true, icon: "check", status: "Amended 0123456 → abcdef0" });
    expect(commitOutcome({ outcome: "committed", head: { state: "unreadable" }, cancelIncomplete: false, treeCheckFailed: false }, { amendedFrom: "0123456", signed: false }).status)
      .toBe("Amended 0123456");
  });
  it("says a reword could not be checked, and that a hook changed the tree of one", () => {
    const unchecked = commitOutcome({ outcome: "committed", head, cancelIncomplete: false, treeCheckFailed: true }, { amendedFrom: "0123456", signed: false });
    expect(unchecked.committed).toBe(true);
    expect(unchecked.consequence).toMatch(/could not check whether a hook changed the files/);
    const changed = commitOutcome({ outcome: "rewordChangedTree", newHead: "abcdef0123456789" }, { amendedFrom: "0123456", signed: false });
    expect(changed).toMatchObject({ committed: true, icon: "alert", status: "Amended 0123456 → abcdef0" });
    expect(changed.consequence).toMatch(/hook changed the files/);
  });
  it("reports a signed commit that Git refused as a failure that points at the signature, never as success", () => {
    const refused = commitOutcome({ outcome: "failed", code: 128, output: { stdout: "", stderr: "error: gpg failed to sign the data\n", truncated: false } }, { amendedFrom: undefined, signed: true });
    expect(refused).toMatchObject({ committed: false, icon: "alert", status: "Git refused the commit (exit 128)" });
    expect(refused.consequence).toBe("Nothing was committed. Signing was on: check the output for the signature error.");
    expect(refused.detail?.text).toContain("gpg failed to sign");
    const unsigned = commitOutcome({ outcome: "failed", code: 1, output: { stdout: "x", stderr: "", truncated: false } }, plain);
    expect(unsigned.consequence).toBe("Nothing was committed");
  });
  it("a signature stopped with Cancel is a stopped commit", () => {
    const stopped = commitOutcome({ outcome: "cancelled", head, headMoved: false }, { amendedFrom: undefined, signed: true });
    expect(stopped).toMatchObject({ committed: false, icon: "alert", status: "Commit stopped", consequence: "Nothing was committed" });
  });
});

describe("co-author badge", () => {
  it("takes the initials of the first two words, as the board's avatar", () => {
    expect(avatarBadge("Example User").initials).toBe("TL");
    expect(avatarBadge("  example user ").initials).toBe("AM");
    expect(avatarBadge("Example").initials).toBe("M");
    expect(avatarBadge("1234").initials).toBe("U");
  });
  it("is stable for a name and picks black or white ink for contrast", () => {
    expect(avatarBadge("Example User")).toEqual(avatarBadge("EXAMPLE USER"));
    const inks = new Set(["User A", "User B", "User C", "User D", "User E", "User F", "User G", "User H"].map((name) => avatarBadge(name).ink));
    expect([...inks].every((ink) => ink === "#000" || ink === "#fff")).toBe(true);
    expect(["#34326a", "#b9dbcf", "#6a3a2a", "#c4cee1"]).toContain(avatarBadge("Example User").background);
  });
});
