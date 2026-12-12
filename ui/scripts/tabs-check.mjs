// Headless check of the repository tabs (slice 4 T12) in the mock build: the assertions of
// tests/design/specs/workbench-header-and-tabs.spec.mjs that apply to the app, run against the app instead of the
// board. The close confirmation (T13) is here too: the board's copy, its focus return, the pointer guard and the
// cooldown, the neighbour tab and the feedback line. The board's "Not found" badge (row 9) and the palette entry that
// closes a tab belong to other tasks (S7, row 4); what the app cannot reach without them is said in each scenario.
// Usage, from the repository root: node ui/scripts/tabs-check.mjs   (`pnpm --dir ui build:mock` first)
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { enter, press, waitFor } from "../../tests/design/lib/helpers.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const dialog = "#open-repository-dialog", trigger = "#open-repository";

await inChrome(async ({ open, size, ev, key, call, errors }) => {
  const failures = [];
  const click = (selector) => ev((s) => document.querySelector(s).click(), selector);
  const text = (selector) => ev((s) => {
    const el = document.querySelector(s);
    return el && el.getClientRects().length ? el.innerText.replace(/\s+/g, " ").trim() : "";
  }, selector);
  const active = () => ev(() => `#${document.activeElement.id}`);
  const focus = (selector) => ev((s) => document.querySelector(s).focus(), selector);
  const tabCount = () => ev(() => document.querySelectorAll("#repo-tabs [role=tab]").length);
  // The tab a path opens: the mock serves a distribution's repository at its Linux root, so /demo/wsl is "repo".
  const nameOf = (path) => path === "/demo/wsl" ? "repo" : path.split(/[\\/]+/).filter(Boolean).at(-1);
  const openPath = async (path, { existing = false } = {}) => {
    const before = await tabCount();
    await click(trigger);
    await waitFor(ev, (s) => document.querySelector(s)?.open === true, "the Open dialog", dialog);
    await enter(ev, "#open-path", path);
    await waitFor(ev, () => !document.querySelector("#open-submit").disabled, `the validation of ${path}`);
    await click("#open-submit");
    await waitFor(ev, (s) => !document.querySelector(s).open, "the Open dialog to close", dialog);
    if (existing) {
      await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Switched to"), "the switch announcement");
      return;
    }
    await waitFor(ev, (n) => document.querySelectorAll("#repo-tabs [role=tab]").length === n, `the tab of ${path}`, before + 1);
    // Open is available again once the tab's worktrees are read; its announcement follows them.
    const name = nameOf(path);
    await waitFor(ev, (n) => document.querySelector("#status")?.textContent.startsWith(`Opened ${n}.`), `the ${name} tab to read`, name);
  };
  // The selected tab, its name and its environment, as the strip shows them.
  const tabs = () => ev(() => [...document.querySelectorAll("#repo-tabs [role=tab]")].map((tab) => {
    const item = tab.parentElement;
    const close = [...item.children].find((child) => child !== tab);
    const box = tab.getBoundingClientRect(), closeBox = close?.getBoundingClientRect();
    return {
      id: tab.id, name: tab.querySelector("strong").textContent, environment: tab.querySelector(".meta").textContent,
      selected: tab.getAttribute("aria-selected") === "true", role: tab.getAttribute("role"),
      controls: tab.getAttribute("aria-controls"), keys: tab.getAttribute("aria-keyshortcuts"), title: tab.title,
      tabindex: tab.tabIndex, badge: tab.querySelector(".repo-not-found")?.hidden,
      item: item.className, children: item.children.length,
      close: close && {
        id: close.id, tag: close.tagName, label: close.getAttribute("aria-label"), inTab: tab.contains(close),
        width: closeBox.width, height: closeBox.height, tabindex: close.tabIndex,
      },
      height: box.height,
    };
  }));
  const selectedName = () => ev(() => document.querySelector('#repo-tabs [role="tab"][aria-selected="true"] strong')?.textContent);
  const geometry = (tabId) => ev((id) => {
    const item = document.querySelector(`#${id}`).parentElement;
    const box = item.getBoundingClientRect(), view = document.querySelector("#repo-tabs").getBoundingClientRect();
    return {
      name: item.querySelector("strong").textContent,
      scrollLeft: document.querySelector("#repo-tabs").scrollLeft,
      inside: box.left >= view.left - 1 && box.right <= view.right + 1,
    };
  }, tabId);
  const names = () => ev(() => [...document.querySelectorAll("#repo-tabs [role=tab] strong")].map((name) => name.textContent));
  // The close confirmation of T13: its copy lines in the board's order, its title and the control it opened from.
  const closeCopies = () => ev(() => [...document.querySelectorAll("#close-repository-copy p")]
    .filter((line) => !line.hidden && line.textContent.trim() !== "").map((line) => line.textContent));
  const closeTitle = () => ev(() => document.querySelector("#close-repository-title").textContent);
  const closeButtonOf = (name) => ev((n) => {
    const tab = [...document.querySelectorAll("#repo-tabs [role=tab]")].find((item) => item.querySelector("strong").textContent === n);
    return tab.parentElement.querySelector(".repo-tab-close").id;
  }, name);
  const closeName = (name) => ev((n) => {
    const tab = [...document.querySelectorAll("#repo-tabs [role=tab]")].find((item) => item.querySelector("strong").textContent === n);
    tab.parentElement.querySelector(".repo-tab-close").click();
  }, name);
  const waitClose = (label) => waitFor(ev, () => document.querySelector("#close-repository-dialog")?.open === true, label);
  const waitCloseGone = (label) => waitFor(ev, () => document.querySelector("#close-repository-dialog").open === false, label);
  const confirmClose = async (label) => {
    await click("#close-repository-confirm");
    await waitCloseGone(label);
  };
  const filesLine = (n) => n === 1 ? "1 changed file stays as it is." : `${n} changed files stay as they are.`;

  const scenario = async (label, test, { width = 1440, height = 900, theme = "evolgit" } = {}) => {
    await size(width, height);
    await open(page, `?theme=${theme}`);
    try {
      await waitFor(ev, (s) => document.querySelector(s) !== null, "the app", trigger);
      await test();
      console.log(`PASS: ${label}`);
    } catch (error) {
      failures.push(label);
      console.error(`FAIL: ${label}\n${error.stack}`);
    }
  };

  await scenario("no tab open shows the board's empty state, with Open and Clone", async () => {
    assert.equal(await ev(() => document.querySelector("#repo-empty").hidden), false);
    assert.equal(await text("#repo-empty h2"), "No repository open");
    assert.equal(await ev(() => Boolean(document.querySelector("#repo-empty > .icon"))), true);
    for (const [id, controls] of [["empty-open", "open-repository-dialog"], ["empty-clone", "clone-repository-dialog"]]) {
      const control = await ev((selector) => {
        const el = document.querySelector(`#${selector}`);
        const box = el.getBoundingClientRect();
        return {
          tag: el.tagName, popup: el.getAttribute("aria-haspopup"), controls: el.getAttribute("aria-controls"),
          width: box.width, height: box.height, text: el.innerText.trim(),
        };
      }, id);
      assert.deepEqual([control.tag, control.popup, control.controls], ["BUTTON", "dialog", controls], id);
      assert.ok(control.width >= 24 && control.height >= 24, `${id}: ${JSON.stringify(control)}`);
    }
    assert.equal(await text("#empty-open"), "Open repository");
    assert.equal(await text("#empty-clone"), "Clone repository");
    // The strip, the workspace, the caption and the environment are hidden while the empty state shows.
    assert.equal(await ev(() => document.querySelector("#repo-strip").hidden), true);
    assert.equal(await ev(() => document.querySelector("#repo-workspace").hidden), true);
    assert.equal(await ev(() => document.querySelector("#repo-name").hidden), true);
    assert.equal(await ev(() => document.querySelector("#title-environment").hidden), true);
    assert.equal(await tabCount(), 0);
    // Focus moves to #empty-open only when the last tab closes (T13 owns the close path); the empty state's own
    // controls open their dialogs and give focus back, with #empty-open as the opener.
    await click("#empty-open");
    await waitFor(ev, (s) => document.querySelector(s)?.open === true, "the Open dialog from the empty state", dialog);
    await key("Escape");
    await waitFor(ev, (s) => !document.querySelector(s)?.open && document.activeElement.id === "empty-open", "focus back on Open repository", dialog);
    await click("#empty-clone");
    await waitFor(ev, () => document.querySelector("#clone-repository-dialog")?.open === true, "the Clone dialog from the empty state");
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#clone-repository-dialog").open && document.activeElement.id === "empty-clone", "focus back on Clone repository");
    assert.equal(await ev(() => document.querySelector("#repo-empty").hidden), false, "no dialog opened anything");
  });

  await scenario("every open repository is one tab with an adjacent close button, and the newest is selected and focused", async () => {
    for (const path of ["/demo/main", "/demo/clean", "/demo/conflict"]) await openPath(path);
    const strip = await ev(() => {
      const title = document.querySelector("#repo-tabs").title;
      const list = document.querySelector("#repository-tablist");
      return {
        title, role: list.getAttribute("role"), label: list.getAttribute("aria-label"),
        keys: list.getAttribute("aria-keyshortcuts"), owns: list.getAttribute("aria-owns"),
        children: list.children.length, stripChildren: [...document.querySelector("#repo-tabs").children].map((child) => child.id),
        hidden: document.querySelector("#repo-strip").hidden,
        labelledby: document.querySelector("#repo-workspace").getAttribute("aria-labelledby"),
      };
    });
    assert.equal(strip.title, "Switch tabs with Alt+PageUp or Alt+PageDown");
    assert.deepEqual([strip.role, strip.label, strip.keys], ["tablist", "Open repositories", "Alt+PageUp Alt+PageDown"]);
    assert.equal(strip.owns, "repo-tab-0 repo-tab-1 repo-tab-2");
    assert.equal(strip.children, 0, "only the tabs are in the tablist, by aria-owns");
    assert.deepEqual(strip.stripChildren.filter(Boolean), ["repository-tablist"], "the tablist and then the items");
    assert.equal(strip.hidden, false);
    assert.equal(strip.labelledby, "repo-tab-2", "the workspace is the selected tab's panel");
    const info = await tabs();
    assert.deepEqual(info.map((tab) => tab.name), ["main", "clean", "conflict"]);
    assert.deepEqual(info.map((tab) => tab.environment), ["Linux", "Linux", "Linux"]);
    assert.deepEqual(info.map((tab) => tab.selected), [false, false, true]);
    assert.deepEqual(info.map((tab) => tab.id), ["repo-tab-0", "repo-tab-1", "repo-tab-2"]);
    for (const tab of info) {
      assert.deepEqual([tab.item, tab.children, tab.role, tab.controls], ["repo-tab-item", 2, "tab", "repo-workspace"], tab.id);
      assert.equal(tab.keys, "Control+W Delete");
      assert.match(tab.title, /Ctrl\+W/);
      assert.equal(tab.badge, true, "the Not found badge is rendered hidden (row 9)");
      assert.deepEqual([tab.close.tag, tab.close.inTab, tab.close.width, tab.close.height], ["BUTTON", false, 26, 26], tab.close.id);
      assert.equal(tab.close.label, `Close ${tab.name}`);
      assert.equal(tab.tabindex, tab.selected ? 0 : -1, "roving tabindex: the selected tab is the tab stop");
      assert.equal(tab.close.tabindex, tab.selected ? 0 : -1, "the close button follows its tab");
    }
    // Only one tab is in the tab order, and it is the selected one.
    assert.equal(await ev(() => [...document.querySelectorAll('#repo-tabs [role="tab"]')].filter((tab) => tab.tabIndex === 0).length), 1);
    assert.equal(await active(), "#repo-tab-2", "an Open focuses the tab it switched to");
    assert.equal(await ev(() => document.querySelector("#repo-name").textContent), "conflict");
    assert.equal(await ev(() => document.querySelector("#repo-name").hidden), false);
    assert.match(await text("#title-environment"), /Linux/);

    // Opening a repository again goes to the tab it already has; no second tab, no second handle (D2).
    await openPath("/demo/main", { existing: true });
    assert.equal(await tabCount(), 3, "an open repository adds no tab");
    assert.equal(await selectedName(), "main");
    assert.equal(await active(), "#repo-tab-0");
    assert.equal(await ev(() => document.querySelector("#repo-workspace").getAttribute("aria-labelledby")), "repo-tab-0");
  });

  await scenario("switching restores each tab's own worktree, changes, draft and environment", async () => {
    await openPath("/demo/main");
    await waitFor(ev, () => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden, "the Commit trigger");
    const options = () => ev(() => [...document.querySelectorAll(".worktree-list [role=option]")]
      .map((option) => ({ title: option.querySelector(".worktree-title").textContent, selected: option.getAttribute("aria-selected") === "true" })));
    const initial = await options();
    assert.ok(initial.length > 1, "the main scenario has more than one worktree");
    const other = initial.find((item) => !item.selected);
    assert.ok(other);
    await ev((title) => [...document.querySelectorAll(".worktree-list [role=option]")]
      .find((option) => option.querySelector(".worktree-title").textContent === title).click(), other.title);
    await waitFor(ev, (title) => [...document.querySelectorAll(".worktree-list [role=option]")]
      .find((option) => option.querySelector(".worktree-title").textContent === title)?.getAttribute("aria-selected") === "true",
    "the newly selected worktree", other.title);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Showing"), "the worktree announcement");
    const mainPanel = await text("#main");
    // Its commit draft, written in this tab only.
    await waitFor(ev, () => !document.querySelector("#commit-trigger").hidden, "the Commit trigger after the status");
    await click("#commit-open");
    await waitFor(ev, () => document.querySelector("#commit-composer")?.open === true, "the commit composer");
    await enter(ev, "#commit-message", "Slice 4 draft");
    await key("Escape");
    await waitFor(ev, () => document.querySelector("#commit-composer").open === false, "the composer to close");
    assert.equal(await text("#commit-draft"), "Slice 4 draft");

    // A second repository in its own tab: its own changes and no draft of the first tab's.
    await openPath("/demo/conflict");
    await waitFor(ev, () => !document.querySelector("#commit-trigger").hidden, "the conflict tab's Commit trigger");
    assert.equal(await ev(() => document.querySelector('#repo-tabs [aria-selected="true"]').id), "repo-tab-1");
    const conflictPanel = await text("#main");
    assert.notEqual(conflictPanel, mainPanel, "the two tabs show their own repository's changes");
    assert.equal(await text("#commit-draft"), "No message yet", "another tab never shows this tab's draft");

    // Back to the first tab: exactly what it had, never the conflict tab's changes.
    await click("#repo-tab-0");
    await waitFor(ev, () => document.querySelector("#repo-tab-0").getAttribute("aria-selected") === "true", "the first tab");
    assert.equal(await ev((title) => [...document.querySelectorAll(".worktree-list [role=option]")]
      .find((option) => option.querySelector(".worktree-title").textContent === title)
      ?.getAttribute("aria-selected"), other.title), "true", "the worktree this tab had");
    assert.equal(await text("#commit-draft"), "Slice 4 draft", "the draft this tab had");
    assert.equal(await text("#main"), mainPanel, "this tab's changes come back, never the other tab's");

    // Environments belong to the tab too: a repository served by a distribution and one served by the host.
    await openPath("/demo/wsl");
    assert.match(await text("#title-environment"), /WSL · Debian/);
    await click("#repo-tab-0");
    assert.match(await text("#title-environment"), /Linux/);
    await click("#repo-tab-2");
    assert.match(await text("#title-environment"), /WSL · Debian/);
    assert.equal(await ev(() => document.querySelector("#repo-name").textContent), "repo");
  });

  await scenario("one line of tabs with horizontal scroll; arrows, Home/End and Alt+Page keys reach every tab", async () => {
    for (const path of [
      "/demo/main", "/demo/clean", "/demo/conflict", "/demo/commit/hook", "/demo/commit/identity",
      "/demo/commit/signing", "/demo/wsl", "C:\\demo\\main",
    ]) await openPath(path);
    const strip = await ev(() => {
      const list = document.querySelector("#repo-tabs");
      const style = getComputedStyle(list);
      const items = [...list.querySelectorAll(".repo-tab-item")];
      return {
        tabs: items.length, wrap: style.flexWrap, overflowX: style.overflowX,
        scroll: list.scrollWidth, client: list.clientWidth,
        tops: new Set(items.map((item) => Math.round(item.getBoundingClientRect().top))).size,
        heights: new Set(items.map((item) => Math.round(item.getBoundingClientRect().height))).size,
      };
    });
    assert.deepEqual([strip.tabs, strip.tops, strip.heights, strip.wrap], [8, 1, 1, "nowrap"], JSON.stringify(strip));
    assert.ok(["auto", "scroll"].includes(strip.overflowX) && strip.scroll > strip.client, `the strip scrolls: ${JSON.stringify(strip)}`);
    assert.equal(await tabCount(), 8, "no tab limit");
    assert.equal(new Set((await tabs()).map((tab) => tab.id)).size, 8);
    assert.equal(new Set((await tabs()).map((tab) => tab.close.id)).size, 8);

    // The arrows move one tab and wrap; Home and End go to the ends.
    await focus("#repo-tab-0");
    await press(call, "ArrowRight", "ArrowRight", 39);
    assert.equal(await active(), "#repo-tab-1");
    assert.equal(await selectedName(), "clean");
    await press(call, "Home", "Home", 36);
    assert.equal(await active(), "#repo-tab-0");
    await press(call, "ArrowLeft", "ArrowLeft", 37);
    assert.equal(await active(), "#repo-tab-7", "ArrowLeft wraps to the last tab");
    await press(call, "ArrowRight", "ArrowRight", 39);
    assert.equal(await active(), "#repo-tab-0", "ArrowRight wraps to the first tab");
    await press(call, "End", "End", 35);
    assert.equal(await active(), "#repo-tab-7");
    const last = await geometry("repo-tab-7");
    assert.equal(last.name, "main");
    assert.ok(last.scrollLeft > 0 && last.inside, `the active tab is scrolled into view: ${JSON.stringify(last)}`);
    await press(call, "Home", "Home", 36);
    assert.equal(await active(), "#repo-tab-0");
    assert.equal((await geometry("repo-tab-0")).inside, true, "Home reveals the first tab");

    // Alt+PageDown and Alt+PageUp cycle the tabs, with wrap.
    await press(call, "PageDown", "PageDown", 34, 1);
    assert.equal(await active(), "#repo-tab-1");
    await press(call, "PageUp", "PageUp", 33, 1);
    assert.equal(await active(), "#repo-tab-0");
    await press(call, "PageUp", "PageUp", 33, 1);
    assert.equal(await active(), "#repo-tab-7", "Alt+PageUp wraps to the last tab");
    assert.equal(await selectedName(), "main");

    // A tab focused while the strip is scrolled to its start is revealed.
    await focus("#repo-tab-0");
    await ev(() => { document.querySelector("#repo-tabs").scrollLeft = 0; });
    await focus("#repo-tab-7");
    const focused = await geometry("repo-tab-7");
    assert.ok(focused.scrollLeft > 0 && focused.inside, `a focused off-screen tab is revealed: ${JSON.stringify(focused)}`);

    // Every close button keeps the board's 26 × 26 px, however far the strip has scrolled.
    const closeBoxes = await ev(() => [...document.querySelectorAll("#repo-strip .repo-tab-close")]
      .map((close) => { const box = close.getBoundingClientRect(); return [Math.round(box.width), Math.round(box.height)]; }));
    assert.deepEqual(closeBoxes, Array.from({ length: 8 }, () => [26, 26]));
  }, { width: 900, height: 640 });

  await scenario("the active tab is scrolled into view when the strip changes selection", async () => {
    for (const path of ["/demo/main", "/demo/clean", "/demo/conflict", "/demo/commit/hook", "/demo/commit/identity", "/demo/wsl"]) {
      await openPath(path);
    }
    // The newest tab is the last one, so opening it already scrolled the strip to its end.
    assert.ok((await geometry("repo-tab-5")).scrollLeft > 0, "the opened tab is scrolled into view");
    await click("#repo-tab-0");
    assert.equal((await geometry("repo-tab-0")).inside, true, "selecting a tab reveals it");
    await click("#repo-tab-5");
    assert.equal((await geometry("repo-tab-5")).inside, true);
  }, { width: 900, height: 640 });

  await scenario("the close confirmation copies the board: title, the disk line, the changed files and the paused merge", async () => {
    await openPath("/demo/main");
    await openPath("/demo/clean");
    // The tab's own changes and branch, which the confirmation must repeat, come from what that tab shows.
    await click("#repo-tab-0");
    await waitFor(ev, () => document.querySelector("#repo-tab-0").getAttribute("aria-selected") === "true", "the main tab");
    const summary = await ev(() => document.querySelector("#main .summary")?.textContent ?? "");
    const changed = Number(/(\d+)/.exec(summary)?.[1] ?? 0);
    assert.ok(changed > 0, `the main tab has changes: ${summary}`);
    const branch = await ev(() => document.querySelector("#main .branch-name").textContent);
    await click(`#${await closeButtonOf("main")}`);
    await waitClose("the close confirmation for main");
    assert.equal(await closeTitle(), "Close main?");
    assert.deepEqual(await closeCopies(), ["Nothing is deleted from disk.", filesLine(changed), `The merge in ${branch} stays paused.`]);
    assert.equal(await active(), "#close-repository-cancel", "Cancel is focused on open");
    // Every close button now says it opens the confirmation (S11).
    const closeControls = await ev(() => [...document.querySelectorAll("#repo-strip .repo-tab-close")]
      .map((close) => [close.getAttribute("aria-haspopup"), close.getAttribute("aria-controls")]));
    assert.deepEqual(closeControls, [
      ["dialog", "close-repository-dialog"], ["dialog", "close-repository-dialog"],
    ]);
    // Cancel and Escape return focus to the close button that opened it.
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#close-repository-dialog").open && document.activeElement.id === "repo-close-0",
      "focus back on Close main");
    assert.equal(await ev(() => document.querySelector("#close-repository-dialog").open), false);
    assert.deepEqual(await names(), ["main", "clean"], "cancelling closes nothing");
    // A tab with no changes and no paused merge says only what stays on disk.
    await click("#repo-tab-1");
    await waitFor(ev, () => document.querySelector("#repo-tab-1").getAttribute("aria-selected") === "true", "the clean tab");
    await click(`#${await closeButtonOf("clean")}`);
    await waitClose("the close confirmation for clean");
    assert.equal(await closeTitle(), "Close clean?");
    assert.deepEqual(await closeCopies(), ["Nothing is deleted from disk."]);
    await click("#close-repository-cancel");
    await waitCloseGone("the cancelled close");
  });

  await scenario("Delete and Ctrl+W open the same confirmation, and Escape/Cancel restore the control that opened it", async () => {
    await openPath("/demo/main");
    await openPath("/demo/clean");
    await focus("#repo-tab-0");
    await press(call, "Delete", "Delete", 46);
    await waitClose("the Delete confirmation");
    assert.equal(await active(), "#close-repository-cancel");
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#close-repository-dialog").open && document.activeElement.id === "repo-tab-0",
      "focus back on the tab Delete closed from");
    assert.deepEqual(await names(), ["main", "clean"], "Escape on the Delete confirmation closes nothing");
    // Ctrl+W asks for the current tab, not the focused one: select main, then its close button gets the focus back.
    await click("#repo-tab-0");
    await waitFor(ev, () => document.querySelector("#repo-tab-0").getAttribute("aria-selected") === "true", "the main tab");
    await press(call, "w", "KeyW", 87, 2);
    await waitClose("the Ctrl+W confirmation");
    assert.equal(await active(), "#close-repository-cancel");
    await click("#close-repository-cancel");
    await waitFor(ev, () => !document.querySelector("#close-repository-dialog").open && document.activeElement.id === "repo-close-0",
      "focus back on the current tab's close button");
    assert.deepEqual(await names(), ["main", "clean"]);
  });

  await scenario("an early pointer confirm asks for a second press before the tab closes (P2/P3)", async () => {
    await openPath("/demo/main");
    // The confirmation is opened and a pointer click (detail 1) is dispatched in the same task, so the click is
    // inside the guard's first 600 ms however slow the harness is; the guard's own words are then asserted.
    const guarded = await ev(() => {
      document.querySelector("#repo-close-0").click();
      document.querySelector("#close-repository-confirm").dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 }));
      return { open: document.querySelector("#close-repository-dialog").open, hint: document.querySelector("#close-repository-dialog [data-confirm-hint]").textContent };
    });
    assert.equal(guarded.open, true, "a pointer click in the first 600 ms does not confirm");
    assert.equal(guarded.hint, "Press again to confirm.", "the polite hint");
    assert.equal(await tabCount(), 1);
    // A second early attempt is announced again, and still confirms nothing.
    const again = await ev(() => {
      document.querySelector("#close-repository-confirm").dispatchEvent(
        new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 }));
      return { open: document.querySelector("#close-repository-dialog").open, hint: document.querySelector("#close-repository-dialog [data-confirm-hint]").textContent };
    });
    assert.equal(again.open, true);
    assert.ok(again.hint.startsWith("Press again to confirm."), again.hint);
    assert.equal(await tabCount(), 1);
    // A click after the guard confirms. Enter is never guarded either (detail 0).
    await new Promise((resolve) => setTimeout(resolve, 700));
    await ev(() => document.querySelector("#close-repository-confirm").dispatchEvent(
      new MouseEvent("click", { bubbles: true, cancelable: true, detail: 1 })));
    await waitCloseGone("the confirmed close");
    assert.equal(await tabCount(), 0);
  });

  await scenario("a confirmed close removes only that tab, selects the neighbour and finally shows the empty state", async () => {
    for (const path of ["/demo/main", "/demo/clean", "/demo/conflict"]) await openPath(path);
    assert.deepEqual(await names(), ["main", "clean", "conflict"]);
    // The middle tab: the next one is selected and focused, and the status line says what stayed untouched.
    await closeName("clean");
    await waitClose("the clean confirmation");
    await confirmClose("the confirmed close of clean");
    assert.deepEqual(await names(), ["main", "conflict"]);
    assert.equal(await selectedName(), "conflict");
    assert.equal(await active(), "#repo-tab-1");
    assert.equal(await text("#status"), "clean tab closed · Nothing deleted from disk");
    // The last tab in the strip has no next one: the previous one is selected and focused.
    await closeName("conflict");
    await waitClose("the conflict confirmation");
    await confirmClose("the confirmed close of conflict");
    assert.deepEqual(await names(), ["main"]);
    assert.equal(await selectedName(), "main");
    assert.equal(await active(), "#repo-tab-0");
    // Closing the last tab shows the board's empty state with focus on Open repository.
    await closeName("main");
    await waitClose("the last confirmation");
    await confirmClose("the confirmed close of main");
    assert.deepEqual(await names(), []);
    assert.equal(await ev(() => document.querySelector("#repo-empty").hidden), false);
    assert.equal(await ev(() => document.querySelector("#repo-strip").hidden), true);
    assert.equal(await active(), "#empty-open");
    assert.equal(await text("#status"), "main tab closed · Nothing deleted from disk");
  });

  await scenario("the draft line shows only for a tab with a draft, and closing that tab discards it", async () => {
    await openPath("/demo/main");
    await waitFor(ev, () => !document.querySelector("#commit-trigger").hidden, "the commit trigger");
    await click("#commit-open");
    await waitFor(ev, () => document.querySelector("#commit-composer")?.open === true, "the commit composer");
    await enter(ev, "#commit-message", "Slice 4 draft");
    await key("Escape");
    await waitFor(ev, () => document.querySelector("#commit-composer").open === false, "the composer to close");
    await closeName("main");
    await waitClose("the draft confirmation");
    assert.equal((await closeCopies()).at(-1), "Its unsaved commit message will be lost.");
    await click("#close-repository-cancel");
    await waitCloseGone("the cancelled close");
    // Another repository's tab has no draft: it never mentions losing one.
    await openPath("/demo/clean");
    await closeName("clean");
    await waitClose("the clean confirmation");
    assert.equal((await closeCopies()).includes("Its unsaved commit message will be lost."), false);
    await key("Escape");
    await waitCloseGone("the cancelled clean close");
    // Closing the tab with the draft discards it: reopening the repository starts from an empty message.
    await closeName("main");
    await waitClose("the main confirmation");
    await confirmClose("the confirmed close of main");
    await openPath("/demo/main");
    await waitFor(ev, () => !document.querySelector("#commit-trigger").hidden, "the reopened commit trigger");
    assert.equal(await text("#commit-draft"), "No message yet");
  });

  await scenario("a refused close is reported in context, the tab stays, and the same close waits 600 ms (M2)", async () => {
    await openPath("/demo/close/fail");
    await closeName("fail");
    await waitClose("the close confirmation");
    await confirmClose("the refused close");
    await waitFor(ev, () => document.querySelector(".banner.error")
      ?.textContent.includes("The EvolGit agent stopped working"), "the close refusal banner");
    assert.deepEqual(await names(), ["fail"], "a refused close keeps the tab");
    // M2: the same close is on cooldown for 600 ms, whichever route asks.
    await click(`#${await closeButtonOf("fail")}`);
    assert.equal(await ev(() => document.querySelector("#close-repository-dialog").open), false,
      "a close that just failed does not reopen at once");
    await new Promise((resolve) => setTimeout(resolve, 700));
    await click(`#${await closeButtonOf("fail")}`);
    await waitClose("the close confirmation after the cooldown");
    await key("Escape");
    await waitCloseGone("the cancelled close");
  });

  await scenario("a refused Open adds no tab and keeps the tabs that are open", async () => {
    await openPath("/demo/main");
    await click(trigger);
    await waitFor(ev, (s) => document.querySelector(s)?.open === true, "the Open dialog", dialog);
    await enter(ev, "#open-path", "/demo/errors/agent_failed");
    await waitFor(ev, () => document.querySelector("#open-validation").textContent.includes("Not a Git repository"), "the refusal");
    assert.equal(await ev(() => document.querySelector("#open-submit").disabled), true, "a refused path cannot be opened");
    await key("Escape");
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    assert.equal(await tabCount(), 1);
    assert.equal(await selectedName(), "main");
    assert.deepEqual(await ev(() => [...document.querySelectorAll(".banner.error")].length), 0);
  });

  await scenario("Ctrl+, opens the themed Settings overlay and Escape returns focus to the header", async () => {
    await openPath("/demo/main");
    const before = await ev(() => location.href);
    const theme = await ev(() => document.documentElement.dataset.theme);
    await ev(() => document.body.focus());
    await press(call, ",", "Comma", 188, 2);
    await waitFor(ev, () => document.querySelector("#settings")?.open === true, "Settings from Ctrl+,");
    assert.equal(await ev(() => document.documentElement.dataset.theme), theme, "the overlay keeps the app's theme");
    assert.equal(await ev(() => location.href), before, "Settings never navigates the app");
    assert.equal(await ev(() => document.querySelector("#settings .category-rail [aria-controls=\"ssh-environments\"]").getAttribute("aria-current")), "true");
    await key("Escape");
    await waitFor(ev, () => document.querySelector("#settings").open === false && document.activeElement.id === "settings-link",
      "focus back on Settings");
    assert.deepEqual(await names(), ["main"], "Settings opens over the tab and closes nothing");
  });

  assert.deepEqual(errors, [], "page errors");
  if (failures.length) {
    console.error(`\n${failures.length} scenario(s) failed: ${failures.join(" | ")}`);
    process.exitCode = 1;
  } else {
    console.log("\nPASS: every repository tab scenario");
  }
});
