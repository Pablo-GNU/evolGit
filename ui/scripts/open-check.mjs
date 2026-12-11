// Headless check of the Open repository dialog (slice 4 T9) in the mock build: the assertions of
// tests/design/specs/workbench-open.spec.mjs that apply to the app, run against the app instead of the board.
// The board's own fixtures for its Browse list and its "Not found" Recent state belong to rows this slice does
// not build; what the app cannot reach through the mock is named in the console line of each scenario.
// Usage, from the repository root: node ui/scripts/open-check.mjs   (`pnpm --dir ui build:mock` first)
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { enter, press, renderedControlIssues, wait, waitFor } from "../../tests/design/lib/helpers.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const dialog = "#open-repository-dialog", form = "#open-repository-form", trigger = "#open-repository";
const cloneDialog = "#clone-repository-dialog", cloneTrigger = "#clone-repository";
const path = "#open-path", submit = "#open-submit", cancel = "#open-cancel", validation = "#open-validation";

await inChrome(async ({ open, size, ev, key, call, errors }) => {
  const failures = [];
  const click = (selector) => ev((s) => document.querySelector(s).click(), selector);
  const text = (selector) => ev((s) => {
    const el = document.querySelector(s);
    return el && el.getClientRects().length ? el.innerText.replace(/\s+/g, " ").trim() : "";
  }, selector);
  const value = (selector) => ev((s) => document.querySelector(s).value, selector);
  const active = () => ev(() => `#${document.activeElement.id}`);
  const focus = (selector) => ev((s) => document.querySelector(s).focus(), selector);
  const modalOpen = () => ev((s) => Boolean(document.querySelector(s)?.matches(":modal")), dialog);
  const status = () => ev((s, p) => {
    const line = document.querySelector(s), button = document.querySelector(p);
    const checked = document.querySelector("#open-environment option:checked");
    return {
      text: line.innerText.replace(/\s+/g, " ").trim(), role: line.getAttribute("role"), atomic: line.getAttribute("aria-atomic"),
      live: line.getAttribute("aria-live"), enabled: !button.disabled, label: button.textContent,
      checkedOption: checked ? { value: checked.value, label: checked.textContent, disabled: checked.disabled } : null,
      link: Boolean(line.querySelector("a, button.acquire-link")),
    };
  }, validation, submit);
  // Typing a path: the check answers a moment later, and the line is empty while it does.
  const typePath = async (typed) => {
    await enter(ev, path, typed);
    await waitFor(ev, (s) => document.querySelector(s).textContent.trim() !== "", `the validation of ${typed}`, validation);
    return status();
  };
  const openDialog = async () => {
    await click(trigger);
    await waitFor(ev, (s) => document.querySelector(s)?.open === true, "the Open dialog", dialog);
    assert.equal(await modalOpen(), true, "Open opens a native modal");
  };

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

  await scenario("the header has the board's Open control instead of the old path form", async () => {
    const control = await ev((s) => {
      const el = document.querySelector(s);
      return {
        tag: el.tagName, role: el.getAttribute("role"), name: el.getAttribute("aria-label"), text: el.innerText.trim(),
        popup: el.getAttribute("aria-haspopup"), controls: el.getAttribute("aria-controls"), keys: el.getAttribute("aria-keyshortcuts"),
        title: el.title, folder: el.querySelector(".icon")?.querySelector("path")?.getAttribute("d"),
      };
    }, trigger);
    assert.deepEqual(control, {
      tag: "BUTTON", role: null, name: "Open repository", text: "Open", popup: "dialog", controls: "open-repository-dialog",
      keys: "Control+O", title: "Open repository (Ctrl+O)", folder: "M2 4h5l1.5 1.5H14v7H2z",
    });
    assert.equal(await ev(() => document.querySelector("#repo-path")), null, "the header path form of slices 1–3 is gone");
    assert.equal(await ev(() => document.querySelector(".path-form")), null);
    // With no tab open the board's empty state stands in for the workspace (slice 4 T12).
    assert.equal(await ev(() => document.querySelector("#repo-empty").hidden), false, "the empty state shows");
    assert.equal(await text("#repo-empty h2"), "No repository open");
    assert.equal(await ev(() => document.querySelector("#repo-workspace").hidden), true, "the workspace is hidden");
    assert.equal(await ev(() => document.querySelector("#repo-strip").hidden), true, "the strip is hidden");
    assert.equal(await ev(() => document.querySelector("#repo-name").hidden), true, "the caption is hidden while no tab is open");
  });

  await scenario("opens as the only modal, titled Open repository, on the first enabled Recent row", async () => {
    await openDialog();
    const modals = await ev(() => [...document.querySelectorAll("dialog:modal")].map((d) => document.getElementById(d.getAttribute("aria-labelledby")).textContent));
    assert.deepEqual(modals, ["Open repository"]);
    assert.equal(await ev((s) => document.querySelector(s).getAttribute("aria-labelledby"), dialog), "open-repository-title");
    assert.equal(await ev((s) => document.querySelector(s).tagName, form), "FORM");
    assert.equal(await ev((s) => document.querySelector(s).id, form), "open-repository-form");
    assert.equal(await text("#recent-repositories-title"), "Recent");
    assert.equal(await text("#open-location-title"), "Location");
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#open-repository-form label")].map((label) => label.firstChild.textContent)),
      ["Environment", "Path"]);
    // The board focuses the first Recent row it can open, and the path when there is none.
    assert.equal(await ev(() => document.activeElement.closest("#recent-repositories") !== null), true, "the first Recent row takes focus");
    assert.equal(await ev(() => document.activeElement === document.querySelector("#recent-repositories button.acquire-row:not(:disabled)")), true);
    const recent = await ev(() => [...document.querySelectorAll("#recent-repositories li")].map((li) => {
      const button = li.querySelector("button");
      return {
        name: button.querySelector("strong").textContent, environment: button.querySelector(".meta").textContent,
        path: button.querySelector("code").textContent, state: [...button.querySelectorAll(".meta")].at(-1).textContent,
        disabled: button.disabled, link: Boolean(li.querySelector("button.acquire-link")), unavailable: li.classList.contains("acquire-unavailable"),
      };
    }));
    assert.deepEqual(recent.map((row) => [row.name, row.environment, row.path]), [
      ["evolgit", "Linux", "/home/user/dev/evolgit"],
      ["parser", "WSL · Debian", "/home/user/work/parser"],
      ["notes", "Windows", "C:\\dev\\notes"],
    ]);
    assert.equal(new Set(recent.map((row) => `${row.path} ${row.name}`)).size, recent.length, "no row repeats another");
    // The mock's Debian is enabled, so no row is disabled here; the disabled state has its own scenario.
    assert.deepEqual(recent.map((row) => [row.disabled, row.link, row.unavailable]), [[false, false, false], [false, false, false], [false, false, false]]);
    assert.match(recent[0].state, /^(Closed|Open tab)$/);
    assert.match(recent[0].state, /Closed/);
    assert.equal(await text(validation), "Choose a recent repository or enter a path.");
    assert.deepEqual((await status()).enabled, false);
  });

  await scenario("Escape closes the dialog and returns focus to the Open control", async () => {
    await openDialog();
    await key("Escape");
    await waitFor(ev, (s, t) => !document.querySelector(s).open && document.activeElement === document.querySelector(t), "Escape back to Open", dialog, trigger);
    assert.equal(await modalOpen(), false);
    await openDialog();
    await click(cancel);
    await waitFor(ev, (s, t) => !document.querySelector(s).open && document.activeElement === document.querySelector(t), "Cancel back to Open", dialog, trigger);
  });

  await scenario("Ctrl+O opens the dialog, and never over another dialog or while a repository opens", async () => {
    await ev(() => document.body.focus());
    await press(call, "o", "KeyO", 79, 2);
    await waitFor(ev, (s) => document.querySelector(s)?.open === true, "the Open dialog from Ctrl+O", dialog);
    assert.equal(await modalOpen(), true);
    // A repeated key does not open a second one, and the app's shortcuts stay inert behind the dialog.
    await press(call, "o", "KeyO", 79, 2);
    assert.deepEqual(await ev(() => [...document.querySelectorAll("dialog:modal")].length), 1);
    await press(call, ",", "Comma", 188, 2);
    assert.equal(await ev(() => document.querySelector("#settings").open), false, "Ctrl+, stays inert behind Open");
    await key("Escape");
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    // Settings open: Ctrl+O does not stack a second modal on it.
    await click("#settings-link");
    await waitFor(ev, () => document.querySelector("#settings").open, "Settings");
    await press(call, "o", "KeyO", 79, 2);
    assert.equal(await modalOpen(), false, "Open stays closed while Settings is open");
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#settings").open, "Settings to close");
  });

  await scenario("the Location validation speaks every state of the board, politely and atomically", async () => {
    await openDialog();
    const ready = await typePath("/demo/main");
    assert.equal(ready.text, "Ready to open");
    assert.deepEqual([ready.enabled, ready.label, ready.role, ready.atomic, ready.live], [true, "Open", "status", "true", null]);
    assert.deepEqual([ready.checkedOption.value, ready.checkedOption.label], ["native", "Windows"]);
    const subfolder = await typePath("/demo/main/src");
    assert.equal(subfolder.text, "Ready to open Repository root: /demo/main");
    assert.deepEqual([subfolder.enabled, subfolder.label], [true, "Open"]);
    const worktree = await typePath("/demo/worktree");
    assert.equal(worktree.text, "Worktree of main · opens the repository with this worktree selected");
    assert.deepEqual([worktree.enabled, worktree.label], [true, "Open"]);
    const notRepository = await typePath("/demo/errors/agent_failed");
    assert.equal(notRepository.text, "Not a Git repository.");
    assert.deepEqual([notRepository.enabled, notRepository.label], [false, "Open"]);
    const missing = await typePath("/demo/missing");
    assert.equal(missing.text, "Folder not found.");
    assert.equal(missing.enabled, false);
    // A path the IPC refuses is reported in its own words and opens nothing.
    const refused = await typePath("relative/path");
    assert.equal(refused.text, "Invalid path");
    assert.equal(refused.enabled, false);
    const slow = await typePath("/mnt/c/Users/user/evolgit");
    assert.equal(slow.text, "Not a Git repository. Slow path · WSL access to mounted Windows drives can be slower.");
    assert.equal(slow.enabled, false);
    // An invalid path cannot be submitted, with Enter or with the button.
    await focus(path);
    await key("Enter");
    await wait(ev, 200);
    assert.equal(await modalOpen(), true, "an invalid path cannot be submitted");
    await click(submit);
    assert.equal(await modalOpen(), true);
    const empty = await typePath("");
    assert.equal(empty.text, "Choose a recent repository or enter a path.");
  });

  await scenario("a repository that is already open says so and the button reads Go to tab", async () => {
    await openDialog();
    await typePath("/demo/main");
    await click(submit);
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Opened main"), "the repository to open");
    assert.match(await text("#repo-name"), /^main$/);
    await openDialog();
    const again = await typePath("/demo/main");
    assert.deepEqual([again.text, again.enabled, again.label], ["Already open", true, "Go to tab"]);
    // Go to tab goes to the repository that is open: no second handle, the same view.
    await click(submit);
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Switched to main"), "the switch announcement");
    assert.match(await text("#repo-name"), /^main$/);
    // The Recent row of the open repository reads Open tab; the mock's list does not name this repository.
    const rows = await ev(() => [...document.querySelectorAll("#recent-repositories button")]
      .map((b) => [...b.querySelectorAll(".meta")].at(-1).textContent));
    assert.ok(rows.every((state) => state === "Closed"), "the mock's pinned Recent list names no open repository");
  });

  await scenario("a repository open in a background tab reads Open tab in Recent", async () => {
    // A clone records its destination in the Recent list. The mock's pinned list already names the destination this
    // clone writes, so the row under test names a repository that is really open, as the backend's list would.
    await click(cloneTrigger);
    await waitFor(ev, (s) => document.querySelector(s)?.open === true, "the Clone dialog", cloneDialog);
    await enter(ev, "#clone-url", "https://git.example.test/ok/evolgit.git");
    await enter(ev, "#clone-path", "/home/user/dev/evolgit");
    await waitFor(ev, (s) => document.querySelector(s).textContent.trim() !== "", "the destination answer", "#clone-validation");
    assert.equal(await text("#clone-validation"), "Destination available.");
    await click("#clone-submit");
    await waitFor(ev, (s) => !document.querySelector(s).open, "the Clone dialog to close", cloneDialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Cloned evolgit"), "the clone announcement");
    assert.equal(await text("#repo-name"), "evolgit");
    // A second repository: the cloned tab is now the one the app does not show.
    await openDialog();
    await typePath("/demo/main");
    await click(submit);
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Opened main"), "main to open");
    assert.equal(await text("#repo-name"), "main");
    // Every open repository is an open tab (D2), so the background tab's row says so and not "Closed".
    await openDialog();
    const rows = await ev(() => [...document.querySelectorAll("#recent-repositories li")].map((li) => {
      const button = li.querySelector("button");
      return [button.querySelector("strong").textContent, [...button.querySelectorAll(".meta")].at(-1).textContent, button.disabled];
    }));
    assert.deepEqual(rows, [["evolgit", "Open tab", false], ["parser", "Closed", false], ["notes", "Closed", false]]);
    // Reading the list opens nothing: the two tabs stay two, and no third one appears for the background tab.
    assert.deepEqual(await ev(() => [...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map((el) => el.textContent)),
      ["evolgit", "main"]);
    // Activating that row goes to its tab: the tab the app did not show becomes the selected and focused one, and
    // no second tab is made for the same repository.
    await ev(() => [...document.querySelectorAll("#recent-repositories button")]
      .find((button) => button.querySelector("strong").textContent === "evolgit").click());
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close after the row", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Switched to evolgit"), "the switch to that tab");
    assert.equal(await text("#repo-name"), "evolgit");
    assert.equal(await active(), "#repo-tab-0", "the background tab's own tab takes focus");
    assert.deepEqual(await ev(() => [...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map((el) => el.textContent)),
      ["evolgit", "main"], "no second tab for a repository that is open");
  });

  await scenario("going to a repository open in a background tab focuses that tab and adds none", async () => {
    for (const demo of ["/demo/main", "/demo/clean"]) {
      const name = demo.slice("/demo/".length);
      await openDialog();
      await typePath(demo);
      await click(submit);
      await waitFor(ev, (s) => !document.querySelector(s).open, `the dialog to close after ${demo}`, dialog);
      await waitFor(ev, (n) => document.querySelector("#status")?.textContent.startsWith(`Opened ${n}`), `${demo} to open`, name);
    }
    assert.deepEqual(await ev(() => [...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map((el) => el.textContent)),
      ["main", "clean"]);
    assert.equal(await text("#repo-name"), "clean", "clean is the tab the app shows");
    // main is open in the background tab: the check says so and the button reads Go to tab, as a Recent row does.
    await openDialog();
    const again = await typePath("/demo/main");
    assert.deepEqual([again.text, again.enabled, again.label], ["Already open", true, "Go to tab"]);
    await click(submit);
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Switched to main"), "the switch to the open tab");
    assert.equal(await text("#repo-name"), "main");
    assert.equal(await active(), "#repo-tab-0", "the tab of the repository that was already open takes focus");
    assert.deepEqual(await ev(() => [...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map((el) => el.textContent)),
      ["main", "clean"], "no second tab for a repository that is open");
  });

  await scenario("a distribution that is not enabled is refused, with the themed Enable in Settings link", async () => {
    // Ubuntu-24.04 is off in the mock, as a distribution the user has not enabled is.
    await openDialog();
    const refused = await typePath("\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\repo");
    assert.equal(refused.text, "WSL · Ubuntu-24.04 is not enabled. Enable in Settings");
    assert.deepEqual([refused.enabled, refused.label, refused.link], [false, "Open", true]);
    // The environment select follows the path that names its environment, as the board's does.
    assert.deepEqual(refused.checkedOption, { value: "Ubuntu-24.04", label: "WSL · Ubuntu-24.04 · Not enabled", disabled: true });
    const options = await ev(() => [...document.querySelectorAll("#open-environment option")].map((option) => [option.value, option.textContent, option.disabled]));
    assert.deepEqual(options.slice(0, 3), [["native", "Windows", false], ["Debian", "WSL · Debian", false], ["Ubuntu-24.04", "WSL · Ubuntu-24.04 · Not enabled", true]]);
    await focus(path);
    await key("Enter");
    await wait(ev, 200);
    assert.equal(await modalOpen(), true, "a distribution that is not enabled cannot be opened from here");
    // The link lands on Settings › SSH & Environments and focuses the distributions; Escape comes back to Open.
    await click(`${validation} button.acquire-link`);
    await waitFor(ev, () => document.querySelector("#settings")?.open && document.querySelector("#wsl-list li"), "Settings from the link");
    assert.equal(await ev(() => document.querySelector('#settings .category-rail [aria-controls="ssh-environments"]').getAttribute("aria-current")), "true");
    assert.equal(await ev(() => document.querySelector("#wsl-distributions") === document.activeElement), true, "the distributions take focus");
    await key("Escape");
    await waitFor(ev, (s) => !document.querySelector("#settings").open && document.activeElement === document.querySelector(s), "focus back on Open", trigger);
  });

  await scenario("a Recent row with a distribution that is not enabled is disabled and carries the link", async () => {
    await click("#settings-link");
    await waitFor(ev, () => document.querySelector("#settings")?.open && document.querySelector("#wsl-list li"), "Settings");
    await ev(() => document.querySelector('input[data-name="Debian"]').click());
    await waitFor(ev, () => document.querySelector("#wsl-scan-status").textContent.includes("turned off"), "Debian to be turned off");
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#settings").open, "Settings to close");
    await openDialog();
    const row = await ev(() => {
      const item = [...document.querySelectorAll("#recent-repositories li")].find((li) => li.textContent.includes("parser"));
      const button = item.querySelector("button");
      return {
        disabled: button.disabled, text: button.innerText.replace(/\s+/g, " ").trim(),
        state: [...button.querySelectorAll(".meta")].at(-1).textContent, unavailable: item.classList.contains("acquire-unavailable"),
        link: item.querySelector("button.acquire-link")?.textContent, alert: button.querySelector(".icon path").getAttribute("d"),
      };
    });
    assert.equal(row.disabled, true);
    assert.match(row.text, /Debian[\s\S]*Distribution not enabled/);
    assert.equal(row.state, "Distribution not enabled");
    assert.equal(row.unavailable, true);
    assert.equal(row.link, "Enable in Settings");
    assert.equal(row.alert, "m8 2 6 11H2Zm0 4v3m0 2h.01", "a disabled row shows the alert icon");
    // The list's arrow keys move through the rows that can be opened, never onto a row's link.
    await focus("#recent-repositories button.acquire-row");
    await press(call, "End", "End", 35);
    assert.equal(await ev(() => document.activeElement.querySelector("strong")?.textContent), "notes");
    await press(call, "ArrowDown", "ArrowDown", 40);
    assert.equal(await ev(() => document.activeElement.querySelector("strong")?.textContent), "evolgit", "the arrows wrap over the rows only");
  });

  await scenario("a distribution turned off after the Recent list was read refuses that Open in the Open flow's own words", async () => {
    // The app reads the Recent list and the environments when the dialog opens; a distribution disabled afterwards
    // (Settings opens over the dialog, which keeps its list) leaves that row enabled, and the backend refuses the
    // path with wsl_commit_unavailable. That failed Open speaks the Open flow's words, never the commit path's.
    await openDialog();
    assert.equal(await ev(() => [...document.querySelectorAll("#recent-repositories li")]
      .find((li) => li.textContent.includes("parser")).querySelector("button").disabled), false);
    await click("#settings-link");
    await waitFor(ev, () => document.querySelector("#settings")?.open && document.querySelector("#wsl-list li"), "Settings over the dialog");
    await ev(() => document.querySelector('input[data-name="Debian"]').click());
    await waitFor(ev, () => document.querySelector("#wsl-scan-status").textContent.includes("turned off"), "Debian to be turned off");
    await key("Escape");
    await waitFor(ev, (s) => !document.querySelector("#settings").open && document.querySelector(s).open === true, "the dialog back on top", dialog);
    await ev(() => [...document.querySelectorAll("#recent-repositories li")]
      .find((li) => li.textContent.includes("parser")).querySelector("button").click());
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    await waitFor(ev, () => document.querySelector(".banner.error"), "the refused open");
    const banner = await text(".banner.error");
    assert.match(banner, /^WSL · Debian is not enabled\./);
    assert.doesNotMatch(banner, /commit/i, "the commit path's copy never reaches the Open flow");
    assert.match(banner, /The path is in a WSL distribution that is not enabled for EvolGit, so nothing was opened\./);
    assert.match(banner, /Enable the distribution in Settings, under SSH & Environments, then open the repository again\./);
    assert.equal(await ev(() => document.querySelector("#repo-empty").hidden), false, "nothing was opened");
    assert.equal(await ev(() => document.querySelector("#repo-tabs [role=\"tab\"]")), null);
  });

  await scenario("Browse… is the native folder picker: it fills the path and validates it", async () => {
    await openDialog();
    assert.equal(await ev(() => document.querySelector("#open-browse").hasAttribute("aria-controls")), false, "no #open-folders list exists");
    await click("#open-browse");
    await waitFor(ev, (s) => document.querySelector(s).value !== "", "the picked folder", path);
    assert.equal(await value(path), "/demo/main");
    await waitFor(ev, (s) => document.querySelector(s).textContent.includes("Ready to open"), "the picked path to validate", validation);
    assert.equal(await active(), "#open-path");
  });

  await scenario("a Recent row opens that repository, and its keyboard moves through the list", async () => {
    await openDialog();
    const rows = () => ev(() => [...document.querySelectorAll("#recent-repositories button.acquire-row:not(:disabled)")].map((b) => b.querySelector("strong").textContent));
    const names = await rows();
    assert.deepEqual(names, ["evolgit", "parser", "notes"]);
    await focus("#recent-repositories button");
    for (const [keyName, code, vk, expected] of [["ArrowDown", "ArrowDown", 40, "parser"], ["ArrowDown", "ArrowDown", 40, "notes"], ["ArrowUp", "ArrowUp", 38, "parser"], ["End", "End", 35, "notes"], ["Home", "Home", 36, "evolgit"]]) {
      await press(call, keyName, code, vk);
      assert.equal(await ev(() => document.activeElement.querySelector("strong")?.textContent), expected, `${keyName}`);
    }
    // Enter on a row opens it: the mock's rows are not repositories, so the app reports why and opens nothing.
    await press(call, "Enter", "Enter", 13);
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close after a row", dialog);
    await waitFor(ev, () => document.querySelector(".banner.error"), "the refused open");
    assert.match(await text(".banner.error"), /Not a Git repository/);
    assert.equal(await ev(() => document.querySelector("#repo-empty").hidden), false, "nothing was opened");
  });

  await scenario("Enter submits a ready path and the repository opens", async () => {
    await openDialog();
    await typePath("/demo/clean");
    await focus(path);
    await key("Enter");
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Opened clean"), "the repository to open");
    // The opened repository is a tab, and the board focuses the tab it switched to.
    assert.equal(await active(), "#repo-tab-0", "the opened tab takes focus");
    assert.match(await text("#repo-name"), /^clean$/);
    assert.equal(await errors.length, 0, "no page errors");
  });

  await scenario("at 1024 × 640 the dialog fits with no clipped or overlapping controls", async () => {
    await size(1024, 640);
    await open(page, "?theme=evolgit");
    await waitFor(ev, (s) => document.querySelector(s) !== null, "the app", trigger);
    await openDialog();
    await typePath("/demo/main");
    const geometry = await ev((s) => {
      const area = document.querySelector(s);
      const content = area.querySelector(".acquire-body");
      const { left, right, width, top, bottom } = area.getBoundingClientRect();
      return {
        left, right, width, top, bottom, scroll: document.documentElement.scrollWidth, viewport: innerWidth,
        contentScroll: content.scrollWidth, contentWidth: content.clientWidth, modal: area.matches(":modal"),
      };
    }, dialog);
    assert.ok(geometry.modal && geometry.width > 0 && geometry.left >= 0 && geometry.right <= geometry.viewport
      && geometry.scroll <= geometry.viewport && geometry.contentScroll <= geometry.contentWidth,
    `the Open dialog must fit at 1024 × 640: ${JSON.stringify(geometry)}`);
    assert.deepEqual(await renderedControlIssues(ev, dialog, { minSize: 23.5, clipping: true }), [], "controls are at least 24 × 24 px and never clipped");
  }, { width: 1024, height: 640 });

  for (const theme of ["latte", "evolgit"]) {
    await scenario(`the dialog keeps its tokens in ${theme}`, async () => {
      await openDialog();
      await typePath("/demo/main");
      const tokens = await ev((s) => {
        const area = document.querySelector(s);
        const style = getComputedStyle(area);
        const root = getComputedStyle(document.documentElement);
        return {
          theme: document.documentElement.dataset.theme, background: style.backgroundColor, panel: root.getPropertyValue("--panel").trim(),
          line: root.getPropertyValue("--line").trim(), border: style.borderTopColor, label: style.color, text: root.getPropertyValue("--text").trim(),
        };
      }, dialog);
      const hex = (value) => `rgb(${parseInt(value.slice(1, 3), 16)}, ${parseInt(value.slice(3, 5), 16)}, ${parseInt(value.slice(5, 7), 16)})`;
      assert.equal(tokens.theme, theme);
      assert.equal(tokens.label, hex(tokens.text));
      assert.equal(tokens.border, hex(tokens.line));
      assert.ok(tokens.background !== "" && tokens.border !== "");
    }, { theme });
  }

  assert.deepEqual(errors, [], "page errors");
  if (failures.length) {
    console.error(`\n${failures.length} scenario(s) failed: ${failures.join(" | ")}`);
    process.exitCode = 1;
  } else {
    console.log("\nPASS: every Open dialog scenario");
  }
});
