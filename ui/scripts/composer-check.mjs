// Headless check of the commit composer (slice 3 T9) in the mock build: the assertions of
// tests/design/specs/commit-composer.spec.mjs that apply to the composer core, run against the app instead of the board.
// Usage, from the repository root: node ui/scripts/composer-check.mjs   (`pnpm --dir ui build:mock` first)
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { controlLayoutIssues, mouseClick, press, renderedControlIssues, settleScroll, wait, waitFor } from "../../tests/design/lib/helpers.mjs";
import { assertPoliteAnnouncements, clearLiveRegions, installLiveRegions, readLiveRegions } from "../../tests/design/lib/live-regions.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const dialog = "#commit-composer", opener = "#commit-open", subject = "#commit-message", body = "#commit-body", submit = "#commit-submit";
const command = "#commit-command-details", status = "#commit-hook-status", cancel = "#commit-cancel";
const draft = "fix: round course progress", details = "Keep fractional values until rendering.";
const modalAnnouncement = "commit-announcement";

await inChrome(async ({ open, size, ev, key, call, errors }) => {
  const failures = [];
  const text = (selector) => ev((selector) => {
    const el = document.querySelector(selector);
    return el && el.getClientRects().length ? el.innerText.replace(/[ \t]+\n/g, "\n").trim() : "";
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
    const entries = (await readLiveRegions(ev)).filter(({ id }) => ["status", modalAnnouncement].includes(id));
    assertPoliteAnnouncements(entries, expected, label);
    assert.deepEqual(entries.map(({ id }) => id), regions, `${label}: live region`);
  };
  const draftFields = async () => [await value(subject), await value(body)];
  const preview = async () => {
    if (!await ev((selector) => document.querySelector(selector).open, command)) await mouseClick(ev, call, `${command} summary`);
    // The preview is asked for when the editor opens and arrives a moment later.
    await waitFor(ev, () => document.querySelector("#commit-command").textContent !== "", "the command preview");
    return text("#commit-command");
  };

  const scenario = async (label, test, { path = "/demo/main", width = 1440, height = 900 } = {}) => {
    await size(width, height);
    await open(page, "?theme=evolgit");
    await installLiveRegions(ev);
    try {
      await ev((path) => { document.querySelector("#repo-path").value = path; document.querySelector(".path-form").requestSubmit(); }, path);
      await waitFor(ev, () => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden, "the Commit trigger");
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
    await announcements("Ctrl+Enter blocked", ["Stage changes to commit"], [modalAnnouncement]);
    await noHidden("nothing staged");
  }, { path: "/demo/clean" });

  await scenario("a commit needs a subject; the counter says when it is long", async () => {
    await openEditor();
    await commitEnabled("Enter a commit subject");
    await clearLiveRegions(ev);
    await key("Enter", 2);
    assert.equal(await modalOpen(), true);
    await announcements("Ctrl+Enter blocked", ["Enter a commit subject"], [modalAnnouncement]);
    await type(subject, draft);
    await commitEnabled("");
    assert.equal(await text("#commit-length"), `${draft.length} / 72`);
    await type(subject, "x".repeat(80));
    assert.equal(await text("#commit-length"), "Subject is long · 80 / 72");
    assert.equal(await ev(() => document.querySelectorAll("#commit-length .icon").length), 1);
    await commitEnabled("");
    await noHidden("subject typed");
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
      const height0 = await ev(() => document.querySelector("#commit-draft").getBoundingClientRect().height);
      const triggerHeight = await ev(() => document.querySelector("#commit-trigger").getBoundingClientRect().height);
      await openEditor();
      await type(subject, `${draft} `.repeat(8).trim());
      const bodyHeight = await ev((s) => document.querySelector(s).getBoundingClientRect().height, body);
      assert.ok(bodyHeight >= minBody, `Body is ${bodyHeight}px, expected at least ${minBody}px`);
      for (const selector of [dialog, subject, submit, cancel]) await insideViewport(selector);
      assert.deepEqual(await controlLayoutIssues(ev, dialog, ["#commit-hook-log", "#commit-staged-list"]), [], "modal controls must not overlap or clip");
      assert.deepEqual(await renderedControlIssues(ev, dialog, { minSize: 24, clipping: true }), [], "targets must be at least 24×24 px");
      assert.ok(await ev(() => document.scrollingElement.scrollWidth <= innerWidth && document.scrollingElement.scrollHeight <= innerHeight), "the page must not scroll");
      await key("Escape");
      await closedEditor();
      assert.equal(await ev(() => document.querySelector("#commit-draft").getBoundingClientRect().height), height0, "the draft summary stays on one line");
      assert.equal(await ev(() => document.querySelector("#commit-trigger").getBoundingClientRect().height), triggerHeight);
    }, { width, height });
  }

  const tabOrder = [subject, body, "#commit-coauthor", "#commit-add-coauthor", `${command} summary`, cancel, submit];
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
    await announcements("Ctrl+Enter blocked", ["Enter a commit subject"], [modalAnnouncement]);
    await type(subject, draft);
    await type(body, details);
    await key("Escape");
    await closedEditor();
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
    await announcements("hook failure", ["Git refused the commit (exit 1) Nothing was committed"], [modalAnnouncement]);
    await noHidden("hook failure");
    assert.deepEqual(await renderedControlIssues(ev, dialog, { minSize: 24, clipping: true }), []);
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
    assert.deepEqual(await renderedControlIssues(ev, dialog, { minSize: 24, clipping: true }), []);
  }, { path: "/demo/commit/identity" });

  await scenario("a stale snapshot refreshes the staged summary and asks to review again; the second try commits", async () => {
    await openEditor();
    await type(subject, draft);
    assert.equal(await ev(() => document.querySelectorAll("#commit-staged-list li").length), 1);
    await mouseClick(ev, call, submit);
    await waitText(status, "The staged changes changed");
    await waitFor(ev, () => document.querySelectorAll("#commit-staged-list li").length === 2, "the refreshed staged list");
    assert.deepEqual(await draftFields(), [draft, ""]);
    await mouseClick(ev, call, submit);
    await closedAfterCommit();
  }, { path: "/demo/commit/stale" });

  await scenario("Cancel and Escape stop a running commit instead of closing, and the outcome stays visible", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText("#commit-blocked", "Commit in progress");
    assert.equal(await ev(() => document.querySelector("#commit-message").readOnly), true);
    assert.equal(await ev(() => document.querySelector("#commit-add-coauthor").disabled), true);
    await mouseClick(ev, call, cancel);
    await waitText(status, "Commit stopped");
    assert.equal(await text("#commit-hook-consequence"), "Nothing was committed");
    assert.equal(await modalOpen(), true, "the modal stays open to show the outcome");
    assert.deepEqual(await draftFields(), [draft, ""]);
    assert.equal(await ev(() => document.querySelector("#commit-message").readOnly), false);
    await commitEnabled("");
    // Run again and stop it with Escape.
    await mouseClick(ev, call, submit);
    await waitText("#commit-blocked", "Commit in progress");
    await key("Escape");
    await waitText(status, "Commit stopped");
    assert.equal(await modalOpen(), true);
    await key("Escape");
    await closedEditor();
    assert.equal(await text("#commit-draft"), draft);
  }, { path: "/demo/commit/slow" });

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
