// App counterpart of tests/design/specs/working-tree.spec.mjs, using the slice 5 availability state (D4/D6/D7).
// From the repository root: pnpm --dir ui build:mock && node ui/scripts/working-tree-check.mjs
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { click, controlLayoutIssues, enter, focus, press, revealAndClick, settleScroll, waitFor } from "../../tests/design/lib/helpers.mjs";
import { assertPoliteAnnouncements, clearLiveRegions, installLiveRegions, readLiveRegions } from "../../tests/design/lib/live-regions.mjs";
import { atCooldownBoundary } from "../../tests/design/specs/activation-assertions.mjs";
import { openWorkingTree, waitForDiffs, workingTreePath } from "./working-tree-fixture.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const draft = "Update the editor", body = "Keep the review notes.";
const lock = "Another Git process is using this repository (index.lock).";
const busy = "Another write is already running. Wait for it to finish, then review the changes again before retrying.";

await inChrome(async ({ open, size, ev, key, call, errors, events }) => {
  // The mock reports even a refused call to the confirmation endpoint, not just an index change.
  events.on("Runtime.consoleAPICalled", ({ type, args }) => {
    if (type === "error") errors.push(args.map((arg) => arg.value).join(" "));
  });
  const text = (selector) => ev((s) => {
    const el = document.querySelector(s);
    return el?.getClientRects().length ? el.innerText.replace(/\s+/g, " ").trim() : "";
  }, selector);
  const texts = (selector) => ev((s) => [...document.querySelectorAll(s)].map((el) => el.innerText.trim()), selector);
  const active = () => ev(() => `#${document.activeElement.id}`);
  const activate = async (selector) => {
    await focus(ev, selector);
    assert.equal(await active(), selector);
    await key("Enter");
  };
  const start = async (suffix = "") => {
    await open(page, "?theme=evolgit");
    await openWorkingTree(ev, workingTreePath + suffix);
    await installLiveRegions(ev);
  };
  const expanded = async (...expected) => {
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#files .file")].map((button) => {
      const diff = document.getElementById(button.getAttribute("aria-controls"));
      return [button.getAttribute("aria-expanded"), Boolean(diff.getClientRects().length)];
    })), expected.map((open) => [String(open), open]));
  };
  const summary = async (files, staged) => {
    assert.equal(await text("#file-summary"), files);
    assert.equal(await text("#revision-0 .revision-meta"), files);
    assert.equal(await text("#index-summary"), staged);
    assert.equal(await text("#commit-staged"), staged);
  };
  const initial = () => summary("4 changed files · 1 fully staged file", "2 files staged");
  const allStaged = () => summary("4 changed files · 4 fully staged files", "4 files staged");
  const closeDraft = async () => {
    await key("Escape");
    // The dialog's queued close event restores focus again. Let it run before focusing a stage control.
    await settleScroll(ev, "#commit-open");
    assert.equal(await active(), "#commit-open");
  };
  const saveDraft = async () => {
    await activate("#commit-open");
    await enter(ev, "#commit-message", draft);
    await enter(ev, "#commit-body", body);
    await closeDraft();
    assert.equal(await text("#commit-draft"), draft);
  };
  const written = async (message) => {
    await waitFor(ev, (m) => document.querySelector("#status").textContent === m, message, message);
    assertPoliteAnnouncements(await readLiveRegions(ev), [message], message);
    assert.equal(await text("#write-status"), "");
  };
  const write = async (selector, message) => {
    await clearLiveRegions(ev);
    await activate(selector);
    await written(message);
  };

  await size(1024, 640);
  await start();
  await initial();
  assert.equal(await text("#detail-heading"), "Working tree");
  assert.deepEqual(await texts('#working-tree-actions[role=toolbar][aria-label="Working tree actions"] button'),
    ["Expand all", "Collapse all", "Unified", "Split", "Stage all", "Discard all…", "Stash changes…"]);
  assert.deepEqual(await controlLayoutIssues(ev, "#working-tree-actions"), []);
  assert.deepEqual(await texts('#files[aria-label="Changed files"] .file strong'), ["editor.ts", "guide.md", "logo.png", "notes.txt"]);
  await expanded(true, false, false, false);
  const visibleDiff = await ev(() => {
    const area = document.querySelector("#repository-inspector .inspector-scroll");
    const diff = document.querySelector("#diff").getBoundingClientRect();
    return Math.min(area.getBoundingClientRect().bottom, diff.bottom, innerHeight) - diff.top;
  });
  assert.ok(visibleDiff >= 150, `first diff shows ${visibleDiff}px of the board's 150px minimum`);
  assert.deepEqual(await texts("#diff .unified .line-code"), ["old heading", "new heading", "old editor", "new editor", "old footer", "new footer"]);
  await activate("#file-1");
  await waitForDiffs(ev);
  assert.equal(await active(), "#file-1");
  await expanded(true, true, false, false);
  assert.match(await text("#diff .patch-metadata"), /rename from docs\/manual.md rename to docs\/guide.md/);
  await press(call, " ", "Space", 32);
  await expanded(true, false, false, false);
  await activate("#collapse-all");
  await expanded(false, false, false, false);
  await activate("#expand-all");
  await waitForDiffs(ev);
  await expanded(true, true, true, true);
  await activate("#split-view");
  assert.deepEqual(await texts("#files .split-row .line-code"),
    ["old heading", "new heading", "old editor", "new editor", "old footer", "new footer", "New working notes", "Second line"]);
  assert.match(await text("#files > li:nth-child(3) [role=region]"), /Binary file/);
  assert.deepEqual(await ev(() => [...document.querySelectorAll("button")].filter((el) => /^(Unified|Split)$/.test(el.innerText))
    .map((el) => [el.id, el.getAttribute("aria-pressed")])), [["unified-view", "false"], ["split-view", "true"]]);
  assert.deepEqual(await ev(() => [...document.querySelectorAll("#files .diff-scroll")].filter((el) =>
    el.scrollHeight > el.clientHeight || el.scrollWidth > el.clientWidth).map((el) => el.id)), []);
  assert.deepEqual(await texts("#files .patch-row button"), []);
  console.log(`PASS: minimum-size toolbar, keyboard accordion, Unified/Split and one scroll region (${visibleDiff}px first diff)`);

  const before = await text("#files");
  const discard = "Discard is unavailable until Undo is verified on Windows and WSL.";
  const stash = "Stash changes will be available in a later slice.";
  const disabled = await ev(() => [...document.querySelectorAll('#stash-open, #discard-all, #files [id^="discard-"]')]
    .map((el) => [el.id, el.getAttribute("aria-disabled"), el.getAttribute("aria-describedby"), el.checkVisibility()]));
  assert.equal(disabled.length, 10, "Stash, bulk Discard, four files, three editor hunks and the new-file hunk");
  for (const [id, state, reason, visible] of disabled) {
    assert.equal(visible, true, id);
    assert.equal(state, "true", id);
    assert.equal(await text(`#${reason}`), id === "stash-open" ? stash : discard, id);
  }
  assert.deepEqual(await texts("[data-action=stage-hunk] + button"), Array(3).fill("Discard hunk…"));
  for (const selector of ["#stash-open", "#discard-all", "#discard-file-0", "#discard-hunk-0-0", "#discard-hunk-0-1", "#discard-hunk-3-0"]) {
    await revealAndClick(ev, call, selector);
    await activate(selector);
  }
  await press(call, "s", "KeyS", 83, 10); // Ctrl+Shift+S
  assert.equal(await ev(() => document.querySelector(".tree-confirm, #confirm-discard, #discard-undo, #undo-discard, #stash-composer, dialog[open]")), null);
  assert.equal(await text("#files"), before);
  assert.equal(await text("#write-status"), "");
  await initial();
  assert.deepEqual(await readLiveRegions(ev), []);
  assert.deepEqual(errors, []);
  console.log("PASS: visible disabled reasons, inert file/hunk/bulk Discard and Stash, no confirmation or Undo");

  await saveDraft();
  // M1: the document must cancel the activation events themselves, not just ignore a duplicate IPC request.
  assert.deepEqual(await ev(() => {
    const bulk = document.querySelector("#stage-all"), file = document.querySelector("#stage-file");
    const dispatch = (type, key, repeat = false) => document.activeElement.dispatchEvent(
      new KeyboardEvent(type, { key, repeat, bubbles: true, cancelable: true }));
    bulk.focus();
    const repeated = dispatch("keydown", "Enter", true);
    const fresh = dispatch("keydown", " ");
    file.focus();
    return [repeated, fresh, dispatch("keyup", " ")];
  }), [false, true, false]);
  await activate("#hunk-1-file-0");
  assert.equal(await text('#diff .hunk-pick[aria-pressed=true]'), "@@ -12 +12 @@");
  await write("#stage-1", "Staged hunk 1 · editor.ts");
  assert.deepEqual(await texts("#diff [data-action=stage-hunk]"), ["Unstage hunk", "Unstage hunk", "Stage hunk"]);
  await initial(); // Partial staging counts the editor once, not once per hunk.
  await write("#stage-1", "Unstaged hunk 2 · editor.ts");
  assert.deepEqual(await texts("#diff [data-action=stage-hunk]"), ["Unstage hunk", "Stage hunk", "Stage hunk"]);
  await write("#stage-file-3", "Staged file · notes.txt");
  await summary("4 changed files · 2 fully staged files", "3 files staged");
  await write("#stage-file", "Unstaged file · notes.txt");
  await initial();
  assert.equal(await ev(() => document.querySelector("#stage-all").title), "git add -A");
  await write("#stage-all", "Staged 4 files");
  await allStaged();
  assert.equal(await text("#stage-all"), "Unstage all");
  assert.equal(await ev(() => document.querySelector("#stage-all").title), "git restore --staged -- .");
  await activate("#commit-open");
  assert.deepEqual(await texts("#commit-staged-list .commit-staged-path"),
    ["src/editor.ts", "docs/manual.md → docs/guide.md", "assets/logo.png", "notes.txt"]);
  assert.deepEqual(await ev(() => [document.querySelector("#commit-message").value, document.querySelector("#commit-body").value]), [draft, body]);
  await closeDraft();
  await write("#stage-all", "Unstaged 4 files");
  await summary("4 changed files · 0 fully staged files", "Nothing staged");
  assert.equal(await text("#commit-draft"), draft);
  assert.equal(await text("#stage-all"), "Stage all");
  console.log("PASS: stage/unstage reviewed hunk, file and bulk; index, history, composer and draft agree");

  const chooseTree = async (index, name) => {
    await ev((index) => document.querySelectorAll(".worktree-list [role=option]")[index].click(), index);
    await waitFor(ev, (name) => document.querySelector("#file-0 strong")?.textContent === name, name, name);
    await waitForDiffs(ev);
  };
  await chooseTree(1, "linked.txt");
  await summary("1 changed file · 0 fully staged files", "Nothing staged");
  await write("#stage-all", "Staged 1 file");
  await summary("1 changed file · 1 fully staged file", "1 file staged");
  await openWorkingTree(ev, `${workingTreePath}-peer`);
  await initial();
  await expanded(true, false, false, false);
  assert.equal(await text("#commit-draft"), "No message yet");
  await write("#stage-all", "Staged 4 files");
  await click(ev, '#repo-tabs [role=tab][aria-selected=false]');
  assert.equal(await text("#file-0 strong"), "linked.txt");
  await summary("1 changed file · 1 fully staged file", "1 file staged");
  await activate("#commit-open");
  assert.deepEqual(await texts("#commit-staged-list .commit-staged-path"), ["linked.txt"]);
  await key("Enter", 2);
  await waitFor(ev, () => document.querySelector("#diff-empty")?.getClientRects().length, "the committed worktree to be clean");
  assert.equal(await text("#diff-empty"), "No changes in the working tree");
  await summary("No local changes", "Nothing staged");
  await chooseTree(0, "editor.ts");
  await summary("4 changed files · 0 fully staged files", "Nothing staged");
  await expanded(true, true, true, true);
  assert.equal(await text('#split-view[aria-pressed=true]'), "Split");
  assert.equal(await text('#files [aria-current=true] strong'), "notes.txt");
  await click(ev, '#repo-tabs [role=tab][aria-selected=false]');
  await allStaged();
  await expanded(true, false, false, false);
  assert.equal(await text('#unified-view[aria-pressed=true]'), "Unified");
  console.log("PASS: tab selection, diff state, linked index, commit and clean state are isolated");

  await start("-reopen");
  await activate("#file-3");
  await waitForDiffs(ev);
  assert.deepEqual(await texts("#diff .line-code"), ["New working notes", "Second line"]);
  await activate("#file-3");
  await activate("#file-3");
  await waitFor(ev, () => document.querySelector("#write-message")?.textContent.includes("Review"), "refresh on reopening notes");
  assert.deepEqual(await texts("#diff .line-code"), ["External notes"]);
  assert.equal(await text("#diff .update-badge"), "Changed");
  assert.equal(await text("#write-message"), "notes.txt changed on disk. The diff was refreshed. Review it before staging.");
  await initial();
  console.log("PASS: reopening a loaded diff after an external edit refreshes the content without staging");

  await start("-changing");
  await clearLiveRegions(ev);
  await activate("#file-3");
  await waitForDiffs(ev);
  const changing = "notes.txt keeps changing on disk. Use Refresh (F5) when it settles.";
  assert.equal(await text("#write-message"), changing);
  assertPoliteAnnouncements(await readLiveRegions(ev), [changing], changing);
  assert.equal(await text("#diff .update-badge"), "Changed");
  assert.equal(await text("#retry-write"), "");
  await initial();
  await key("F5");
  await waitFor(ev, () => document.querySelector("#diff .line-code")?.textContent === "Settled notes", "manual refresh after repeated drift");
  assert.equal(await text("#write-status"), "");
  await initial();
  console.log("PASS: repeated drift stops after one automatic refresh; manual Refresh recovers");

  await start("-lazy");
  await activate("#file-3");
  await waitForDiffs(ev);
  assert.deepEqual(await texts("#diff .line-code"), ["External notes"]);
  assert.equal(await text("#diff .update-badge"), "Changed");
  assert.equal(await text("#retry-write"), "");
  await initial();
  console.log("PASS: stale lazy expansion refreshes the diff without staging");

  await start("-lazy");
  await write("#stage-file", "Staged file · editor.ts");
  await activate("#file-3");
  await waitForDiffs(ev);
  assert.deepEqual(await texts("#diff .line-code"), ["New working notes", "Second line"]);
  assert.equal(await text("#write-status"), "");
  assert.equal(await text("#diff .update-badge"), "");
  console.log("PASS: expanding a second file after staging uses the refreshed review token");

  for (const kind of ["locked", "write-locked", "busy"]) {
    await start(`-${kind}`);
    await saveDraft();
    await clearLiveRegions(ev);
    const locked = kind.endsWith("locked");
    const message = locked ? `${lock} Still busy` : busy;
    await atCooldownBoundary(ev, async (advance) => {
      await activate("#stage-all");
      if (kind === "locked") {
        await waitFor(ev, () => document.querySelector("#write-message").innerText.includes("Retrying…"), "the lock counter");
        assert.match(await text("#write-message"), /Retrying… attempt [1-5] of 5$/);
        assert.equal(await text("#retry-write"), "");
        assert.equal(await text("#show-lock-details"), "");
        assert.equal(await text('#stage-all[aria-disabled=true]'), "Stage all");
        assert.equal(await text('#commit-open[aria-disabled=true]'), "Commit…");
      }
      await waitFor(ev, () => document.querySelector("#retry-write")?.getClientRects().length, `${kind} refusal with Retry`);
      assert.equal(await text("#write-message"), message);
      const waits = kind === "locked" ? [1, 2, 3, 4, 5].map((n) => `${lock} Retrying… attempt ${n} of 5`) : [];
      assertPoliteAnnouncements(await readLiveRegions(ev), [...waits, message], kind);
      await initial();
      assert.equal(await text("#commit-draft"), draft);
      assert.equal(await text("#show-lock-details"), locked ? "Details" : "");
      if (locked) {
        assert.equal(await text("#lock-details"), "");
        await activate("#show-lock-details");
        assert.match(await text("#lock-details"), /^\/repo\/\.git\/index.lock · EvolGit never deletes this file\./);
      }
      await advance(599);
      await activate("#retry-write");
      await activate("#stage-all");
      assert.equal(await text("#write-message"), message, "both routes remain on cooldown");
      await advance(600);
      await clearLiveRegions(ev);
      await activate("#retry-write");
    });
    await written("Staged 4 files");
    await allStaged();
    assert.equal(await text("#commit-draft"), draft);
    console.log(`PASS: ${kind} refusal, unchanged index, 600 ms cooldown and Retry`);
  }
  for (const selector of ["#stage-all", "#stage-file", "#stage-1"]) {
    await start("-stale");
    await activate(selector);
    await waitFor(ev, () => document.querySelector("#write-message")?.textContent.includes("Review"), "refreshed review");
    const message = "editor.ts changed on disk after this diff was shown. The diff was refreshed. Review it, then stage again.";
    assert.equal(await text("#write-message"), message);
    assertPoliteAnnouncements(await readLiveRegions(ev), [message], message);
    assert.equal(await text("#diff .update-badge"), "Changed");
    assert.equal(await active(), selector);
    assert.equal(await text("#retry-write"), "", "a refreshed file or hunk cannot be substituted by ordinal");
    assert.ok((await texts("#diff .line-code")).includes("external edit"));
    if (selector === "#stage-1") assert.deepEqual(await texts("#diff .hunk.active .line-code"), ["old editor", "external edit"]);
    await initial();
  }
  assert.deepEqual(errors, []);
  console.log("PASS: stale bulk, file and hunk require fresh selection, no console errors or unhandled exceptions");
});
