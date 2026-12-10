// Headless check of the commit composer (slice 3 T9) in the mock build: the assertions of
// tests/design/specs/commit-composer.spec.mjs that apply to the composer core, run against the app instead of the board.
// Usage, from the repository root: node ui/scripts/composer-check.mjs   (`pnpm --dir ui build:mock` first)
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { controlLayoutIssues, enter, mouseClick, press, renderedControlIssues, settleScroll, wait, waitFor } from "../../tests/design/lib/helpers.mjs";
import { assertConfirmHints, atCooldownBoundary } from "../../tests/design/specs/activation-assertions.mjs";
import { assertPoliteAnnouncements, clearLiveRegions, installLiveRegions, readLiveRegions } from "../../tests/design/lib/live-regions.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const advanced = "#commit-options";
const dialog = "#commit-composer", opener = "#commit-open", subject = "#commit-message", body = "#commit-body", submit = "#commit-submit";
const command = "#commit-command-details", status = "#commit-hook-status", cancel = "#commit-cancel";
// The path of the board's alert icon (#i-alert), which the app draws inline.
const alertPath = "m8 2 6 11H2Zm0 4v3m0 2h.01";
const draft = "fix: round course progress", details = "Keep fractional values until rendering.";
const modalAnnouncement = "commit-announcement", bannerAnnouncement = "commit-banner";

await inChrome(async ({ open, size, ev, key, call, errors }) => {
  const failures = [];
  const text = (selector) => ev((selector) => {
    const el = document.querySelector(selector);
    return el && el.getClientRects().length ? el.innerText.replace(/\s+/g, " ").trim() : "";
  }, selector);
  const visible = (selector) => ev((selector) => Boolean(document.querySelector(selector)?.getClientRects().length), selector);
  const value = (selector) => ev((selector) => document.querySelector(selector).value, selector);
  const active = () => ev(() => `#${document.activeElement.id}`);
  const focus = (selector) => ev((selector) => document.querySelector(selector).focus(), selector);
  const modalOpen = () => ev((selector) => document.querySelector(selector).matches(":modal"), dialog);
  const noHidden = async (label) => assert.deepEqual(await ev(() =>
    [...document.querySelectorAll("#commit-composer[hidden],#commit-composer [hidden]")]
      .filter((el) => el.getClientRects().length).map((el) => el.id || el.localName)), [], `${label}: elements with [hidden] must not render`);
  const insideViewport = async (selector) => {
    await settleScroll(ev, selector);
    const g = await ev((selector) => {
      const { x, y, width, height, right, bottom } = document.querySelector(selector).getBoundingClientRect();
      return { x, y, width, height, right, bottom, viewport: [innerWidth, innerHeight] };
    }, selector);
    assert.ok(g.width > 0 && g.height > 0 && g.x >= 0 && g.y >= 0 && g.right <= g.viewport[0] && g.bottom <= g.viewport[1],
      `${selector} must be inside the viewport: ${JSON.stringify(g)}`);
  };
  const type = async (selector, input) => {
    await focus(selector);
    assert.equal(await active(), selector, `${selector} should accept focus for typing`);
    await press(call, "a", "KeyA", 65, 2);
    await call("Input.insertText", { text: input });
    assert.equal(await value(selector), input);
    assert.equal(await active(), selector, `${selector} should keep focus after typing`);
  };
  const assertTrigger = async () => {
    assert.ok(await visible(opener), "Commit… remains rendered");
    assert.equal(await text(opener), "Commit…");
    if (await modalOpen()) return;
    const { root } = await call("DOM.getDocument", { depth: 0 });
    const { nodeId } = await call("DOM.querySelector", { nodeId: root.nodeId, selector: opener });
    const { nodes: [trigger] } = await call("Accessibility.getPartialAXTree", { nodeId, fetchRelatives: false });
    assert.equal(trigger.ignored, false);
    assert.equal(trigger.role.value, "button");
    assert.equal(trigger.name.value, "Commit…");
  };
  const openEditor = async (expectedFocus = subject) => {
    assert.equal(await modalOpen(), false, "editor is closed before opening");
    await assertTrigger();
    await mouseClick(ev, call, opener);
    assert.equal(await modalOpen(), true, "Commit trigger opens a native modal");
    assert.equal(await active(), expectedFocus);
    assert.equal(await text("#commit-subject-label"), "Subject");
    assert.ok(await visible(body));
  };
  const closedEditor = async () => {
    assert.equal(await modalOpen(), false, "editor is closed");
    assert.equal(await visible(dialog), false);
    assert.equal(await active(), opener, "focus returns to the Commit trigger");
    await assertTrigger();
  };
  // After a commit the trigger is hidden while the worktree is read again; focus returns to it when it comes back.
  const closedAfterCommit = async () => {
    await waitFor(ev, (selector) => !document.querySelector(selector).open, "the composer to close after the commit", dialog);
    await waitFor(ev, (selector) => document.activeElement === document.querySelector(selector), "focus back on the Commit trigger", opener);
    await closedEditor();
  };
  const commitEnabled = async (reason) => {
    assert.equal(await ev((selector) => document.querySelector(selector).getAttribute("aria-disabled"), submit), String(Boolean(reason)));
    assert.equal(await text("#commit-blocked"), reason);
  };
  const waitText = (selector, expected) => waitFor(ev, (selector, expected) => {
    const el = document.querySelector(selector);
    return el.getClientRects().length && el.innerText.trim().includes(expected);
  }, `${selector} to show ${expected}`, selector, expected);
  const announcements = async (label, expected, regions) => {
    const entries = (await readLiveRegions(ev)).filter(({ id }) => ["status", modalAnnouncement, bannerAnnouncement].includes(id));
    assertPoliteAnnouncements(entries, expected, label);
    assert.deepEqual(entries.map(({ id }) => id), regions, `${label}: live region`);
  };
  // A refused attempt shows its reason in a banner above Message (the announcement, no close button); "" = no banner.
  const banner = async (reason) => {
    assert.equal(await text("#commit-banner"), reason);
    assert.deepEqual(await ev(() => {
      const region = document.querySelector("#commit-banner"), note = region.querySelector(".commit-banner");
      return {
        role: region.getAttribute("role"), live: region.getAttribute("aria-live"), inside: region.closest("#commit-composer") !== null,
        above: region.nextElementSibling?.id === "commit-scroll", buttons: region.querySelectorAll("button,[role=button]").length,
        alertIcon: note?.querySelector(".icon") ? note.querySelector(".icon").querySelector("path").getAttribute("d") : null,
      };
    }), { role: "status", live: null, inside: true, above: true, buttons: 0, alertIcon: reason ? alertPath : null });
  };
  const draftFields = async () => [await value(subject), await value(body)];
  const preview = async () => {
    if (!await ev((selector) => document.querySelector(selector).open, command)) await mouseClick(ev, call, `${command} summary`);
    // The preview is asked for when the editor opens and arrives a moment later.
    await waitFor(ev, () => document.querySelector("#commit-command").textContent !== "", "the command preview");
    return text("#commit-command");
  };

  // S1: composer controls are at least 24×24 px, and a checkbox's whole row (its label) is the target.
  const targetIssues = () => ev(() => {
    const root = document.querySelector("#commit-composer");
    const issues = [];
    const shown = (el) => el.checkVisibility({ opacityProperty: true, visibilityProperty: true });
    const measure = (el, name) => {
      const { width, height } = el.getBoundingClientRect();
      if (width < 23.5 || height < 23.5) issues.push(`${name} is ${width}×${height}`);
    };
    for (const el of root.querySelectorAll("button,summary,select,textarea,input:not([type=checkbox]),[tabindex]")) if (shown(el)) measure(el, el.id || el.localName);
    for (const label of root.querySelectorAll("label.commit-check")) if (shown(label)) measure(label, `row of #${label.querySelector("input").id}`);
    return issues;
  });
  const layoutIssues = async (label) => {
    assert.deepEqual(await targetIssues(), [], `${label}: targets must be at least 24×24 px`);
    assert.deepEqual(await renderedControlIssues(ev, dialog, { clipping: true }), [], `${label}: controls must not overlap or clip`);
  };
  const click = (selector) => ev((selector) => document.querySelector(selector).click(), selector);
  const checked = (selector) => ev((selector) => document.querySelector(selector).checked, selector);
  const activate = async (selector) => { await focus(selector); await key("Enter"); };
  // The command ends exactly with `commit -F -` plus the flags of `suffix`; the preview is asked for again after every change.
  const previewIs = async (suffix) => {
    if (!await ev((selector) => document.querySelector(selector).open, command)) await mouseClick(ev, call, `${command} summary`);
    const pattern = `commit -F -${suffix.replace(/[-+.*?^${}()|[\]\\]/g, "\\$&")}$`;
    await waitFor(ev, (pattern) => new RegExp(pattern).test(document.querySelector("#commit-command").textContent), `the command to match ${pattern}`, pattern);
  };
  const rewordOnly = async () => { await focus("#commit-amend-mode"); assert.equal(await active(), "#commit-amend-mode"); await key("End"); };

  // The Commits settings live in Settings › Git: open the overlay, change the setting and close it again (Escape).
  const withSettings = async (apply) => {
    await click("#settings-link");
    await waitFor(ev, () => document.querySelector("#settings")?.open === true, "Settings to open");
    await click('#settings .category-rail [aria-controls="git"]');
    await apply();
    await key("Escape");
    await waitFor(ev, () => document.querySelector("#settings")?.open === false, "Settings to close");
  };
  const toggleSetting = (id) => withSettings(() => mouseClick(ev, call, `#commit-settings label:has(#${id})`));
  const chooseSetting = (id, option) => withSettings(() => enter(ev, `#${id}`, option, "change"));
  const settingSwitches = () => ev(() => [...document.querySelectorAll("#commit-settings label.refresh-toggle")].map((row) => [
    row.querySelector(".group-title").innerText.trim(), row.querySelector("input").checked,
    [...row.querySelectorAll(".refresh-state")].find((state) => state.getClientRects().length)?.innerText.trim(),
  ]));

  // Open is a dialog from slice 4 on: its Path field is checked while typing and its button waits for a ready answer.
  const openPath = async (path) => {
    await click("#open-repository");
    await waitFor(ev, () => document.querySelector("#open-repository-dialog")?.open, "the Open dialog");
    await ev((p) => {
      const field = document.querySelector("#open-path");
      field.value = p;
      field.dispatchEvent(new Event("input", { bubbles: true }));
    }, path);
    await waitFor(ev, () => !document.querySelector("#open-submit").disabled, "a ready path");
    await click("#open-submit");
  };
  // A Recent row opens without a check, so a row that is no longer a repository ends in the error banner.
  const openRecentRow = async (name) => {
    await click("#open-repository");
    await waitFor(ev, () => document.querySelector("#open-repository-dialog")?.open && document.querySelector("#recent-repositories button"), "the Open dialog's Recent list");
    await ev((n) => [...document.querySelectorAll("#recent-repositories button")]
      .find((button) => button.querySelector("strong").textContent === n).click(), name);
  };

  const scenario = async (label, test, {
    path = "/demo/main", width = 1440, height = 900, noTrigger = false, recent, bare = false,
  } = {}) => {
    await size(width, height);
    await open(page, "?theme=evolgit");
    await installLiveRegions(ev);
    try {
      if (bare) await waitFor(ev, () => document.querySelector("#open-repository") !== null, "the app");
      else if (recent) await openRecentRow(recent);
      else await openPath(path);
      if (bare) { await wait(ev, 100); await test(); console.log(`PASS: ${label}`); return; }
      if (noTrigger) await waitFor(ev, () => /^Opened|unavailable/i.test(document.querySelector("#status")?.textContent) || document.querySelector(".banner"), "the repository to open");
      else await waitFor(ev, () => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden, "the Commit trigger");
      await wait(ev, 100);
      assert.equal(await modalOpen(), false);
      await noHidden("initial composer");
      await test();
      console.log(`PASS: ${label}`);
    } catch (error) {
      failures.push(label);
      console.error(`FAIL: ${label}\n${error.stack}`);
    }
  };

  await scenario("opens as a native modal on Subject, with Staged changes read-only and Command closed", async () => {
    await openEditor();
    assert.equal(await text("#commit-title"), "Commit");
    assert.equal(await ev((s) => document.querySelector(s).getAttribute("aria-labelledby"), dialog), "commit-title");
    assert.equal(await text("#commit-message-title"), "Message");
    assert.equal(await text("#commit-staged-title"), "Staged changes");
    assert.match(await text("#commit-staged-list"), /^rename me\.txt → renamed file\.txt\s+Renamed$/);
    assert.equal(await ev(() => document.querySelector("#commit-staged-list li").querySelectorAll("button,input,select,textarea,a[href]").length), 0);
    assert.equal(await visible("#commit-staged-note"), false);
    assert.equal(await text("#commit-length"), "0 / 72");
    assert.equal(await text(submit), "Commit");
    assert.equal(await text(cancel), "Cancel");
    assert.equal(await text(`${command} summary`), "Command");
    assert.equal(await ev((s) => document.querySelector(s).open, command), false, "Command is closed by default");
    assert.equal(await visible("#commit-command"), false);
    await assertTrigger();
    await noHidden("open");
  });

  await scenario("nothing staged: the note replaces the list, the commit is blocked and Ctrl+Enter explains it", async () => {
    await openEditor();
    assert.equal(await text("#commit-staged-note"), "Nothing staged");
    assert.equal(await visible("#commit-staged-list"), false);
    await commitEnabled("Stage changes to commit");
    await clearLiveRegions(ev);
    await key("Enter", 2);
    assert.equal(await modalOpen(), true, "a blocked Ctrl+Enter leaves the modal open");
    await commitEnabled("Stage changes to commit");
    await banner("Stage changes to commit");
    await announcements("Ctrl+Enter blocked", ["Stage changes to commit"], [bannerAnnouncement]);
    await noHidden("nothing staged");
  }, { path: "/demo/clean" });

  await scenario("a refused click on the primary button with nothing staged shows the banner and leaves focus where it is", async () => {
    await openEditor();
    await commitEnabled("Stage changes to commit");
    await banner("");
    await clearLiveRegions(ev);
    await activate(submit);
    await banner("Stage changes to commit");
    assert.equal(await active(), submit, "no control in the editor fixes it: focus stays");
    await commitEnabled("Stage changes to commit");
    await announcements("primary button blocked", ["Stage changes to commit"], [bannerAnnouncement]);
    await noHidden("refused with nothing staged");
    await layoutIssues("banner");
    // Reopening starts without it.
    await mouseClick(ev, call, cancel);
    await closedEditor();
    await wait(ev, 650);
    await openEditor();
    await banner("");
  }, { path: "/demo/clean" });

  await scenario("a commit needs a subject; the counter says when it is long", async () => {
    await openEditor();
    await commitEnabled("Enter a commit subject");
    await clearLiveRegions(ev);
    await key("Enter", 2);
    assert.equal(await modalOpen(), true);
    await banner("Enter a commit subject");
    await announcements("Ctrl+Enter blocked", ["Enter a commit subject"], [bannerAnnouncement]);
    await type(subject, draft);
    await banner("");
    await commitEnabled("");
    assert.equal(await text("#commit-length"), `${draft.length} / 72`);
    await type(subject, "x".repeat(80));
    assert.equal(await text("#commit-length"), "Subject is long · 80 / 72");
    assert.equal(await ev(() => document.querySelectorAll("#commit-length .icon").length), 1);
    await commitEnabled("");
    await noHidden("subject typed");
  });

  await scenario("an empty subject shows the banner and sends focus to Subject; the banner is spoken once and goes when the subject is typed", async () => {
    await openEditor();
    await banner("");
    await clearLiveRegions(ev);
    await focus(submit);
    await key("Enter");
    await banner("Enter a commit subject");
    assert.equal(await active(), subject, "an empty subject sends focus to Subject");
    await commitEnabled("Enter a commit subject");
    await announcements("primary button blocked", ["Enter a commit subject"], [bannerAnnouncement]);
    assert.equal(await ev(() => document.querySelector("#commit-banner").nextElementSibling.id), "commit-scroll");
    assert.equal(await visible("#commit-announcement"), true, "the footer announcement region is not the one that spoke");
    // Other edits do not speak it again while the reason applies; the same refusal after the cooldown does, and refocuses Subject.
    await clearLiveRegions(ev);
    await type(body, details);
    await banner("Enter a commit subject");
    await announcements("typing in Body", [], []);
    await wait(ev, 650);
    await key("Enter", 2);
    await banner("Enter a commit subject");
    assert.equal(await active(), subject, "a repeated refusal focuses Subject again");
    await announcements("repeated refusal", ["Enter a commit subject"], [bannerAnnouncement]);
    await clearLiveRegions(ev);
    await type(subject, draft);
    await banner("");
    await commitEnabled("");
    await announcements("reason resolved", [], []);
    // A refusal is gone when the editor opens again.
    await enter(ev, subject, "");
    await focus(subject);
    await wait(ev, 650);
    await key("Enter", 2);
    await banner("Enter a commit subject");
    await key("Escape");
    await closedEditor();
    await wait(ev, 650);
    await openEditor();
    await banner("");
  });

  await scenario("the Command disclosure shows the IPC preview as display text and opens downwards", async () => {
    await openEditor();
    assert.match(await preview(), /commit -F -$/);
    assert.equal(await ev(() => {
      const preview = document.querySelector("#commit-preview");
      return [preview.querySelectorAll("a,button,input,select,textarea,[tabindex]").length, preview.querySelector("#commit-command").localName,
        preview.querySelector("#commit-command").children.length];
    }).then((r) => r.join()), "0,code,0");
    const g = await ev(() => {
      const wrapper = document.querySelector("#commit-command-details");
      const summary = wrapper.querySelector("summary").getBoundingClientRect();
      const contents = document.querySelector("#commit-preview").getBoundingClientRect();
      return { open: wrapper.open, summaryBottom: summary.bottom, contentTop: contents.top, contentHeight: contents.height };
    });
    assert.ok(g.open && g.contentHeight > 0 && g.contentTop >= g.summaryBottom, `Command must open downward: ${JSON.stringify(g)}`);
    await insideViewport(submit);
    await noHidden("Command open");
    await mouseClick(ev, call, `${command} summary`);
    assert.equal(await visible("#commit-command"), false, "Command closes again");
  });

  await scenario("Escape and Cancel keep the draft and return focus; reopening with a subject focuses Body", async () => {
    await openEditor();
    await type(subject, draft);
    await type(body, details);
    assert.equal(await text("#commit-draft"), draft);
    await key("Escape");
    await closedEditor();
    assert.equal(await text("#commit-draft"), draft);
    await openEditor(body);
    assert.deepEqual(await draftFields(), [draft, details]);
    await mouseClick(ev, call, cancel);
    await closedEditor();
    assert.equal(await text("#commit-draft"), draft);
    await openEditor(body);
    assert.deepEqual(await draftFields(), [draft, details]);
    await key("Escape");
    await closedEditor();
  });

  for (const [width, height, minBody] of [[1440, 900, 200], [1024, 640, 100]]) {
    await scenario(`a long draft keeps the trigger on one line, and the composer fits at ${width}×${height}`, async () => {
      // The trigger is in the Commits column and the modal is not; the modal is a native <dialog>; the page does not scroll.
      const layout = await ev(() => {
        const column = document.querySelector("#repository-history");
        const trigger = document.querySelector("#commit-trigger");
        return {
          triggerInCommits: column.contains(trigger) && trigger.contains(document.querySelector("#commit-open")),
          modalInCommits: column.contains(document.querySelector("#commit-composer")), native: document.querySelector("#commit-composer") instanceof HTMLDialogElement,
          triggerHeight: trigger.getBoundingClientRect().height, historyHeight: document.querySelector("#revisions").getBoundingClientRect().height,
          scrolls: document.scrollingElement.scrollWidth > innerWidth || document.scrollingElement.scrollHeight > innerHeight,
        };
      });
      assert.ok(layout.triggerInCommits && !layout.modalInCommits && layout.native && !layout.scrolls, JSON.stringify(layout));
      assert.ok(layout.triggerHeight > 0 && layout.triggerHeight <= 100, `the trigger is ${layout.triggerHeight}px tall`);
      if (width === 1024) assert.ok(layout.historyHeight >= 250, `the history is only ${layout.historyHeight}px tall with the trigger`);
      await insideViewport("#commit-open");
      const height0 = await ev(() => document.querySelector("#commit-draft").getBoundingClientRect().height);
      const triggerHeight = await ev(() => document.querySelector("#commit-trigger").getBoundingClientRect().height);
      await openEditor();
      await type(subject, `${draft} `.repeat(8).trim());
      const bodyHeight = await ev((s) => document.querySelector(s).getBoundingClientRect().height, body);
      assert.ok(bodyHeight >= minBody, `Body is ${bodyHeight}px, expected at least ${minBody}px`);
      for (const selector of [dialog, subject, submit, cancel]) await insideViewport(selector);
      assert.deepEqual(await controlLayoutIssues(ev, dialog, ["#commit-hook-log", "#commit-staged-list"]), [], "modal controls must not overlap or clip");
      await layoutIssues("long draft");
      assert.ok(await ev(() => document.scrollingElement.scrollWidth <= innerWidth && document.scrollingElement.scrollHeight <= innerHeight), "the page must not scroll");
      await key("Escape");
      await closedEditor();
      assert.equal(await ev(() => document.querySelector("#commit-draft").getBoundingClientRect().height), height0, "the draft summary stays on one line");
      assert.equal(await ev(() => document.querySelector("#commit-trigger").getBoundingClientRect().height), triggerHeight);
    }, { width, height });
  }

  const tabOrder = [subject, body, "#commit-coauthor", "#commit-add-coauthor", "#commit-amend", "#commit-skip-hooks", "#commit-signoff", "#commit-sign",
    "#commit-options summary", `${command} summary`, cancel, submit];
  const expectFocus = (selector) => ev((selector) => document.activeElement === document.querySelector(selector), selector);
  for (const filled of [false, true]) {
    await scenario(`Tab order and trap ${filled ? "with" : "without"} text`, async () => {
      await openEditor();
      if (filled) await type(subject, draft);
      const tabKey = { key: "Tab", code: "Tab", windowsVirtualKeyCode: 9 };
      for (const selector of tabOrder) {
        assert.ok(await expectFocus(selector), `expected focus on ${selector}, got ${await active()}`);
        if (selector === subject) await call("Input.dispatchKeyEvent", { ...tabKey, type: "rawKeyDown" });
        else if (selector === body) {
          await call("Input.dispatchKeyEvent", { ...tabKey, type: "rawKeyDown", autoRepeat: true });
          await call("Input.dispatchKeyEvent", { ...tabKey, type: "keyUp" });
        } else await key("Tab");
      }
      assert.equal(await active(), subject, "Tab wraps from Commit to Subject");
      await key("Tab", 8);
      assert.equal(await active(), submit, "Shift+Tab wraps from Subject to Commit");
      assert.equal(await modalOpen(), true);
    });
  }

  await scenario("co-author: invalid text is refused with a message, a valid one becomes a removable chip", async () => {
    await openEditor();
    const set = (selector, v) => ev((selector, v) => { const f = document.querySelector(selector); f.value = v; f.dispatchEvent(new Event("input", { bubbles: true })); }, selector, v);
    const click = (selector) => ev((selector) => document.querySelector(selector).click(), selector);
    await set("#commit-coauthor", "Not an email");
    await clearLiveRegions(ev);
    await click("#commit-add-coauthor");
    assert.equal(await active(), "#commit-coauthor");
    assert.match(await text("#commit-coauthor-error"), /Enter a name and email: Name <email>\./);
    assert.equal(await ev(() => document.querySelector("#commit-coauthor").getAttribute("aria-invalid")), "true");
    assert.equal(await text("#commit-coauthors"), "");
    await announcements("invalid co-author", ["Enter a name and email: Name <email>."], [modalAnnouncement]);
    await noHidden("invalid co-author");
    const coauthor = "Example User <user@example.invalid>";
    await set("#commit-coauthor", coauthor);
    await click("#commit-add-coauthor");
    assert.equal(await active(), "#commit-coauthor");
    assert.equal(await text("#commit-coauthor-error"), "");
    assert.equal(await value("#commit-coauthor"), "");
    assert.equal(await text("#commit-coauthors button"), coauthor);
    assert.equal(await ev(() => document.querySelector("#commit-coauthors button").getAttribute("aria-label")), `Remove co-author ${coauthor}`);
    assert.equal(await ev(() => document.querySelector("#commit-coauthors .profile-avatar").dataset.initials), "TL");
    await noHidden("valid co-author");
    await set("#commit-coauthor", "Other User <other@example.invalid>");
    await focus("#commit-coauthor");
    await key("Enter");
    assert.equal(await modalOpen(), true, "Enter in the co-author field adds it and never commits");
    assert.equal(await ev(() => document.querySelectorAll("#commit-coauthors button").length), 2);
    await key("Escape");
    await closedEditor();
    await openEditor();
    assert.equal(await ev(() => document.querySelectorAll("#commit-coauthors button").length), 2, "co-authors are part of the kept draft");
    await click("#commit-coauthors button");
    assert.equal(await active(), "#commit-coauthor");
    assert.equal(await ev(() => document.querySelectorAll("#commit-coauthors button").length), 1);
    await noHidden("co-author removed");
  });

  await scenario("Ctrl+Enter opens the modal, reports blocked writes and commits once when valid", async () => {
    const shortcut = () => key("Enter", 2);
    assert.equal(await modalOpen(), false);
    await shortcut();
    assert.equal(await modalOpen(), true);
    assert.equal(await active(), subject);
    await clearLiveRegions(ev);
    await shortcut();
    assert.equal(await modalOpen(), true, "invalid submission leaves the modal open");
    await commitEnabled("Enter a commit subject");
    await banner("Enter a commit subject");
    assert.equal(await active(), subject, "focus goes to the control that fixes it");
    await announcements("Ctrl+Enter blocked", ["Enter a commit subject"], [bannerAnnouncement]);
    await focus(body);
    await wait(ev, 650);
    await shortcut();
    await banner("Enter a commit subject");
    assert.equal(await active(), subject, "a repeated refusal focuses Subject again");
    await type(subject, draft);
    await banner("");
    await type(body, details);
    await key("Escape");
    await closedEditor();
    // The refused attempt armed the cooldown of this commit: the editor does not open again for 600 ms.
    await wait(ev, 650);
    await shortcut();
    assert.equal(await modalOpen(), true);
    assert.equal(await active(), body);
    assert.deepEqual(await draftFields(), [draft, details]);
    await clearLiveRegions(ev);
    await shortcut();
    await closedAfterCommit();
    assert.match(await text("#status"), /^Committed [0-9a-f]{7}\. Showing /);
    assert.equal(await text("#commit-draft"), "No message yet", "the draft is cleared after a commit");
    await waitFor(ev, () => document.querySelector("#commit-staged")?.innerText.trim() === "Nothing staged", "the trigger to show Nothing staged");
    await openEditor();
    assert.deepEqual(await draftFields(), ["", ""]);
    await commitEnabled("Stage changes to commit");
    assert.equal(await text("#commit-staged-note"), "Nothing staged");
    await mouseClick(ev, call, "label:has(#commit-amend)");
    assert.deepEqual(await draftFields(), [draft, details], "the committed message is loaded when amending");
  });

  await scenario("a hook that refuses keeps the draft and shows Git's output and the consequence", async () => {
    await openEditor();
    await type(subject, draft);
    await type(body, details);
    await clearLiveRegions(ev);
    await mouseClick(ev, call, submit);
    await waitText(status, "Git refused the commit (exit 1)");
    assert.equal(await text("#commit-hook-consequence"), "Nothing was committed");
    assert.match(await text("#commit-hook-log"), /lint: 2 problems/);
    assert.equal(await modalOpen(), true);
    assert.deepEqual(await draftFields(), [draft, details]);
    await commitEnabled("");
    await announcements("hook failure", ["Running hooks…", "Git refused the commit (exit 1) Nothing was committed"], [modalAnnouncement, modalAnnouncement]);
    await noHidden("hook failure");
    await layoutIssues("outcome");
    await key("Escape");
    await closedEditor();
    assert.equal(await text("#commit-draft"), draft, "the draft survives a failed commit");
  }, { path: "/demo/commit/hook" });

  await scenario("identity unset keeps the line breaks of the explanation", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Git does not know who you are");
    const log = await ev(() => { const el = document.querySelector("#commit-hook-log"); return { text: el.innerText, white: getComputedStyle(el).whiteSpace }; });
    assert.match(log.white, /pre-wrap|pre-line/);
    assert.match(log.text, /\ngit config --global user\.email/);
    assert.match(await text("#commit-hook-consequence"), /Run the commands in the details/);
    assert.equal(await modalOpen(), true);
    await noHidden("identity unset");
    await layoutIssues("outcome");
  }, { path: "/demo/commit/identity" });

  await scenario("a stale snapshot refreshes the staged summary and asks to review again; the second try commits", async () => {
    await openEditor();
    await type(subject, draft);
    assert.equal(await ev(() => document.querySelectorAll("#commit-staged-list li").length), 1);
    await mouseClick(ev, call, submit);
    await waitText(status, "The staged changes changed");
    await waitFor(ev, () => document.querySelectorAll("#commit-staged-list li").length === 2, "the refreshed staged list");
    assert.deepEqual(await draftFields(), [draft, ""]);
    await wait(ev, 650);
    await mouseClick(ev, call, submit);
    await closedAfterCommit();
  }, { path: "/demo/commit/stale" });

  await scenario("Stop stops a running hook; Cancel and Escape close the editor and the commit goes on", async () => {
    await chooseSetting("hook-output", "Always");
    await openEditor();
    await type(subject, draft);
    await clearLiveRegions(ev);
    await mouseClick(ev, call, submit);
    await waitText(status, "Running hooks…");
    await waitText("#commit-hook-log", "Waiting for lint checks to finish…");
    assert.equal(await text("#commit-hook-stop"), "Stop");
    assert.equal(await visible("#commit-hook-actions"), true);
    assert.equal(await visible("#commit-hook-retry"), false);
    assert.equal(await visible("#commit-hook-skip"), false);
    assert.equal(await visible("#commit-hook-consequence"), false);
    assert.match(await text("#commit-hook-log"), /^running pre-commit Waiting for lint checks to finish…$/);
    assert.equal(await ev(() => document.querySelector("#commit-hook-log").getAttribute("aria-label")), "Hook output");
    await waitText("#commit-blocked", "Commit in progress");
    assert.equal(await ev(() => document.querySelector("#commit-message").readOnly), true);
    assert.equal(await ev(() => document.querySelector("#commit-add-coauthor").disabled), true);
    assert.equal(await ev(() => document.querySelector("#commit-amend").closest("fieldset").disabled), true);
    await noHidden("hook running");
    await layoutIssues("hook running");
    await activate("#commit-hook-stop");
    await waitText(status, "Hook stopped. Nothing was committed.");
    assert.equal(await visible("#commit-hook-stop"), false);
    assert.equal(await active(), "#commit-submit", "focus moves to the primary button when Stop goes away");
    assert.match(await text("#commit-hook-log"), /Waiting for lint checks/, "what the hook said stays");
    assert.equal(await modalOpen(), true);
    assert.deepEqual(await draftFields(), [draft, ""]);
    await commitEnabled("");
    await announcements("stopped hook", ["Running hooks…", "Stopping the commit…", "Hook stopped. Nothing was committed."], [modalAnnouncement, modalAnnouncement, modalAnnouncement]);
    await noHidden("stopped hook");
    // Escape and Cancel close the editor while a hook runs; the commit keeps running and shows when the editor opens again.
    for (const closeWith of ["Escape", "Cancel"]) {
      await wait(ev, 650);
      await mouseClick(ev, call, submit);
      await waitText(status, "Running hooks…");
      if (closeWith === "Escape") await key("Escape"); else await mouseClick(ev, call, cancel);
      await closedEditor();
      assert.equal(await text("#commit-draft"), draft, "the draft is kept");
      await openEditor(body);
      assert.equal(await text(status), "Running hooks…", `the run is still shown after ${closeWith}`);
      assert.equal(await visible("#commit-hook-stop"), true);
      await commitEnabled("Commit in progress");
      await activate("#commit-hook-stop");
      await waitText(status, "Hook stopped. Nothing was committed.");
    }
  }, { path: "/demo/commit/slow" });

  await scenario("a fresh Ctrl+Enter while a commit runs shows the banner without moving focus, and it goes when the run ends", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Running hooks…");
    await banner("");
    const focused = await active();
    await clearLiveRegions(ev);
    await key("Enter", 2);
    await banner("Commit in progress");
    assert.equal(await active(), focused, "no control fixes it: focus stays");
    await announcements("Ctrl+Enter while running", ["Commit in progress"], [bannerAnnouncement]);
    await activate("#commit-hook-stop");
    await waitText(status, "Hook stopped. Nothing was committed.");
    await banner("");
  }, { path: "/demo/commit/slow" });

  await scenario("a hook that finishes while the editor is closed says so on the status line, and the editor shows it when opened", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await key("Escape");
    await closedEditor();
    await waitFor(ev, () => document.querySelector("#status").textContent.startsWith("Git refused the commit (exit 1) Nothing was committed"), "the outcome on the status line");
    await wait(ev, 650);
    await openEditor(body);
    assert.equal(await text(status), "Git refused the commit (exit 1)");
    assert.equal(await text("#commit-hook-consequence"), "Nothing was committed");
    assert.match(await text("#commit-hook-log"), /lint: 2 problems/);
    assert.equal(await text("#commit-hook-retry"), "Retry");
    assert.equal(await text("#commit-hook-skip"), "Commit without hooks…");
    assert.deepEqual(await draftFields(), [draft, ""]);
  }, { path: "/demo/commit/hook" });

  // ---- T10: the Commit group (amend, skip hooks), Signing and Advanced -------------------------------------------------
  const stageAndDraft = async () => {
    await openEditor();
    await type(subject, draft);
    await type(body, details);
    assert.deepEqual(await draftFields(), [draft, details]);
    await commitEnabled("");
    await noHidden("expanded draft");
  };
  const scope = "Skip pre-commit and commit-msg hooks. prepare-commit-msg and post-commit still run";
  const skipHelp = "prepare-commit-msg and post-commit still run";
  const rowOf = (input) => `label:has(${input})`;

  for (const [path, name, staged] of [["/demo/main", "one staged file", 1], ["/demo/clean", "nothing staged", 0]]) {
    await scenario(`amend and skip hooks are available in the modal with ${name}`, async () => {
      await openEditor();
      assert.equal(await text("#commit-actions-title"), "Commit");
      for (const [selector, label] of [["#commit-amend", "Amend previous commit"], ["#commit-skip-hooks", "Skip pre-commit and commit-msg hooks"]]) {
        assert.ok(await visible(selector));
        assert.equal(await text(rowOf(selector)), label);
      }
      assert.equal(await ev(() => document.querySelector("#commit-amend").disabled), false);
      assert.equal(await visible("#commit-amend-reason"), false);
      assert.equal(await visible("#commit-amend-target"), false);
      assert.equal(await visible("#commit-confirm"), false);
      assert.equal(await text("#commit-signing-title"), "Signing");
      assert.equal(await text(`${advanced} summary`), "Advanced");
      assert.equal(await ev(() => document.querySelectorAll("#commit-staged-list li").length), staged);
      await noHidden(`${name} editor open`);
    }, { path });
  }

  await scenario("a branch with no commit cannot be amended, and says why", async () => {
    await openEditor();
    assert.equal(await ev(() => document.querySelector("#commit-amend").disabled), true);
    assert.equal(await text("#commit-amend-reason"), "This branch has no commit.");
    assert.equal(await ev(() => document.querySelector("#commit-amend").getAttribute("aria-describedby")), "commit-amend-reason");
    await noHidden("unborn");
  }, { path: "/demo/commit/unborn" });

  await scenario("a local HEAD is prefilled and reword-only replaces it without consuming the staged changes", async () => {
    await openEditor();
    await mouseClick(ev, call, rowOf("#commit-amend"));
    assert.equal(await checked("#commit-amend"), true, "the whole row of the checkbox is clickable");
    assert.equal(await text("#commit-replaces"), "Replaces 0123456 · Add the parser");
    assert.deepEqual(await draftFields(), ["Add the parser", "It reads the input."]);
    assert.match(await text("#commit-upstream"), /^Not on origin\/.+/);
    assert.equal(await text(submit), "Amend commit");
    assert.equal(await ev(() => document.querySelector("#commit-amend-mode").value), "include");
    assert.equal(await text("label[for=commit-amend-mode]"), "Changes to include");
    assert.equal(await text("label:has(#commit-reset-author)"), "Reset author to me (new author date)");
    await assertTrigger();
    await previewIs(" --amend");
    await rewordOnly();
    await previewIs(" --amend --only");
    assert.equal(await text("#commit-staged-note"), "Reword only · staged changes are not included");
    assert.equal(await visible("#commit-staged-list"), false);
    await click("#commit-reset-author");
    await previewIs(" --amend --only --reset-author");
    await click("#commit-reset-author");
    await type(subject, "fix: clarify progress calculation");
    assert.equal(await text("#commit-draft"), "fix: clarify progress calculation");
    assert.equal(await text("#commit-staged"), "1 file staged");
    await noHidden("reword only");
    await clearLiveRegions(ev);
    await activate(submit);
    await closedAfterCommit();
    assert.match(await text("#status"), /^Amended 0123456 → [0-9a-f]{7}\. Showing /);
    assert.equal(await text("#commit-draft"), "No message yet");
    assert.equal(await text("#commit-staged"), "1 file staged", "reword-only keeps the staged file");
    await openEditor();
    await click("#commit-amend");
    assert.equal(await value(subject), "fix: clarify progress calculation");
    assert.match(await text("#commit-replaces"), /^Replaces [0-9a-f]{7} · fix: clarify progress calculation$/);
    await noHidden("successful reword");
  });

  await scenario("turning Amend off brings back what was typed, and drops reword and reset author", async () => {
    await openEditor();
    await type(subject, "wip: typed first");
    await type(body, "notes");
    await click("#commit-amend");
    assert.deepEqual(await draftFields(), ["Add the parser", "It reads the input."]);
    await rewordOnly();
    await click("#commit-reset-author");
    await click("#commit-amend");
    assert.deepEqual(await draftFields(), ["wip: typed first", "notes"]);
    assert.equal(await visible("#commit-amend-target"), false);
    assert.equal(await visible("#commit-staged-list"), true, "the staged list is back");
    await click("#commit-amend");
    assert.equal(await ev(() => document.querySelector("#commit-amend-mode").value), "include");
    assert.equal(await checked("#commit-reset-author"), false);
  });

  await scenario("a published HEAD explains the force push and amending leaves a local one", async () => {
    await openEditor();
    await click("#commit-amend");
    await previewIs(" --amend");
    assert.equal(await text("#commit-replaces"), "Replaces 0123456 · Add the parser");
    assert.match(await text("#commit-upstream"), /already on origin\/[^.]+\. Amending replaces it; pushing it afterwards needs a force push, which EvolGit never does without asking\./);
    assert.equal(await ev(() => document.querySelectorAll("#commit-upstream .icon").length), 1);
    await noHidden("published amend warning");
    await activate(submit);
    await closedAfterCommit();
    assert.match(await text("#status"), /^Amended 0123456 → /);
    await openEditor();
    await click("#commit-amend");
    assert.match(await text("#commit-upstream"), /^Not on origin\//, "the amended commit is local");
  }, { path: "/demo/commit/published" });

  await scenario("skip confirmation names skipped and remaining hooks, including post-rewrite for amend", async () => {
    await stageAndDraft();
    await clearLiveRegions(ev);
    await click("#commit-skip-hooks");
    assert.match(await text("#commit-confirm"), /^Skip hooks for this commit\?/);
    assert.equal(await text("#commit-skip-scope"), `${scope}.`);
    assert.equal(await active(), "#commit-confirm-skip", "focus goes to the answer");
    assert.equal(await text("#commit-skip-help"), skipHelp);
    await commitEnabled("Confirm whether to skip hooks");
    await announcements("asking", ["Skip hooks for this commit? This skips pre-commit and commit-msg hooks only."], [modalAnnouncement]);
    await noHidden("plain skip confirmation");
    await banner("");
    await focus(subject);
    await clearLiveRegions(ev);
    await key("Enter", 2);
    await banner("Confirm whether to skip hooks");
    assert.equal(await active(), "#commit-confirm-skip", "a pending confirmation sends focus to its button");
    await announcements("Ctrl+Enter during the skip confirmation", ["Confirm whether to skip hooks"], [bannerAnnouncement]);
    await clearLiveRegions(ev);
    await activate("#commit-cancel-skip");
    await banner("");
    assert.equal(await checked("#commit-skip-hooks"), false);
    assert.equal(await active(), "#commit-submit");
    await announcements("cancelled", ["Pre-commit and commit-msg hooks will run."], [modalAnnouncement]);
    await previewIs("");
    await click("#commit-amend");
    await click("#commit-skip-hooks");
    assert.equal(await text("#commit-skip-scope"), `${scope}; post-rewrite still runs when amending.`);
    // Visually only the first part shows; the rest is read by screen readers (the board's acquire-live span).
    assert.equal(await text("#commit-skip-help"), `${skipHelp} ; post-rewrite still runs when amending`);
    await noHidden("amend skip confirmation");
    await activate("#commit-cancel-skip");
    assert.equal(await checked("#commit-skip-hooks"), false);
    await previewIs(" --amend");
    await click("#commit-amend");
    await click("#commit-skip-hooks");
    await clearLiveRegions(ev);
    await activate("#commit-confirm-skip");
    assert.equal(await checked("#commit-skip-hooks"), true);
    assert.equal(await visible("#commit-confirm"), false);
    await announcements("confirmed", ["Pre-commit and commit-msg hooks will be skipped."], [modalAnnouncement]);
    assert.equal(await text(submit), "Commit · hooks skipped");
    assert.equal(await ev(() => document.querySelectorAll("#commit-submit .icon").length), 1);
    await commitEnabled("");
    await previewIs(" --no-verify");
    await assertTrigger();
    await click("#commit-amend");
    assert.equal(await text(submit), "Amend commit · hooks skipped");
    await previewIs(" --amend --no-verify");
    await assertTrigger();
    // Answered once: unchecking and checking again does not ask again.
    await click("#commit-skip-hooks");
    assert.equal(await text(submit), "Amend commit");
    assert.equal(await visible("#commit-skip-help"), false, "the help is not permanent");
    await click("#commit-skip-hooks");
    assert.equal(await visible("#commit-confirm"), false);
    assert.equal(await checked("#commit-skip-hooks"), true);
    await noHidden("confirmed skip with amend");
    await key("Escape");
    await closedEditor();
  });

  await scenario("commit options and Advanced update the visible preview", async () => {
    await openEditor();
    await type(subject, draft);
    await commitEnabled("Stage changes to commit");
    assert.equal(await visible("#commit-allow-empty"), false, "Advanced is closed by default");
    assert.equal(await text(rowOf("#commit-signoff")), "Add Signed-off-by (-s)");
    assert.equal(await text("label[for=commit-sign]"), "Sign");
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#commit-sign option")].map((option) => option.label)),
      ["Follow Git configuration (signing is off)", "Sign this commit", "Do not sign this commit"]);
    await click("#commit-signoff");
    await enter(ev, "#commit-sign", "on", "change");
    await previewIs(" -s -S");
    await enter(ev, "#commit-sign", "off", "change");
    await mouseClick(ev, call, `${advanced} summary`);
    const geometry = await ev(() => {
      const summary = document.querySelector("#commit-options summary").getBoundingClientRect();
      const option = document.querySelector("#commit-allow-empty-option").getBoundingClientRect();
      return { open: document.querySelector("#commit-options").open, summaryBottom: summary.bottom, optionTop: option.top, height: option.height };
    });
    assert.ok(geometry.open && geometry.height > 0 && geometry.optionTop >= geometry.summaryBottom, `Advanced must open downward: ${JSON.stringify(geometry)}`);
    await mouseClick(ev, call, rowOf("#commit-allow-empty"));
    await commitEnabled("");
    assert.equal(await text("#commit-allow-empty-option"), "Allow empty commit");
    assert.equal(await text("#commit-staged-note"), "Nothing staged");
    await previewIs(" -s --no-gpg-sign --allow-empty");
    await layoutIssues("Advanced open");
    await noHidden("options");
    // The state of Advanced and the options survives closing the editor.
    await key("Escape");
    await closedEditor();
    await openEditor(body);
    assert.equal(await ev(() => document.querySelector("#commit-options").open), true);
    assert.equal(await checked("#commit-allow-empty"), true);
    assert.equal(await checked("#commit-signoff"), true);
    assert.equal(await value("#commit-sign"), "off");
    await mouseClick(ev, call, `${advanced} summary`);
    assert.equal(await visible("#commit-allow-empty"), false);
  }, { path: "/demo/clean" });

  await scenario("an allowed empty commit goes through with nothing staged", async () => {
    await openEditor();
    await type(subject, "chore: mark the release");
    await mouseClick(ev, call, `${advanced} summary`);
    await mouseClick(ev, call, rowOf("#commit-allow-empty"));
    await key("Enter", 2);
    await closedAfterCommit();
    assert.match(await text("#status"), /^Committed [0-9a-f]{7}\./);
  }, { path: "/demo/clean" });

  await scenario("allow empty is only offered for a new commit with nothing staged", async () => {
    await openEditor();
    await mouseClick(ev, call, `${advanced} summary`);
    assert.equal(await visible("#commit-allow-empty-option"), false);
    assert.equal(await text("#commit-allow-empty-note"), "Allow empty is available for new commits with nothing staged.");
    await noHidden("allow empty with staged changes");
  });
  await scenario("allow empty is not offered while amending, even with nothing staged", async () => {
    await openEditor();
    await mouseClick(ev, call, `${advanced} summary`);
    assert.equal(await visible("#commit-allow-empty-option"), true);
    await click("#commit-amend");
    assert.equal(await visible("#commit-allow-empty-option"), false);
    assert.equal(await text("#commit-allow-empty-note"), "Allow empty is available for new commits with nothing staged.");
    await commitEnabled("");
    await previewIs(" --amend");
  }, { path: "/demo/clean" });

  // ---- T11: hook states over the streamed output ----------------------------------------------------------------------
  for (const [width, height] of [[1440, 900], [1024, 640]]) {
    await scenario(`a hook that refuses keeps the draft and offers in-viewport recovery at ${width}×${height}`, async () => {
      await openEditor();
      await type(subject, draft);
      await type(body, details);
      await clearLiveRegions(ev);
      await activate(submit);
      await waitText(status, "Git refused the commit (exit 1)");
      assert.match(await text("#commit-hook-log"), /^running pre-commit lint: 2 problems$/, "the streamed output, in order");
      assert.equal(await text("#commit-hook-consequence"), "Nothing was committed");
      assert.deepEqual(await draftFields(), [draft, details]);
      assert.equal(await text("#commit-hook-retry"), "Retry");
      assert.equal(await text("#commit-hook-skip"), "Commit without hooks…");
      assert.equal(await visible("#commit-hook-stop"), false);
      for (const selector of ["#commit-hook-retry", "#commit-hook-skip"]) await insideViewport(selector);
      await noHidden("hook refusal");
      await layoutIssues("hook refusal");
      await announcements("hook refusal", ["Running hooks…", "Git refused the commit (exit 1) Nothing was committed"], [modalAnnouncement, modalAnnouncement]);
      await clearLiveRegions(ev);
      await wait(ev, 650);
      await activate("#commit-hook-skip");
      assert.equal(await visible("#commit-confirm"), true);
      assert.equal(await text("#commit-skip-scope"), `${scope}.`);
      assert.equal(await checked("#commit-skip-hooks"), false, "recovery asks without checking Skip hooks");
      assert.equal(await active(), "#commit-confirm-skip");
      assert.equal(await visible("#commit-hook-actions"), false, "the actions give way to the question");
      assert.equal(await text("#commit-skip-help"), skipHelp);
      await insideViewport("#commit-skip-help");
      await insideViewport("#commit-confirm-skip");
      await commitEnabled("Confirm whether to skip hooks");
      await layoutIssues("recovery question");
      await noHidden("recovery confirmation");
      await announcements("recovery question", ["Skip hooks for this commit? This skips pre-commit and commit-msg hooks only."], [modalAnnouncement]);
      if (width === 1024) return;
      await clearLiveRegions(ev);
      await activate("#commit-cancel-skip");
      assert.equal(await text(status), "Git refused the commit (exit 1)");
      assert.equal(await text("#commit-hook-consequence"), "Nothing was committed");
      assert.equal(await checked("#commit-skip-hooks"), false);
      assert.deepEqual(await draftFields(), [draft, details]);
      assert.equal(await visible("#commit-hook-retry"), true, "the actions come back");
      await announcements("recovery declined", [], []);
      await noHidden("failure after cancel");
      await activate("#commit-hook-skip");
      await clearLiveRegions(ev);
      await activate("#commit-confirm-skip");
      await closedAfterCommit();
      assert.match(await text("#status"), /^Committed [0-9a-f]{7} · hooks skipped\. Showing /, "confirming commits at once, without the hooks");
      await openEditor();
      for (const selector of [status, "#commit-hooks", "#commit-hook-actions", "#commit-confirm"]) assert.equal(await visible(selector), false, `${selector} is cleared`);
      assert.equal(await checked("#commit-skip-hooks"), false, "a fresh draft after the commit");
      await noHidden("failure recovered by skipping");
    }, { path: "/demo/commit/hook", width, height });
  }

  await scenario("a locked index shows its attempts, offers Retry only, and the retry goes through", async () => {
    await openEditor();
    await type(subject, draft);
    await clearLiveRegions(ev);
    await mouseClick(ev, call, submit);
    await waitText(status, "Another Git process is using this repository");
    assert.match(await text("#commit-hook-consequence"), /index\.lock is still there/);
    assert.equal(await text("#commit-hook-retry"), "Retry");
    assert.equal(await visible("#commit-hook-skip"), false, "skipping hooks does not free a lock");
    assert.equal(await ev(() => document.querySelector("#commit-hook-log").getAttribute("aria-label")), "Details");
    const spoken = (await readLiveRegions(ev)).filter(({ id }) => id === modalAnnouncement).map((entry) => entry.text);
    assert.deepEqual(spoken.slice(0, 4), ["Running hooks…", ...[1, 2, 3].map((n) => `Another Git process holds the index lock. Waiting (attempt ${n} of 3).`)]);
    assert.equal(spoken.length, 5, `each message is spoken once: ${JSON.stringify(spoken)}`);
    assert.match(spoken[4], /^Another Git process is using this repository /);
    await noHidden("locked");
    await layoutIssues("locked");
    await wait(ev, 650);
    await activate("#commit-hook-retry");
    await closedAfterCommit();
    assert.match(await text("#status"), /^Committed [0-9a-f]{7}\./);
  }, { path: "/demo/commit/locked" });

  await scenario("the stream's cap shows one notice, however often it is reported, and Stop keeps the log", async () => {
    await chooseSetting("hook-output", "Always");
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    const capNotice = "… live output stopped after 60 bytes";
    await waitText("#commit-hook-log", capNotice);
    await wait(ev, 300);
    const log = await ev(() => document.querySelector("#commit-hook-log").innerText);
    assert.equal(log, `hook: checking file 1\nhook: checking file 2\nhook: checking file 3\n${capNotice}`);
    assert.equal(log.split("live output stopped").length, 2, "one notice, though the stream reported the cap twice");
    assert.equal(await ev(() => { const el = document.querySelector("#commit-hook-log"); return el.scrollTop + el.clientHeight >= el.scrollHeight - 1; }), true, "the log follows its end");
    await noHidden("capped");
    await layoutIssues("capped");
    await activate("#commit-hook-stop");
    await waitText(status, "Hook stopped. Nothing was committed.");
    assert.equal(await ev(() => document.querySelector("#commit-hook-log").innerText), log, "the stopped commit keeps the same log");
  }, { path: "/demo/commit/capped" });

  await scenario("after a cap a refused commit shows the end of the output under the one notice", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Git refused the commit (exit 1)");
    const log = await ev(() => document.querySelector("#commit-hook-log").innerText);
    assert.equal(log.trimEnd(), "… showing the end of the output (live output stopped after 60 bytes)\nhook: checking file 9\nlint: 3 problems");
    assert.equal(log.includes("checking file 1"), false, "the streamed head is not repeated");
    await layoutIssues("capped refusal");
  }, { path: "/demo/commit/cappedfail" });

  await scenario("files changed by a hook warn the user to check the commit, on the status line and when the editor opens again", async () => {
    await chooseSetting("hook-output", "Always");
    const notice = "A hook modified files while committing. Check what the commit contains.";
    await openEditor();
    await click("#commit-amend");
    await rewordOnly();
    await clearLiveRegions(ev);
    await activate(submit);
    await closedAfterCommit();
    const said = await text("#status");
    assert.match(said, new RegExp(`^Amended 0123456 → [0-9a-f]{7} · ${notice.replace(".", "\\.")} Showing `));
    await openEditor();
    assert.equal(await text(status), notice);
    assert.equal(await visible("#commit-hook-status .icon"), true);
    assert.match(await text("#commit-hook-log"), /running pre-commit lint: ok/);
    assert.equal(await visible("#commit-hook-actions"), false);
    await noHidden("hook changed files");
  }, { path: "/demo/commit/hookedit" });

  const waiting = "Waiting for signing. If Git needs a passphrase or key, Cancel stops the commit.";
  const refused = "Git refused the commit (exit 128)";
  const signatureError = "Nothing was committed. Signing was on: check the output for the signature error.";
  await scenario("signing: the default names Git's configuration", async () => {
    await openEditor();
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#commit-sign option")].map((option) => option.label)),
      ["Follow Git configuration (signing is on)", "Sign this commit", "Do not sign this commit"]);
  }, { path: "/demo/commit/signing" });

  for (const [width, height] of [[1440, 900], [1024, 640]]) {
    await scenario(`a refused signature is a failure with in-viewport recovery at ${width}×${height}`, async () => {
      await openEditor();
      await type(subject, draft);
      await clearLiveRegions(ev);
      await mouseClick(ev, call, submit);
      await waitText(status, refused);
      assert.equal(await text("#commit-hook-consequence"), signatureError);
      assert.match(await text("#commit-hook-log"), /^error: gpg failed to sign the data fatal: failed to write commit object$/);
      assert.equal(await modalOpen(), true, "a failed signature never closes the editor as a success");
      assert.equal(await text("#commit-draft"), draft);
      assert.equal(await visible("#commit-hook-status .icon"), true);
      assert.equal(await text("#commit-hook-retry"), "Retry");
      assert.equal(await visible("#commit-hook-skip"), false, "skipping hooks does not recover a signature failure");
      await insideViewport("#commit-hook-retry");
      await layoutIssues("signature failure");
      await noHidden("signature failure");
      await announcements("refused signature", [waiting, `${refused} ${signatureError}`], [modalAnnouncement, modalAnnouncement]);
      if (width === 1440) {
        // Not signing this commit goes through, and Retry runs it again.
        await enter(ev, "#commit-sign", "off", "change");
        await previewIs(" --no-gpg-sign");
        await wait(ev, 650);
        await activate("#commit-hook-retry");
        await closedAfterCommit();
        assert.match(await text("#status"), /^Committed [0-9a-f]{7}\./);
      }
    }, { path: "/demo/commit/signing", width, height });
  }

  for (const closeWith of ["Cancel", "Escape"]) {
    await scenario(`a signed commit waits for its signature and ${closeWith} stops it without committing`, async () => {
      await openEditor();
      await type(subject, draft);
      await enter(ev, "#commit-sign", "on", "change");
      await previewIs(" -S");
      await clearLiveRegions(ev);
      await mouseClick(ev, call, submit);
      await waitText(status, waiting);
      assert.equal(await visible("#commit-hook-consequence"), false);
      assert.equal(await visible("#commit-hook-actions"), false, "there is no Stop while it waits: Cancel stops it");
      assert.equal(await text(cancel), "Cancel");
      await commitEnabled("Commit in progress");
      assert.equal(await ev(() => document.querySelector("#commit-sign").closest("fieldset").disabled), true, "the options are locked while it runs");
      await noHidden("waiting for signing");
      await layoutIssues("waiting for signing");
      if (closeWith === "Cancel") await mouseClick(ev, call, cancel); else await key("Escape");
      await waitText(status, "Commit stopped. Nothing was committed.");
      assert.equal(await modalOpen(), true, `${closeWith} stops the commit instead of closing the editor`);
      assert.equal(await visible("#commit-hook-consequence"), false);
      assert.deepEqual(await draftFields(), [draft, ""]);
      assert.equal(await value("#commit-sign"), "on", "the choice is kept");
      await commitEnabled("");
      await announcements("stopped signing", [waiting, "Stopping the commit…", "Commit stopped. Nothing was committed."], [modalAnnouncement, modalAnnouncement, modalAnnouncement]);
      await noHidden("stopped signing");
      await key("Escape");
      await closedEditor();
    }, { path: "/demo/commit/slow" });
  }

  await scenario("a commit that is not signed runs hooks and does not claim to wait for a signature", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Running hooks…");
    assert.equal(await visible("#commit-hook-stop"), true);
    await key("Escape");
    await closedEditor();
    await openEditor(body);
    await activate("#commit-hook-stop");
    await waitText(status, "Hook stopped. Nothing was committed.");
  }, { path: "/demo/commit/slow" });

  await scenario("with the hooks skipped a running commit says nothing about hooks, keeps Stop, and stops as a commit", async () => {
    await openEditor();
    await type(subject, draft);
    await click("#commit-skip-hooks");
    await activate("#commit-confirm-skip");
    await mouseClick(ev, call, submit);
    await waitText("#commit-blocked", "Commit in progress");
    assert.equal(await visible(status), false, "no hook status when hooks are skipped");
    assert.equal(await visible("#commit-hook-stop"), true);
    await activate("#commit-hook-stop");
    await waitText(status, "Commit stopped. Nothing was committed.");
  }, { path: "/demo/commit/slow" });

  await scenario("draft, options and amend mode are kept per repository", async () => {
    await openEditor();
    await type(subject, draft);
    await type(body, details);
    await click("#commit-signoff");
    await enter(ev, "#commit-sign", "off", "change");
    await click("#commit-skip-hooks");
    await activate("#commit-confirm-skip");
    await previewIs(" --no-verify -s --no-gpg-sign");
    await key("Escape");
    await closedEditor();
    await openEditor(body);
    assert.deepEqual(await draftFields(), [draft, details]);
    assert.equal(await checked("#commit-skip-hooks"), true);
    assert.equal(await checked("#commit-signoff"), true);
    await previewIs(" --no-verify -s --no-gpg-sign");
    await click("#commit-amend");
    await rewordOnly();
    await key("Escape");
    await closedEditor();
    await openEditor(body);
    assert.equal(await checked("#commit-amend"), true);
    assert.equal(await ev(() => document.querySelector("#commit-amend-mode").value), "reword");
    await previewIs(" --amend --only --no-verify -s --no-gpg-sign");
    await key("Escape");
    await closedEditor();
    // Another repository starts from the defaults.
    await openPath("/demo/clean");
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Opened clean"), "the other repository");
    await wait(ev, 200);
    await openEditor();
    assert.deepEqual(await draftFields(), ["", ""]);
    assert.equal(await checked("#commit-amend"), false);
    assert.equal(await checked("#commit-skip-hooks"), false);
    assert.equal(await checked("#commit-signoff"), false);
    await previewIs("");
  });

  // ---- T12: the write guards (M1 input gate, M2 cooldown, P2/P3 pointer confirmation) -----------------------------------
  const enterDown = { key: "Enter", code: "Enter", windowsVirtualKeyCode: 13, type: "keyDown", text: "\r" };
  const spoken = async () => (await readLiveRegions(ev)).filter(({ id }) => id === modalAnnouncement).map((entry) => entry.text);
  const failedHook = async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Git refused the commit (exit 1)");
  };

  for (const amending of [true, false]) {
    await scenario(amending ? "Amend rejects each early pointer click but accepts a fresh Enter" : "an ordinary Commit accepts an immediate pointer click", async () => {
      await openEditor();
      await type(subject, draft);
      await type(body, details);
      await clearLiveRegions(ev);
      if (amending) {
        await mouseClick(ev, call, rowOf("#commit-amend"));
        assert.equal(await text(submit), "Amend commit");
        for (const attempt of [1, 2]) {
          await mouseClick(ev, call, submit);
          assert.equal(await modalOpen(), true, "the early click did not commit");
          assert.equal(await visible(status), false, "nothing started");
          await assertConfirmHints(ev, attempt, `early Amend click ${attempt}`);
        }
        await activate(submit);
        await closedAfterCommit();
        assert.match(await text("#status"), /^Amended 0123456 → /);
      } else {
        await mouseClick(ev, call, submit);
        await closedAfterCommit();
        assert.match(await text("#status"), /^Committed [0-9a-f]{7}\./);
      }
    });
  }

  await scenario("an amend accepts a pointer click once the 600 ms have passed, and turning Amend off clears the hint", async () => {
    await openEditor();
    await mouseClick(ev, call, rowOf("#commit-amend"));
    await mouseClick(ev, call, submit);
    assert.equal(await text("#commit-actions [data-confirm-hint], .commit-actions [data-confirm-hint]"), "Press again to confirm.");
    await mouseClick(ev, call, rowOf("#commit-amend"));
    assert.equal(await ev(() => document.querySelector(".commit-actions [data-confirm-hint]").textContent), "", "turning Amend off clears the hint");
    await mouseClick(ev, call, rowOf("#commit-amend"));
    await wait(ev, 650);
    await mouseClick(ev, call, submit);
    await closedAfterCommit();
  });

  await scenario("the editor guards a reopened amend too: the first pointer click after opening does not commit", async () => {
    await openEditor();
    await click("#commit-amend");
    await key("Escape");
    await closedEditor();
    await openEditor(body);
    assert.equal(await checked("#commit-amend"), true);
    await mouseClick(ev, call, submit);
    assert.equal(await modalOpen(), true);
    assert.equal(await ev(() => document.querySelector(".commit-actions [data-confirm-hint]").textContent), "Press again to confirm.");
  });

  await scenario("after a failure Retry and Commit without hooks… wait out the cooldown, and a pointer yes needs a second press", async () => {
    await failedHook();
    await clearLiveRegions(ev);
    await mouseClick(ev, call, "#commit-hook-retry");
    assert.equal(await text(status), "Git refused the commit (exit 1)");
    await announcements("early Retry", [], []);
    await activate("#commit-hook-skip");
    assert.equal(await visible("#commit-confirm"), false, "early Skip recovery cannot open the question");
    await announcements("early Skip recovery", [], []);
    await wait(ev, 650);
    await activate("#commit-hook-skip");
    assert.equal(await visible("#commit-confirm"), true);
    assert.equal(await checked("#commit-skip-hooks"), false);
    await clearLiveRegions(ev);
    for (const attempt of [1, 2]) {
      await mouseClick(ev, call, "#commit-confirm-skip");
      assert.equal(await visible("#commit-confirm"), true, `early pointer yes ${attempt} did not skip the hooks`);
      assert.equal(await modalOpen(), true);
      await assertConfirmHints(ev, attempt, `early Commit without hooks click ${attempt}`);
    }
    await activate("#commit-confirm-skip");
    await closedAfterCommit();
    assert.match(await text("#status"), /^Committed [0-9a-f]{7} · hooks skipped\./, "a fresh Enter commits at once, without the hooks");
  }, { path: "/demo/commit/hook" });

  await scenario("a retry after the cooldown runs the commit again", async () => {
    await failedHook();
    await wait(ev, 650);
    await clearLiveRegions(ev);
    await mouseClick(ev, call, "#commit-hook-retry");
    await waitFor(ev, () => document.querySelector("#commit-hook-status").textContent.includes("Running hooks…") || document.querySelector("#commit-hook-log").textContent.includes("lint"), "the retry to run");
    await waitText(status, "Git refused the commit (exit 1)");
    assert.deepEqual((await spoken()).slice(0, 1), ["Running hooks…"]);
  }, { path: "/demo/commit/hook" });

  await scenario("the cooldown ends exactly 600 ms after the failure", async () => {
    await openEditor();
    await type(subject, draft);
    await atCooldownBoundary(ev, async (setNow) => {
      await mouseClick(ev, call, submit);
      await waitText(status, "Git refused the commit (exit 1)");
      await clearLiveRegions(ev);
      await setNow(599);
      await activate("#commit-hook-retry");
      await announcements("Retry at 599 ms", [], []);
      assert.equal(await text(status), "Git refused the commit (exit 1)");
      await setNow(600);
      await activate("#commit-hook-retry");
      await waitFor(ev, () => document.querySelector("#commit-hook-status").textContent.includes("Running hooks…") || document.querySelector("#commit-hook-log").textContent.includes("lint"), "the retry at 600 ms to run");
      assert.deepEqual((await spoken()).slice(0, 1), ["Running hooks…"]);
    });
  }, { path: "/demo/commit/hook" });

  await scenario("a refused attempt holds back the same action on every route for 600 ms: Commit, Ctrl+Enter and the trigger", async () => {
    await openEditor();
    await activate(submit);
    await commitEnabled("Enter a commit subject");
    await type(subject, draft);
    await clearLiveRegions(ev);
    await key("Enter", 2);
    await mouseClick(ev, call, submit);
    await announcements("held back by the cooldown", [], []);
    assert.equal(await visible(status), false, "nothing started");
    assert.equal(await modalOpen(), true);
    await key("Escape");
    await closedEditor();
    await mouseClick(ev, call, opener);
    assert.equal(await modalOpen(), false, "the trigger waits too");
    await key("Enter", 2);
    assert.equal(await modalOpen(), false, "so does Ctrl+Enter");
    await wait(ev, 650);
    await key("Enter", 2);
    assert.equal(await modalOpen(), true);
    assert.equal(await active(), body);
  });

  await scenario("the cooldown of a commit does not hold back an amend: each has its own key", async () => {
    await openEditor();
    await activate(submit);
    await commitEnabled("Enter a commit subject");
    await click("#commit-amend");
    await activate(submit);
    await closedAfterCommit();
    assert.match(await text("#status"), /^Amended /);
  });

  await scenario("Stop starts the cooldown too", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Running hooks…");
    await activate("#commit-hook-stop");
    await waitText(status, "Hook stopped. Nothing was committed.");
    await clearLiveRegions(ev);
    await activate(submit);
    await announcements("Commit during the cooldown after Stop", [], []);
    assert.equal(await text(status), "Hook stopped. Nothing was committed.");
    await wait(ev, 650);
    await activate(submit);
    await waitText(status, "Running hooks…");
  }, { path: "/demo/commit/slow" });

  await scenario("the Skip hooks question guards a pointer yes for 600 ms, and never guards Cancel", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, rowOf("#commit-skip-hooks"));
    assert.equal(await visible("#commit-confirm"), true);
    assert.equal(await active(), "#commit-confirm-skip");
    await clearLiveRegions(ev);
    await mouseClick(ev, call, "#commit-confirm-skip");
    assert.equal(await visible("#commit-confirm"), true, "an early pointer yes does not skip the hooks");
    assert.equal(await checked("#commit-skip-hooks"), true, "the box stays checked while the question is open");
    await assertConfirmHints(ev, 1, "early Skip hooks click");
    await mouseClick(ev, call, "#commit-cancel-skip");
    assert.equal(await visible("#commit-confirm"), false, "Cancel answers at once");
    assert.equal(await checked("#commit-skip-hooks"), false);
    await mouseClick(ev, call, rowOf("#commit-skip-hooks"));
    await wait(ev, 650);
    await mouseClick(ev, call, "#commit-confirm-skip");
    assert.equal(await visible("#commit-confirm"), false, "a pointer yes after the guard is accepted");
    assert.equal(await checked("#commit-skip-hooks"), true);
  });

  await scenario("Cancel and Escape are never guarded", async () => {
    await openEditor();
    await mouseClick(ev, call, cancel);
    await closedEditor();
    await openEditor();
    await key("Escape");
    await closedEditor();
  });

  await scenario("held keys do not activate write controls, and a fresh Enter does", async () => {
    await failedHook();
    await wait(ev, 650);
    await clearLiveRegions(ev);
    await focus("#commit-hook-retry");
    await call("Input.dispatchKeyEvent", { ...enterDown, autoRepeat: true });
    await call("Input.dispatchKeyEvent", { ...enterDown, type: "keyUp", text: "" });
    await announcements("held Enter on Retry", [], []);
    assert.equal(await text(status), "Git refused the commit (exit 1)");
    // Space went down on Cancel and is released on Retry.
    const space = { key: " ", code: "Space", windowsVirtualKeyCode: 32 };
    await focus(cancel);
    await call("Input.dispatchKeyEvent", { ...space, type: "rawKeyDown" });
    await focus("#commit-hook-retry");
    await call("Input.dispatchKeyEvent", { ...space, type: "keyUp" });
    await announcements("Space released on another control", [], []);
    assert.equal(await text(status), "Git refused the commit (exit 1)");
    await key("Enter");
    await waitFor(ev, () => document.querySelector("#commit-hook-status").textContent.includes("Running hooks…") || document.querySelector("#commit-hook-log").textContent.includes("lint"), "the fresh Enter to retry");
    assert.deepEqual((await spoken()).slice(0, 1), ["Running hooks…"]);
  }, { path: "/demo/commit/hook" });

  await scenario("a held Enter in Subject or a held Ctrl+Enter does not commit, and a fresh Ctrl+Enter commits once", async () => {
    await openEditor();
    await type(subject, draft);
    await clearLiveRegions(ev);
    await focus(subject);
    await call("Input.dispatchKeyEvent", { ...enterDown, autoRepeat: true });
    await call("Input.dispatchKeyEvent", { ...enterDown, autoRepeat: true, modifiers: 2 });
    await call("Input.dispatchKeyEvent", { ...enterDown, type: "keyUp", text: "" });
    await announcements("held Enter and Ctrl+Enter", [], []);
    assert.equal(await visible(status), false, "nothing started");
    await key("Enter", 2);
    await waitText(status, "Running hooks…");
    await call("Input.dispatchKeyEvent", { ...enterDown, autoRepeat: true, modifiers: 2 });
    await call("Input.dispatchKeyEvent", { ...enterDown, type: "keyUp", text: "" });
    assert.deepEqual(await spoken(), ["Running hooks…"], "a held Ctrl+Enter does not say 'Commit in progress' again");
  }, { path: "/demo/commit/slow" });

  // ---- T13: the Commits group of Settings, and the composer honouring it --------------------------------------------------
  await scenario("Settings › Git holds the Commits group with the board's controls, texts and defaults", async () => {
    await click("#settings-link");
    await waitFor(ev, () => document.querySelector("#settings")?.open === true, "Settings to open");
    await click('#settings .category-rail [aria-controls="git"]');
    assert.equal(await ev(() => document.querySelector('#settings .category-rail [aria-controls="git"]').getAttribute("aria-current")), "true");
    assert.equal(await text("#git-title"), "Git");
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#git > section > h3")].filter((h) => h.getClientRects().length).map((h) => h.innerText.trim())), ["Commits"]);
    assert.deepEqual(await settingSwitches(), [
      ["Confirm before skipping hooks", true, "On"],
      ["Warn before amending a commit that is already on the remote", true, "On"],
      ["Add Signed-off-by to commits by default", false, "Off"],
    ]);
    assert.equal(await text("#commit-signoff-help"), "Git has no setting for this, so EvolGit adds the option itself.");
    assert.equal(await text("#commit-environment-help"), "Hooks run with the Git of the repository's environment (Windows, or the WSL distribution).");
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#hook-output option")].map((option) => option.textContent)), ["Only when a hook fails", "Always", "Never"]);
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#sign-commits option")].map((option) => option.textContent)), ["Follow Git configuration", "Always", "Never"]);
    assert.equal(await ev(() => document.querySelector("#hook-output").selectedOptions[0].textContent), "Only when a hook fails");
    assert.equal(await ev(() => document.querySelector("#sign-commits").selectedOptions[0].textContent), "Follow Git configuration");
    assert.equal(await text("label[for=hook-output]"), "Show hook output");
    assert.equal(await text("label[for=sign-commits]"), "Sign commits");
    assert.equal(await ev(() => document.querySelector("#signoff-default").getAttribute("aria-labelledby")), "commit-signoff-label");
    assert.equal(await ev(() => document.querySelector("#confirm-skip-hooks").getAttribute("role")), "switch");
    // A switch is a keyboard control and announces itself in the group's own polite status.
    await installLiveRegions(ev);
    await focus("#confirm-skip-hooks");
    await settleScroll(ev, "#confirm-skip-hooks");
    assert.equal(await active(), "#confirm-skip-hooks");
    await press(call, " ", "Space", 32);
    assert.deepEqual((await settingSwitches())[0], ["Confirm before skipping hooks", false, "Off"]);
    let said = await readLiveRegions(ev);
    assertPoliteAnnouncements(said, ["Confirm before skipping hooks: Off."], "confirm switch");
    assert.equal(said[0].id, "commit-settings-status");
    await clearLiveRegions(ev);
    await enter(ev, "#hook-output", "Never", "change");
    await enter(ev, "#sign-commits", "Always", "change");
    said = await readLiveRegions(ev);
    assertPoliteAnnouncements(said, ["Show hook output: Never.", "Sign commits: Always."], "selects");
    assert.deepEqual(await renderedControlIssues(ev, "#settings", { minSize: 24 }), [], "Settings controls are at least 24×24 px and do not overlap");
    await key("Escape");
  });

  await scenario("the Commits settings are kept for the session only: nothing is written to disk and a reload starts from the defaults", async () => {
    await toggleSetting("warn-amend-remote");
    await chooseSetting("hook-output", "Never");
    const stored = await ev(() => [...Object.keys(localStorage), ...Object.keys(sessionStorage)].join(" "));
    assert.doesNotMatch(stored, /commit|hook|sign|amend|warn|draft|message/i, `nothing about the commits is stored: ${stored}`);
    await openEditor();
    await type(subject, draft);
    const stored2 = await ev(() => [...Object.keys(localStorage), ...Object.keys(sessionStorage)].join(" ") + JSON.stringify({ ...localStorage, ...sessionStorage }));
    assert.equal(stored2.includes(draft), false, "no message text is stored");
    await key("Escape");
    await open(page, "?theme=evolgit");
    await openPath("/demo/main");
    await waitFor(ev, () => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden, "the Commit trigger");
    await click("#settings-link");
    await waitFor(ev, () => document.querySelector("#settings")?.open === true, "Settings to open");
    await click('#settings .category-rail [aria-controls="git"]');
    assert.deepEqual((await settingSwitches())[1], ["Warn before amending a commit that is already on the remote", true, "On"]);
    assert.equal(await ev(() => document.querySelector("#hook-output").selectedOptions[0].textContent), "Only when a hook fails");
  });

  await scenario("the settings stay for the session while the page lives, including after the overlay is closed and opened again", async () => {
    await toggleSetting("signoff-default");
    await click("#settings-link");
    await waitFor(ev, () => document.querySelector("#settings")?.open === true, "Settings to open");
    assert.equal(await ev(() => document.querySelector('#settings .category-rail [aria-controls="git"]').hasAttribute("aria-current")), true, "Settings opens on the last category");
    assert.deepEqual((await settingSwitches())[2], ["Add Signed-off-by to commits by default", true, "On"]);
    await key("Escape");
  });

  await scenario("Confirm before skipping hooks off: checking Skip hooks asks nothing, while Commit without hooks… still asks", async () => {
    await toggleSetting("confirm-skip-hooks");
    await openEditor();
    await type(subject, draft);
    await clearLiveRegions(ev);
    await click("#commit-skip-hooks");
    assert.equal(await visible("#commit-confirm"), false, "no question");
    assert.equal(await checked("#commit-skip-hooks"), true);
    assert.equal(await text(submit), "Commit · hooks skipped");
    await commitEnabled("");
    await announcements("skipped at once", ["Pre-commit and commit-msg hooks will be skipped."], [modalAnnouncement]);
    await previewIs(" --no-verify");
    await click("#commit-skip-hooks");
    assert.equal(await checked("#commit-skip-hooks"), false);
    assert.equal(await text(submit), "Commit");
  });
  await scenario("with Confirm before skipping hooks off, the recovery after a failed hook still asks before committing without hooks", async () => {
    await toggleSetting("confirm-skip-hooks");
    await failedHook();
    await wait(ev, 650);
    await activate("#commit-hook-skip");
    assert.equal(await visible("#commit-confirm"), true, "the board asks on recovery whatever the setting");
    assert.equal(await checked("#commit-skip-hooks"), false);
  }, { path: "/demo/commit/hook" });

  // Show hook output: "Only when a hook fails" (the default), "Always", "Never". The log is the only thing the setting hides.
  for (const [mode, shown] of [
    ["Only when a hook fails", { refused: true, running: false, other: false }],
    ["Always", { refused: true, running: true, other: true }],
    ["Never", { refused: false, running: false, other: false }],
  ]) {
    const arrange = async () => { if (mode !== "Only when a hook fails") await chooseSetting("hook-output", mode); };
    const logIs = async (label, expected) => {
      assert.equal(await visible("#commit-hooks"), expected, `${mode}: hook log ${label}`);
      assert.equal(await visible("#commit-hook-log"), expected, `${mode}: hook log ${label}`);
      await noHidden(`${mode} ${label}`);
    };
    await scenario(`Show hook output ${mode}: a refused commit keeps status, consequence and recovery`, async () => {
      await arrange();
      await openEditor();
      await type(subject, draft);
      await type(body, details);
      await clearLiveRegions(ev);
      await activate(submit);
      await waitText(status, "Git refused the commit (exit 1)");
      await logIs("after a refusal", shown.refused);
      if (shown.refused) assert.match(await text("#commit-hook-log"), /lint: 2 problems/);
      assert.equal(await text("#commit-hook-consequence"), "Nothing was committed");
      assert.equal(await text("#commit-hook-retry"), "Retry");
      assert.equal(await text("#commit-hook-skip"), "Commit without hooks…");
      assert.deepEqual(await draftFields(), [draft, details]);
      await announcements("refusal", ["Running hooks…", "Git refused the commit (exit 1) Nothing was committed"], [modalAnnouncement, modalAnnouncement]);
    }, { path: "/demo/commit/hook" });
    await scenario(`Show hook output ${mode}: a running and a stopped hook`, async () => {
      await arrange();
      await openEditor();
      await type(subject, draft);
      await activate(submit);
      await waitText(status, "Running hooks…");
      await wait(ev, 400);
      assert.equal(await text("#commit-hook-stop"), "Stop");
      await logIs("while hooks run", shown.running);
      await activate("#commit-hook-stop");
      await waitText(status, "Hook stopped. Nothing was committed.");
      await logIs("after a stop", shown.other);
    }, { path: "/demo/commit/slow" });
    await scenario(`Show hook output ${mode}: a hook notice stays and the log follows the setting`, async () => {
      const notice = "A hook modified files while committing. Check what the commit contains.";
      await arrange();
      await openEditor();
      await click("#commit-amend");
      await rewordOnly();
      await activate(submit);
      await closedAfterCommit();
      await openEditor();
      assert.equal(await text(status), notice);
      await logIs("with a hook notice", shown.other);
    }, { path: "/demo/commit/hookedit" });
  }
  await scenario("Show hook output Never keeps the explanation of a refusal, which is not hook output", async () => {
    await chooseSetting("hook-output", "Never");
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Git does not know who you are");
    assert.equal(await visible("#commit-hooks"), true);
    assert.match(await text("#commit-hook-log"), /git config --global user\.email/);
  }, { path: "/demo/commit/identity" });

  const infoPath = "M8 7.5v3.5M8 5h.01";
  const upstreamIcon = () => ev(() => document.querySelector("#commit-upstream .icon path").getAttribute("d"));
  await scenario("Warn before amending Off: a published tip says where it is without the force-push warning, with the info icon", async () => {
    await openEditor();
    await click("#commit-amend");
    assert.match(await text("#commit-upstream"), /already on origin\/[^.]+\. Amending replaces it; pushing it afterwards needs a force push, which EvolGit never does without asking\./);
    assert.equal(await upstreamIcon(), alertPath, "the warning has the alert icon");
    await key("Escape");
    await closedEditor();
    await toggleSetting("warn-amend-remote");
    await openEditor(body);
    assert.match(await text("#commit-upstream"), /^This commit is already on origin\/[^.\s]+\.$/);
    assert.equal(await upstreamIcon(), infoPath, "without the warning it has the info icon");
    assert.equal(await text("#commit-replaces"), "Replaces 0123456 · Add the parser");
    await previewIs(" --amend");
    await noHidden("published amend without warning");
  }, { path: "/demo/commit/published" });

  await scenario("Sign-off by default and Sign commits seed a draft the first time its editor opens, and only then", async () => {
    await toggleSetting("signoff-default");
    await chooseSetting("sign-commits", "Always");
    await openEditor();
    assert.equal(await checked("#commit-signoff"), true);
    assert.equal(await value("#commit-sign"), "on");
    await previewIs(" -s -S");
    await key("Escape");
    await closedEditor();
    await chooseSetting("sign-commits", "Never");
    await openEditor(subject);
    assert.equal(await value("#commit-sign"), "on", "a draft that already exists keeps its options, though nothing was typed");
    await key("Escape");
    await closedEditor();
    await toggleSetting("signoff-default");
    await chooseSetting("sign-commits", "Follow Git configuration");
    await openEditor(subject);
    assert.equal(await checked("#commit-signoff"), true);
    await type(subject, draft);
    await activate(submit);
    await closedAfterCommit();
    await openEditor();
    assert.equal(await checked("#commit-signoff"), false, "after a commit a new draft starts from the settings");
    assert.equal(await value("#commit-sign"), "follow");
    await previewIs("");
  });
  await scenario("another repository seeds its first draft from the settings as they are now", async () => {
    await toggleSetting("signoff-default");
    await chooseSetting("sign-commits", "Always");
    await openEditor();
    await key("Escape");
    await closedEditor();
    await chooseSetting("sign-commits", "Never");
    await openPath("/demo/clean");
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Opened clean"), "the second repository");
    await waitFor(ev, () => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden, "its Commit trigger");
    await openEditor();
    assert.equal(await checked("#commit-signoff"), true);
    assert.equal(await value("#commit-sign"), "off");
    await previewIs(" -s --no-gpg-sign");
  });

  for (const [setting, expected, flags] of [["Follow Git configuration", "follow", ""], ["Always", "on", " -S"], ["Never", "off", " --no-gpg-sign"]]) {
    await scenario(`Sign commits ${setting} sets the Sign select of a new draft`, async () => {
      if (setting !== "Follow Git configuration") await chooseSetting("sign-commits", setting);
      await openEditor();
      assert.equal(await value("#commit-sign"), expected);
      await previewIs(flags);
    });
  }

  // ---- T14: every other state the mock build can put the composer in ----------------------------------------------------
  const stopAndRead = async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Running hooks…");
    await activate("#commit-hook-stop");
  };
  await scenario("a stop that ends with HEAD moved says so, and does not read as success", async () => {
    await stopAndRead();
    await waitText(status, "Hook stopped");
    assert.match(await text("#commit-hook-consequence"), /^HEAD moved before Git stopped: check the history before committing again\.$/);
    assert.equal(await visible("#commit-hook-status .icon"), true);
    assert.equal(await modalOpen(), true);
    assert.deepEqual(await draftFields(), [draft, ""]);
    await noHidden("stopped with HEAD moved");
    await layoutIssues("stopped with HEAD moved");
  }, { path: "/demo/commit/moved" });
  await scenario("a stop after which the staged files changed asks to review them", async () => {
    await stopAndRead();
    await waitText(status, "Hook stopped");
    assert.equal(await text("#commit-hook-consequence"), "Nothing was committed. The staged files changed: review them before committing again.");
    await noHidden("stopped with the index changed");
  }, { path: "/demo/commit/indexchanged" });
  await scenario("a stop that leaves Git running says the commit may exist", async () => {
    await stopAndRead();
    await waitText(status, "Commit stopped, but Git may not have stopped completely");
    assert.match(await text("#commit-hook-consequence"), /may still be running, and the commit may exist/);
    await noHidden("stopped incompletely");
    await layoutIssues("stopped incompletely");
  }, { path: "/demo/commit/stuck" });
  await scenario("a reword whose tree cannot be checked is committed and says so", async () => {
    await openEditor();
    await click("#commit-amend");
    await rewordOnly();
    await activate(submit);
    await closedAfterCommit();
    assert.match(await text("#status"), /^Amended 0123456 → [0-9a-f]{7} · EvolGit could not check whether a hook changed the files of this reword\. Showing /);
    await openEditor();
    assert.equal(await text(status), "EvolGit could not check whether a hook changed the files of this reword.");
  }, { path: "/demo/commit/unchecked" });
  await scenario("another commit still running refuses this one and keeps the draft", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "A commit is already running");
    assert.match(await text("#commit-hook-consequence"), /Wait for it to finish, or cancel it/);
    assert.equal(await visible("#commit-hook-retry"), false);
    assert.deepEqual(await draftFields(), [draft, ""]);
    assert.equal(await modalOpen(), true);
    await noHidden("commit busy");
  }, { path: "/demo/commit/busy" });
  await scenario("a command preview that cannot be made says so in the Command, and the commit is still possible", async () => {
    await openEditor();
    await mouseClick(ev, call, `${command} summary`);
    await waitFor(ev, () => document.querySelector("#commit-command").textContent !== "", "the preview answer");
    assert.equal(await text("#commit-command"), "Unavailable: The EvolGit agent stopped working");
    await type(subject, draft);
    await commitEnabled("");
    await noHidden("preview unavailable");
  }, { path: "/demo/commit/nopreview" });
  await scenario("a path of a distribution that is not enabled cannot be opened from the dialog, so nothing has a trigger", async () => {
    await openPath("/demo/main");
    await waitFor(ev, () => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden, "the Commit trigger");
    await click("#open-repository");
    await waitFor(ev, () => document.querySelector("#open-repository-dialog")?.open, "the Open dialog");
    await enter(ev, "#open-path", "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\repo");
    await waitFor(ev, () => document.querySelector("#open-validation").textContent.includes("is not enabled"), "the refusal");
    assert.equal(await ev(() => document.querySelector("#open-submit").disabled), true);
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#open-repository-dialog").open, "the dialog to close");
  }, { bare: true });
  await scenario("a repository that fails to open has no composer either", async () => {
    await waitFor(ev, () => document.querySelector(".banner.error") !== null, "the error banner");
    assert.equal(await visible("#commit-trigger"), false);
    await key("Enter", 2);
    assert.equal(await modalOpen(), false);
  }, { recent: "evolgit", noTrigger: true });

  const modalStates = ["open", "local amend", "published amend", "skip confirmation", "hook running", "hook refusal", "recovery question", "Advanced open", "Command open"];
  for (const [width, height, minBody] of [[1440, 900, 200], [1024, 640, 100]]) {
    for (const state of modalStates) {
      const published = state === "published amend";
      const path = published ? "/demo/commit/published" : state === "hook running" ? "/demo/commit/slow" : state === "hook refusal" || state === "recovery question" ? "/demo/commit/hook" : state === "Advanced open" ? "/demo/clean" : "/demo/main";
      await scenario(`Commit modal: ${state} at ${width}×${height}`, async () => {
        await openEditor();
        assert.equal(await visible("#commit-allow-empty"), false);
        assert.equal(await visible("#commit-command"), false);
        const bodyHeight = await ev((selector) => document.querySelector(selector).getBoundingClientRect().height, body);
        assert.ok(bodyHeight >= minBody, `Body is ${bodyHeight}px, expected at least ${minBody}px right after opening`);
        if (state === "local amend" || published) {
          await click("#commit-amend");
          assert.match(await text("#commit-upstream"), published ? /already on origin\// : /^Not on origin\//);
        } else if (state === "skip confirmation") {
          await click("#commit-skip-hooks");
          assert.match(await text("#commit-confirm"), /^Skip hooks for this commit\?/);
        } else if (state === "hook running") {
          await enter(ev, subject, draft);
          await click(submit);
          await waitText(status, "Running hooks…");
          await insideViewport("#commit-hook-stop");
        } else if (state === "hook refusal" || state === "recovery question") {
          await enter(ev, subject, draft);
          await click(submit);
          await waitText(status, "Git refused the commit (exit 1)");
          if (state === "hook refusal") for (const selector of ["#commit-hook-retry", "#commit-hook-skip"]) await insideViewport(selector);
          else {
            await wait(ev, 650);
            await click("#commit-hook-skip");
            assert.match(await text("#commit-confirm"), /^Skip hooks for this commit\?/);
          }
        } else if (state === "Advanced open") {
          await mouseClick(ev, call, `${advanced} summary`);
        } else if (state === "Command open") {
          await mouseClick(ev, call, `${command} summary`);
        }
        await insideViewport(dialog);
        await insideViewport(subject);
        await insideViewport(submit);
        assert.ok(await ev(() => document.scrollingElement.scrollWidth <= innerWidth && document.scrollingElement.scrollHeight <= innerHeight), "the page must not scroll");
        await noHidden(state);
        assert.deepEqual(await controlLayoutIssues(ev, dialog, ["#commit-hook-log", "#commit-staged-list"]), [], "modal controls must not overlap or clip or need extra scroll regions");
        await layoutIssues(state);
        if (state === "skip confirmation" || state === "recovery question") {
          assert.equal(await text("#commit-skip-help"), skipHelp);
          await insideViewport("#commit-skip-help");
          await insideViewport("#commit-confirm-skip");
        } else {
          assert.equal(await visible("#commit-skip-help"), false, "the Skip hooks help is not permanent");
        }
        if (state === "Advanced open") await insideViewport("#commit-allow-empty-option");
      }, { path, width, height });
    }
  }

  await scenario("a long staged list scrolls inside the modal and takes a tab stop, and a short one does not", async () => {
    await openEditor();
    const list = await ev(() => { const el = document.querySelector("#commit-staged-list"); return [el.querySelectorAll("li").length, el.scrollHeight > el.clientHeight, el.getAttribute("tabindex")]; });
    assert.deepEqual(list, [40, true, "0"]);
    assert.deepEqual(await controlLayoutIssues(ev, dialog, ["#commit-hook-log", "#commit-staged-list"]), []);
    await focus("#commit-staged-list");
    assert.equal(await active(), "#commit-staged-list", "the scrolling list can be focused");
    await key("Escape");
    await closedEditor();
  }, { path: "/demo/commit/many" });
  await scenario("a short staged list has no tab stop", async () => {
    await openEditor();
    assert.equal(await ev(() => document.querySelector("#commit-staged-list").hasAttribute("tabindex")), false);
  });

  assert.deepEqual(errors, []);
  assert.deepEqual(failures, [], "failing composer scenarios (see individual assertions above)");
});
