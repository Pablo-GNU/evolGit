// Headless check of the commit composer (slice 3 T9) in the mock build: the assertions of
// tests/design/specs/commit-composer.spec.mjs that apply to the composer core, run against the app instead of the board.
// Usage, from the repository root: node ui/scripts/composer-check.mjs   (`pnpm --dir ui build:mock` first)
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { controlLayoutIssues, enter, mouseClick, press, renderedControlIssues, settleScroll, wait, waitFor } from "../../tests/design/lib/helpers.mjs";
import { assertPoliteAnnouncements, clearLiveRegions, installLiveRegions, readLiveRegions } from "../../tests/design/lib/live-regions.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const advanced = "#commit-options";
const dialog = "#commit-composer", opener = "#commit-open", subject = "#commit-message", body = "#commit-body", submit = "#commit-submit";
const command = "#commit-command-details", status = "#commit-hook-status", cancel = "#commit-cancel";
const draft = "fix: round course progress", details = "Keep fractional values until rendering.";
const modalAnnouncement = "commit-announcement";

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
    await announcements("hook failure", ["Git refused the commit (exit 1) Nothing was committed"], [modalAnnouncement]);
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
    await clearLiveRegions(ev);
    await activate("#commit-cancel-skip");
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

  await scenario("signing: the default names Git's configuration, and a failed signature is a failure that keeps the draft", async () => {
    await openEditor();
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#commit-sign option")].map((option) => option.label)),
      ["Follow Git configuration (signing is on)", "Sign this commit", "Do not sign this commit"]);
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText(status, "Git refused the commit (exit 128)");
    assert.equal(await text("#commit-hook-consequence"), "Nothing was committed. Signing was on: check the output for the signature error.");
    assert.match(await text("#commit-hook-log"), /gpg failed to sign the data/);
    assert.equal(await modalOpen(), true, "a failed signature never closes the editor as a success");
    assert.equal(await text("#commit-draft"), draft);
    assert.equal(await visible("#commit-hook-status .icon"), true);
    await layoutIssues("signature failure");
    await noHidden("signature failure");
    // Not signing this commit goes through.
    await enter(ev, "#commit-sign", "off", "change");
    await previewIs(" --no-gpg-sign");
    await mouseClick(ev, call, submit);
    await closedAfterCommit();
    assert.match(await text("#status"), /^Committed [0-9a-f]{7}\./);
  }, { path: "/demo/commit/signing" });

  await scenario("a signed commit that waits can be cancelled, and the stop is a failure to commit", async () => {
    await openEditor();
    await type(subject, draft);
    await enter(ev, "#commit-sign", "on", "change");
    await mouseClick(ev, call, submit);
    await waitText(status, "Waiting for signing");
    assert.equal(await ev(() => document.querySelector("#commit-sign").closest("fieldset").disabled), true, "the options are locked while it runs");
    await clearLiveRegions(ev);
    await mouseClick(ev, call, cancel);
    await waitText(status, "Commit stopped");
    assert.equal(await text("#commit-hook-consequence"), "Nothing was committed");
    assert.equal(await modalOpen(), true);
    assert.deepEqual(await draftFields(), [draft, ""]);
    assert.equal(await value("#commit-sign"), "on", "the choice is kept");
    await mouseClick(ev, call, cancel);
    await closedEditor();
  }, { path: "/demo/commit/slow" });

  await scenario("a commit that is not signed does not claim to wait for a signature", async () => {
    await openEditor();
    await type(subject, draft);
    await mouseClick(ev, call, submit);
    await waitText("#commit-blocked", "Commit in progress");
    assert.equal(await visible(status), false);
    await mouseClick(ev, call, cancel);
    await waitText(status, "Commit stopped");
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
    await ev(() => { document.querySelector("#repo-path").value = "/demo/clean"; document.querySelector(".path-form").requestSubmit(); });
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Opened clean"), "the other repository");
    await wait(ev, 200);
    await openEditor();
    assert.deepEqual(await draftFields(), ["", ""]);
    assert.equal(await checked("#commit-amend"), false);
    assert.equal(await checked("#commit-skip-hooks"), false);
    assert.equal(await checked("#commit-signoff"), false);
    await previewIs("");
  });

  const modalStates = ["open", "local amend", "published amend", "skip confirmation", "hook refusal", "Advanced open", "Command open"];
  for (const [width, height, minBody] of [[1440, 900, 200], [1024, 640, 100]]) {
    for (const state of modalStates) {
      const published = state === "published amend";
      const path = published ? "/demo/commit/published" : state === "hook refusal" ? "/demo/commit/hook" : state === "Advanced open" ? "/demo/clean" : "/demo/main";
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
        } else if (state === "hook refusal") {
          await enter(ev, subject, draft);
          await click(submit);
          await waitText(status, "Git refused the commit (exit 1)");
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
        if (state === "skip confirmation") {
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
