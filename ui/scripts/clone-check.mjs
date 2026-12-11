// Headless check of the Clone repository dialog (slice 4 T10) in the mock build: the assertions of
// tests/design/specs/workbench-clone.spec.mjs that apply to the app, run against the app instead of the board.
// The board's fixtures for its folder list, its Demo outcome selector and its stand-in account data belong to rows
// this slice does not build; what the app cannot reach through the mock is named in the console line of each scenario.
// Usage, from the repository root: node ui/scripts/clone-check.mjs   (`pnpm --dir ui build:mock` first)
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { enter, press, renderedControlIssues, wait, waitFor } from "../../tests/design/lib/helpers.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const dialog = "#clone-repository-dialog", form = "#clone-repository-form", trigger = "#clone-repository";
const url = "#clone-url", path = "#clone-path", submit = "#clone-submit", validation = "#clone-validation";
const sourceStatus = "#clone-source-status", credentialLine = "#clone-credentials", milestone = "#clone-milestone";
const meter = "#clone-meter", result = "#clone-result", fields = "#clone-fields";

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
  const state = () => ev((v, p, s, r) => {
    const line = document.querySelector(v), button = document.querySelector(p);
    const checked = document.querySelector("#clone-environment option:checked");
    return {
      text: line.innerText.replace(/\s+/g, " ").trim(), role: line.getAttribute("role"), atomic: line.getAttribute("aria-atomic"),
      enabled: !button.disabled, label: button.textContent,
      checkedOption: checked ? { value: checked.value, label: checked.textContent, disabled: checked.disabled } : null,
      link: Boolean(line.querySelector("button.acquire-link")),
      linkLabel: line.querySelector("button.acquire-link")?.textContent ?? "",
      result: document.querySelector(r).innerText.replace(/\s+/g, " ").trim(),
      settings: document.querySelector(s).innerText.replace(/\s+/g, " ").trim(),
      settingsLink: Boolean(document.querySelector(s)?.querySelector("button.acquire-link")),
    };
  }, validation, submit, "#clone-environment-settings", result);
  // Typing a URL or a destination: the check answers a moment later, and the line is empty while it does.
  const typeInto = async (selector, typed) => {
    await enter(ev, selector, typed);
    await waitFor(ev, (s) => document.querySelector(s).textContent.trim() !== "", `the answer for ${typed}`, validation);
    await wait(ev, 120);
    return state();
  };
  const openDialog = async (from = "click") => {
    if (from === "keys") await press(call, "O", "KeyO", 79, 10);
    else await click(trigger);
    await waitFor(ev, (s) => document.querySelector(s)?.open === true, "the Clone dialog", dialog);
    await wait(ev, 120);
  };

  const scenario = async (label, test, { width = 1440, height = 900, theme = "evolgit", query = "" } = {}) => {
    await size(width, height);
    await open(page, `?theme=${theme}${query}`);
    try {
      await waitFor(ev, (s) => document.querySelector(s) !== null, "the app", trigger);
      await test();
      console.log(`PASS: ${label}`);
    } catch (error) {
      failures.push(label);
      console.error(`FAIL: ${label}\n${error.stack}`);
    }
  };

  await scenario("the header carries the board's Clone control, and Ctrl+Shift+O opens its dialog", async () => {
    const control = await ev((s) => {
      const el = document.querySelector(s);
      return {
        tag: el.tagName, role: el.getAttribute("role"), name: el.getAttribute("aria-label"), text: el.innerText.trim(),
        popup: el.getAttribute("aria-haspopup"), controls: el.getAttribute("aria-controls"), keys: el.getAttribute("aria-keyshortcuts"),
        title: el.title, download: el.querySelector(".icon")?.querySelector("path")?.getAttribute("d"),
        afterOpen: el.previousElementSibling?.id,
      };
    }, trigger);
    assert.deepEqual(control, {
      tag: "BUTTON", role: null, name: "Clone repository", text: "Clone", popup: "dialog", controls: "clone-repository-dialog",
      keys: "Control+Shift+O", title: "Clone repository (Ctrl+Shift+O)", download: "M8 2v8m-3-3 3 3 3-3M2 10v4h12v-4",
      // The board's band: Open, Clone, the global actions.
      afterOpen: "open-repository",
    });
    await openDialog("keys");
    assert.equal(await modalOpen(), true, "Ctrl+Shift+O opens a native modal");
    // A repeated key does not open a second one, and Ctrl+O does not swap it for the Open dialog.
    await press(call, "O", "KeyO", 79, 10);
    await press(call, "o", "KeyO", 79, 2);
    assert.equal(await ev(() => [...document.querySelectorAll("dialog:modal")].length), 1);
    assert.equal(await ev(() => document.querySelector("#open-repository-dialog").open), false, "Ctrl+O stays inert behind Clone");
    await key("Escape");
    await waitFor(ev, (s, t) => !document.querySelector(s).open && document.activeElement === document.querySelector(t),
      "Escape back to the Clone control", dialog, trigger);
  });

  await scenario("the dialog is the only modal, with the board's source tablist and its disabled accounts source", async () => {
    await openDialog();
    assert.equal(await modalOpen(), true);
    assert.deepEqual(await ev(() => [...document.querySelectorAll("dialog:modal")]
      .map((d) => document.getElementById(d.getAttribute("aria-labelledby")).textContent)), ["Clone repository"]);
    assert.equal(await ev((s) => document.querySelector(s).getAttribute("aria-labelledby"), dialog), "clone-repository-title");
    assert.equal(await ev((s) => document.querySelector(s).tagName, form), "FORM");
    assert.equal(await ev((s) => document.querySelector(s).id, form), "clone-repository-form");
    assert.equal(await text("#clone-source-title"), "Source");
    assert.equal(await text("#clone-destination-title"), "Destination");
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#clone-repository-form label")].map((label) => label.firstChild.textContent)),
      ["Repository URL", "Environment", "Folder"]);
    // Only the URL source works until rows 6/6a exist; the accounts source stays present but disabled (D12).
    assert.deepEqual(await ev(() => [...document.querySelectorAll('[role="tablist"][aria-label="Clone source"] [role="tab"]')]
      .map((tab) => [tab.textContent, tab.getAttribute("aria-selected"), tab.tabIndex, tab.disabled,
        tab.getAttribute("aria-describedby") ?? "", !document.getElementById(tab.getAttribute("aria-controls")).hidden])), [
      ["From URL", "true", 0, false, "", true],
      ["From my accounts", "false", -1, true, "clone-accounts-reason", false],
    ]);
    assert.match(await text("#clone-accounts-reason"), /^Unavailable until a connection exists/);
    assert.equal(await ev(() => document.querySelector("#clone-accounts-reason .acquire-link").textContent), "Add a connection");
    // The URL source is empty and says so, inside a polite atomic region with the facts beside it.
    assert.equal(await text(sourceStatus), "Enter a repository URL.");
    assert.equal(await ev((s) => document.querySelector(s).hidden, "#clone-source-facts"), true);
    assert.equal(await ev((s) => document.querySelector(s).getAttribute("role"), "#clone-source-description"), "status");
    assert.equal(await ev((s) => document.querySelector(s).getAttribute("aria-atomic"), "#clone-source-description"), "true");
    // The board focuses the URL field, and a disabled source tab cannot be arrowed onto.
    assert.equal(await active(), "#clone-url");
    await focus("#clone-url-tab");
    await press(call, "ArrowRight", "ArrowRight", 39);
    assert.equal(await active(), "#clone-url-tab", "a disabled source tab cannot take focus");
  });

  await scenario("it reads the board's four URL forms into Host, Owner / repository and Transport", async () => {
    await openDialog();
    const forms = [
      ["https://git.example.test/owner/sample.git", "git.example.test", "sample", "HTTPS"],
      ["git@git.example.test:owner/sample.git", "git.example.test", "sample", "SSH"],
      ["ssh://git.example.test:2222/owner/sample.git", "git.example.test:2222", "sample", "SSH"],
      ["http://git.example.test/owner/sample.git", "git.example.test", "sample", "HTTP"],
    ];
    for (const [typed, host, repo, transport] of forms) {
      await enter(ev, url, typed);
      await waitFor(ev, (s) => document.querySelector(s).textContent.trim() !== "", `the facts of ${typed}`, sourceStatus);
      assert.deepEqual(await ev(() => Object.fromEntries([...document.querySelectorAll("#clone-source-facts div")]
        .map((row) => [row.querySelector("dt").textContent, row.querySelector("dd").textContent]))), {
        Host: host, "Owner / repository": `owner/${repo}`, Transport: transport,
      });
      assert.equal(await ev((s) => document.querySelector(s).hidden, "#clone-source-facts"), false);
      const seen = await text(sourceStatus);
      assert.equal(seen, transport === "HTTP" ? "Unencrypted connection · HTTP" : "Repository URL recognized.");
      // The destination decides whether the clone can start, and nothing is named yet.
      assert.match(await text(validation), /^Choose a destination folder\.$/);
      assert.equal(await ev((s) => document.querySelector(s).disabled, submit), true);
    }
    // A URL it cannot read is reported in the board's words, and the facts go away with it.
    await enter(ev, url, "not a repository URL");
    await waitFor(ev, (s) => document.querySelector(s).innerText.includes("cannot contain spaces"), "the URL refusal", sourceStatus);
    assert.equal(await text(sourceStatus), "A repository URL cannot contain spaces.");
    assert.equal(await ev((s) => document.querySelector(s).hidden, "#clone-source-facts"), true);
    assert.equal(await ev((s) => document.querySelector(s).disabled, submit), true);
    for (const [typed, words] of [["", "Enter a repository URL."],
      ["ftp://git.example.test/owner/sample.git", "Use an HTTPS, HTTP or SSH repository URL."],
      ["https://git.example.test/owner", "Include the owner and repository name."]]) {
      await enter(ev, url, typed);
      await wait(ev, 120);
      assert.equal(await text(sourceStatus), words);
    }
  });

  await scenario("the destination speaks the board's states, one muted keys line and the not-enabled note", async () => {
    await openDialog();
    await enter(ev, url, "https://git.example.test/owner/sample.git");
    await wait(ev, 120);
    // A folder that is not there, inside a folder that is: the board's "Destination available.".
    const ready = await typeInto(path, "C:\\dev\\clone-target");
    assert.equal(ready.text, "Destination available.");
    assert.deepEqual([ready.enabled, ready.label, ready.role, ready.atomic], [true, "Clone", "status", "true"]);
    // A folder Git would create inside a parent that is not there says so, as the board does.
    const missingParent = await typeInto(path, "/demo/missing/clone-target");
    assert.equal(missingParent.text, "Parent folder is missing · It will be created.");
    assert.deepEqual([missingParent.enabled, missingParent.label], [true, "Clone"]);
    // A destination that is a repository already has something in it.
    const existing = await typeInto(path, "C:\\demo\\main");
    assert.equal(existing.text, "Folder exists and is not empty · Nothing is overwritten.");
    assert.equal(existing.enabled, false);
    const occupied = await typeInto(path, "C:\\demo\\notempty");
    assert.deepEqual([occupied.text, occupied.enabled], ["Folder exists and is not empty · Nothing is overwritten.", false]);
    await key("Escape");
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close", dialog);
    await openDialog();
    const reopened = await state();
    assert.deepEqual([reopened.text, reopened.enabled], [occupied.text, false]);

    const invalid = await typeInto(path, "C:\\dev\\inva<lid");
    assert.equal(invalid.text, "Enter an absolute Windows path without invalid characters.");
    assert.equal(invalid.enabled, false);
    const slow = await typeInto(path, "/mnt/c/src/clone-target");
    assert.equal(slow.text, "Destination available. Slow path · WSL access to mounted Windows drives can be slower.");
    assert.equal(slow.enabled, true);
    // The destination path decides the environment, and a distribution that is not enabled says so.
    const disabled = await typeInto(path, "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\clone-target");
    assert.equal(disabled.text, "WSL · Ubuntu-24.04 is not enabled. Enable in Settings");
    assert.deepEqual([disabled.enabled, disabled.link, disabled.linkLabel], [false, true, "Enable in Settings"]);
    assert.deepEqual(disabled.checkedOption, { value: "Ubuntu-24.04", label: "WSL · Ubuntu-24.04 · Not enabled", disabled: true });
    // The note under Destination names the environment that has to be enabled, with the board's themed link.
    assert.deepEqual([disabled.settings, disabled.settingsLink], ["WSL · Ubuntu-24.04 Enable in Settings", true]);
    // The board's single muted line, and nothing else in the dialog that talks about keys or credentials.
    const keys = await ev(() => {
      const area = document.querySelector("#clone-repository-dialog");
      const words = /\b(keys?|credentials?|tokens?|passwords?|passphrases?|keychain)\b/i;
      const walker = document.createTreeWalker(area, NodeFilter.SHOW_TEXT);
      const matches = [];
      for (let node = walker.nextNode(); node; node = walker.nextNode()) {
        if (!words.test(node.textContent)) continue;
        const el = node.parentElement;
        matches.push({
          text: node.textContent.trim(),
          muted: getComputedStyle(el).color === getComputedStyle(el).getPropertyValue("--muted").trim()
            .replace(/^#([\da-f]{2})([\da-f]{2})([\da-f]{2})$/i, (_, r, g, b) => `rgb(${[r, g, b].map((n) => parseInt(n, 16)).join(", ")})`),
          visible: el.getClientRects().length > 0,
        });
      }
      const attrs = [...area.querySelectorAll("*")].flatMap((el) => ["aria-label", "title", "placeholder"].map((a) => el.getAttribute(a)))
        .filter((str) => words.test(str ?? ""));
      return { matches, attrs, passwordFields: area.querySelectorAll('input[type="password"]').length };
    });
    assert.deepEqual(keys, {
      matches: [{ text: "Uses the SSH keys and credentials of WSL · Ubuntu-24.04", muted: true, visible: true }],
      attrs: [], passwordFields: 0,
    });
    // An enabled distribution has no note, and the line follows the environment the destination is in.
    await ev((s) => {
      const field = document.querySelector(s);
      field.value = "Debian";
      field.dispatchEvent(new Event("change", { bubbles: true }));
    }, "#clone-environment");
    const debian = await typeInto(path, "/home/u/clone-target");
    // The mock answers a path of an enabled distribution as a repository, so the destination reads as one; what is
    // checked here is the environment note and the line, which are the distribution's own.
    assert.equal(debian.text, "Folder exists and is not empty · Nothing is overwritten.");
    assert.equal(debian.settings, "");
    assert.equal(debian.settingsLink, false);
    assert.equal(await ev((s) => document.querySelector(s).hidden, "#clone-environment-settings"), true);
    assert.equal(await ev((s) => document.querySelector(s).textContent, credentialLine), "Uses the SSH keys and credentials of WSL · Debian");
    const options = await ev(() => [...document.querySelectorAll("#clone-environment option")].map((o) => [o.textContent, o.disabled]));
    assert.deepEqual(options.slice(0, 3), [["Windows", false], ["WSL · Debian", false], ["WSL · Ubuntu-24.04 · Not enabled", true]]);
    assert.ok(options.filter(([, disabled]) => disabled).every(([label]) => label.endsWith("· Not enabled")), JSON.stringify(options));
  });

  // The board's "Already cloned here" and its Open button (T14): the destination already holds the clone of that URL.
  // Open shows that clone in a tab of its own — focused, announced as an Open — and a second time goes to that tab.
  await scenario("Already cloned here: the destination holds that clone, and Open shows it without cloning", async () => {
    await openDialog();
    await enter(ev, url, "https://git.example.test/owner/cloned.git");
    await wait(ev, 120);
    const existing = await typeInto(path, "/demo/cloned");
    assert.deepEqual([existing.text, existing.enabled, existing.label], ["Already cloned here", true, "Open"]);
    await click(submit);
    // Open is not a clone: the board starts no operation and its result line stays empty (F1).
    assert.deepEqual(await ev(() => ({
      operation: document.querySelector("#clone-operation").hidden,
      result: document.querySelector("#clone-result").innerText.trim(),
    })), { operation: true, result: "" }, "submitting Open starts no clone");
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close on Open", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Opened cloned"), "the Open announcement");
    assert.deepEqual(await ev(() => [...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map((name) => name.textContent)),
      ["cloned"]);
    assert.equal(await ev(() => document.querySelector("#repo-tabs [role=\"tab\"]").getAttribute("aria-selected")), "true");
    assert.equal(await ev(() => document.activeElement.matches('#repo-tabs [role="tab"][aria-selected="true"]')
      && document.activeElement.querySelector("strong").textContent), "cloned", "the opened tab has the focus");
    // The same clone again: the button still reads Open, and Open goes to the tab that already has it, adding none.
    await openDialog();
    await enter(ev, url, "https://git.example.test/owner/cloned.git");
    await wait(ev, 120);
    const again = await typeInto(path, "/demo/cloned");
    assert.deepEqual([again.text, again.label], ["Already cloned here", "Open"]);
    await click(submit);
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close on Open again", dialog);
    assert.equal(await ev(() => document.querySelectorAll('#repo-tabs [role="tab"]').length), 1, "no second tab");
    assert.deepEqual(errors, [], "no page errors");
  });

  await scenario("Browse… is the native folder picker: the picked folder holds the clone the URL names", async () => {
    await openDialog();
    await enter(ev, url, "https://git.example.test/owner/sample.git");
    await wait(ev, 120);
    assert.equal(await ev(() => document.querySelector("#clone-browse").hasAttribute("aria-controls")), false, "no #clone-folders list exists");
    await click("#clone-browse");
    await waitFor(ev, (s) => document.querySelector(s).value !== "", "the picked folder", path);
    assert.equal(await value(path), "/demo/main/sample");
    await waitFor(ev, (s) => document.querySelector(s).textContent.trim() !== "", "the picked destination to be checked", validation);
    // The mock's picker lands on a repository folder, and a clone is never written into one.
    assert.equal(await text(validation), "Folder exists and is not empty · Nothing is overwritten.");
    assert.equal(await active(), "#clone-path");
  });

  await scenario("cloned: the dialog closes, the new repository is shown and its path is announced", async () => {
    await openDialog();
    await enter(ev, url, "https://git.example.test/ok/clone-target.git");
    await wait(ev, 120);
    const ready = await typeInto(path, "/demo/clone-target");
    assert.deepEqual([ready.text, ready.enabled, ready.label], ["Destination available.", true, "Clone"]);
    await click(submit);
    await waitFor(ev, (s) => !document.querySelector(s).open, "the dialog to close after the clone", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent.startsWith("Cloned"), "the clone announcement");
    assert.equal(await text("#status"), "Cloned clone-target to /demo/clone-target");
    assert.equal(await ev(() => document.querySelector("#status").getAttribute("role")), "status");
    assert.equal(await text("#repo-name"), "clone-target");
    assert.equal(await ev(() => document.querySelector("#main").textContent.includes("clone-target")), true);
    // The cloned repository joins the strip as one selected tab, and that tab holds the focus right after a successful
    // clone, as workbench-clone.spec.mjs asserts: the dialog's queued close event must not take the focus back to the
    // Clone control.
    assert.deepEqual(await ev(() => [...document.querySelectorAll('#repo-tabs [role="tab"] strong')].map((name) => name.textContent)),
      ["clone-target"]);
    assert.equal(await ev(() => document.querySelector("#repo-tabs [role=\"tab\"]").getAttribute("aria-selected")), "true");
    assert.equal(await ev(() => document.activeElement.matches('#repo-tabs [role="tab"][aria-selected="true"]')
      && document.activeElement.querySelector("strong").textContent), "clone-target", "the selected cloned tab has the focus");
    assert.deepEqual(errors, [], "no page errors");
  });

  await scenario("progress rises through Git's phases and only its milestones are announced", async () => {
    await openDialog();
    await enter(ev, url, "https://git.example.test/ok/progress-clone.git");
    await wait(ev, 120);
    await typeInto(path, "/demo/progress-clone");
    await ev((s) => {
      const live = document.querySelector(s);
      const bar = document.querySelector("#clone-meter");
      const trace = { milestones: [], values: [], captions: [] };
      window.cloneTrace = trace;
      new MutationObserver(() => trace.milestones.push(live.textContent)).observe(live, { childList: true, subtree: true, characterData: true });
      new MutationObserver(() => trace.values.push(Number(bar.getAttribute("aria-valuenow")))).observe(bar, { attributes: true, attributeFilter: ["aria-valuenow"] });
      new MutationObserver(() => trace.captions.push(document.querySelector("#clone-phase").textContent)).observe(
        document.querySelector("#clone-phase"), { childList: true, subtree: true, characterData: true });
    }, milestone);
    await click(submit);
    assert.equal(await ev((s) => document.querySelector(s).getAttribute("role"), milestone), "status");
    assert.equal(await ev((s) => document.querySelector(s).getClientRects().length > 0, meter), true);
    assert.equal(await ev((s) => document.querySelector(s).getAttribute("aria-label"), meter), "Clone progress");
    // The board hides the fields and Cancel while a clone runs, shows Stop, and puts focus on it.
    assert.equal(await ev((s) => document.querySelector(s).hidden, fields), true);
    assert.equal(await ev(() => document.querySelector("#clone-cancel").hidden), true);
    assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), false);
    assert.equal(await active(), "#clone-stop");
    assert.equal(await text("#clone-operation-title"), "Clone progress");
    await waitFor(ev, (s) => document.querySelector(s).textContent === "Updating files", "the last phase of the mock's clone", milestone);
    const trace = await ev(() => window.cloneTrace);
    assert.equal(trace.values[0], 0, "the meter starts at nothing");
    assert.ok(trace.values.every((n, i) => i === 0 || n >= trace.values[i - 1]), JSON.stringify(trace.values));
    assert.ok(trace.values.at(-1) > 0, JSON.stringify(trace.values));
    assert.ok(trace.captions.some((caption) => /^Receiving objects · \d+% · \d+ \/ \d+$/.test(caption)), JSON.stringify(trace.captions));
    // Only the milestones are announced: a phase's name, once per phase, never the percent inside it.
    assert.deepEqual(trace.milestones, ["Counting objects", "Receiving objects", "Resolving deltas", "Updating files"]);
    assert.equal(await ev(() => document.querySelector("#clone-phase").closest('[role="status"]') !== null), false, "the caption is not a live region");
    // The mock's clone finishes: the dialog closes and the repository it wrote is shown.
    await waitFor(ev, (s) => !document.querySelector(s).open, "the finished clone", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent === "Cloned progress-clone to /demo/progress-clone", "the clone announcement");
  });

  await scenario("Stop says what it left at the destination, keeps every input and respects reduced motion", async () => {
    await openDialog();
    await enter(ev, url, "https://git.example.test/slow/stopped-clone.git");
    await wait(ev, 120);
    await typeInto(path, "/demo/stopped-clone");
    const before = await ev((u, p) => [document.querySelector(u).value, document.querySelector(p).value], url, path);
    await call("Emulation.setEmulatedMedia", { features: [{ name: "prefers-reduced-motion", value: "reduce" }] });
    await click(submit);
    await waitFor(ev, () => Number(document.querySelector("#clone-meter").getAttribute("aria-valuenow")) > 0, "the clone to make progress");
    // A meter that respects reduced motion: nothing animates, and it still advances.
    assert.deepEqual(await ev(() => {
      const bar = document.querySelector("#clone-fill");
      const style = getComputedStyle(bar);
      return [matchMedia("(prefers-reduced-motion: reduce)").matches, style.animationName, style.transitionDuration, bar.getAnimations().length];
    }), [true, "none", "0s", 0]);
    await waitFor(ev, () => document.querySelector("#clone-milestone").textContent !== "", "the first milestone");
    await waitFor(ev, () => document.querySelector("#clone-phase").textContent.startsWith("Receiving objects · "),
      "the first transfer's receiving caption");
    // Escape stops the clone it interrupts and never closes the dialog.
    await key("Escape");
    await waitFor(ev, (s) => document.querySelector(s).innerText.trim().startsWith("Clone stopped"), "Escape to stop the clone", result);
    assert.equal(await modalOpen(), true, "a stop keeps the dialog open");
    assert.deepEqual(await ev((u, p) => [document.querySelector(u).value, document.querySelector(p).value], url, path), before);
    assert.equal(await text(result), "Clone stopped Nothing was left at /demo/stopped-clone.");
    assert.equal(await ev((s) => document.querySelector(s).textContent, milestone), "");
    assert.equal(await ev((s) => document.querySelector(s).hidden, fields), false, "the fields come back");
    assert.equal(await ev((s) => document.querySelector(s).hidden, submit), false);
    assert.equal(await ev((s) => document.querySelector(s).disabled, submit), false);
    assert.equal(await text("#clone-operation-title"), "Clone result");
    // A stop is not a failure: the same clone can be started again at once, and Stop works the same second time.
    assert.equal(await ev((s) => document.querySelector(s).textContent, submit), "Clone");
    // Capture the second start synchronously, before the mock can deliver its first progress event.
    assert.deepEqual(await ev((s, m) => {
      document.querySelector(s).click();
      const phase = document.querySelector("#clone-phase");
      const meter = document.querySelector("#clone-meter");
      return [phase.hidden, phase.textContent, meter.getAttribute("aria-valuenow"),
        document.querySelector("#clone-fill").style.width, document.querySelector(m).textContent];
    }, submit, milestone), [false, "", "0", "0%", ""]);
    await waitFor(ev, () => document.querySelector("#clone-stop").hidden === false, "the second run");
    await click("#clone-stop");
    await waitFor(ev, (s) => document.querySelector(s).innerText.trim().startsWith("Clone stopped"), "the stopped clone to settle", result);
    await call("Emulation.setEmulatedMedia", { features: [] });
    assert.deepEqual(errors, []);
  });

  await scenario("a failed clone keeps the inputs, explains what happened and holds Try again for 600 ms", async () => {
    // The board's three demo failures (auth, network, not found) are the ones the mock can reach through the URL.
    for (const [kind, expected, link] of [
      ["auth", /^Authentication failed for git\.example\.test/, "Check account in Settings"],
      ["network", /^Network unreachable\. Check your connection, then try again\./, ""],
      ["notfound", /^Repository not found or no access\. Check the URL or select another repository\./, ""],
    ]) {
      await openDialog();
      await enter(ev, url, `https://git.example.test/${kind}/refused-clone.git`);
      await wait(ev, 120);
      await typeInto(path, `/demo/${kind}-clone`);
      const before = await ev((u, p) => [document.querySelector(u).value, document.querySelector(p).value], url, path);
      await click(submit);
      await waitFor(ev, (s) => document.querySelector(s).hasAttribute("hidden") === false
        && document.querySelector(s).textContent.trim() !== "" && document.querySelector("#clone-stop").hidden, `the ${kind} failure`, result);
      assert.equal(await modalOpen(), true);
      assert.deepEqual(await ev((u, p) => [document.querySelector(u).value, document.querySelector(p).value], url, path), before);
      assert.match(await text(result), expected);
      const retry = await ev((p) => {
        const button = document.querySelector(p);
        return { label: button.textContent, hidden: button.hidden, enabled: !button.disabled, link: document.querySelector("#clone-result .acquire-link")?.textContent ?? "" };
      }, submit);
      assert.deepEqual(retry, { label: "Try again", hidden: false, enabled: true, link }, JSON.stringify(retry));
      if (kind === "auth") {
        // An early Try again keeps the failure and starts nothing (M2).
        const retryAfter = await ev(() => performance.now() + 650);
        const shown = await text(result);
        await ev((s) => document.querySelector(s).dispatchEvent(new MouseEvent("click", { detail: 1, bubbles: true, cancelable: true })), submit);
        await wait(ev, 120);
        assert.equal(await text(result), shown, "an early Try again keeps the failure");
        assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), true, "an early Try again starts nothing");
        await waitFor(ev, (value) => performance.now() >= value, "the clone cooldown to expire", retryAfter);
        // The link lands on Settings, from the control that opened this dialog.
        await click("#clone-result .acquire-link");
        await waitFor(ev, () => document.querySelector("#settings")?.open, "Settings from the result link");
        await key("Escape");
        await waitFor(ev, (selector) => !document.querySelector("#settings").open && document.activeElement === document.querySelector(selector), "focus back on Clone", trigger);
      }
    }
    assert.deepEqual(errors, []);
  });

  await scenario("a host-key failure opens the confirmation over the Clone dialog and rejecting keeps it retryable", async () => {
    await openDialog();
    await enter(ev, url, "ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
    await wait(ev, 120);
    await typeInto(path, "/demo/ssh-clone");
    await click(submit);
    await waitFor(ev, () => document.querySelector("#clone-host-key-dialog")?.matches(":modal"), "the host key confirmation");
    // The screen and its decisions are ui/scripts/host-key-check.mjs; here the Clone flow keeps its own state.
    assert.equal(await ev(() => document.querySelectorAll("dialog:modal").length), 2);
    assert.match(await text(result), /^The host key for git\.example\.test:2222 is not known by Linux\.$/);
    assert.equal(await ev((s) => document.querySelector(s).textContent, submit), "Try again");
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#clone-host-key-dialog").open, "Escape to reject");
    assert.equal(await modalOpen(), true, "the Clone dialog stays open");
    assert.equal(await active(), "#clone-submit", "focus returns to the Clone dialog");
    assert.deepEqual(await ev((u, p) => [document.querySelector(u).value, document.querySelector(p).value], url, path),
      ["ssh://git@git.example.test:2222/hostkey/ssh-clone.git", "/demo/ssh-clone"], "rejecting keeps every input");
    assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), true, "rejecting starts nothing");
    assert.deepEqual(errors, []);
  });

  await scenario("at 1024 × 640 the dialog fits with no clipped or overlapping controls", async () => {
    await size(1024, 640);
    await open(page, "?theme=evolgit");
    await waitFor(ev, (s) => document.querySelector(s) !== null, "the app", trigger);
    await openDialog();
    await enter(ev, url, "https://git.example.test/owner/sample.git");
    await wait(ev, 120);
    await typeInto(path, "C:\\dev\\clone-target");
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
    `the Clone dialog must fit at 1024 × 640: ${JSON.stringify(geometry)}`);
    assert.deepEqual(await renderedControlIssues(ev, dialog, { clipping: true }), [], "nothing clips at 1024 × 640");
    // The dialog's own controls are at least 24 × 24 px. The inline Settings links are text-sized, as the board's
    // <a> in a paragraph is (WCAG's inline exception), so they are covered by the clipping check above only.
    for (const region of ["#clone-repository-form .dialog-foot", "#clone-url-panel", "#clone-fields .acquire-fields"]) {
      assert.deepEqual(await renderedControlIssues(ev, region, { minSize: 23.5, clipping: true }), [], `${region} controls`);
    }
  }, { width: 1024, height: 640 });

  for (const theme of ["latte", "evolgit"]) {
    await scenario(`the dialog keeps its tokens in ${theme}`, async () => {
      await openDialog();
      await enter(ev, url, "https://git.example.test/owner/sample.git");
      await wait(ev, 120);
      await typeInto(path, "C:\\dev\\clone-target");
      const tokens = await ev((s) => {
        const area = document.querySelector(s);
        const style = getComputedStyle(area);
        const root = getComputedStyle(document.documentElement);
        return {
          theme: document.documentElement.dataset.theme, background: style.backgroundColor, panel: root.getPropertyValue("--panel").trim(),
          line: root.getPropertyValue("--line").trim(), border: style.borderTopColor, label: style.color, text: root.getPropertyValue("--text").trim(),
          fill: getComputedStyle(document.querySelector("#clone-fill")).backgroundColor, accent: root.getPropertyValue("--accent").trim(),
          muted: getComputedStyle(document.querySelector("#clone-credentials")).color, mutedToken: root.getPropertyValue("--muted").trim(),
        };
      }, dialog);
      const hex = (value) => `rgb(${parseInt(value.slice(1, 3), 16)}, ${parseInt(value.slice(3, 5), 16)}, ${parseInt(value.slice(5, 7), 16)})`;
      assert.equal(tokens.theme, theme);
      assert.equal(tokens.label, hex(tokens.text));
      assert.equal(tokens.border, hex(tokens.line));
      assert.equal(tokens.fill, hex(tokens.accent));
      assert.equal(tokens.muted, hex(tokens.mutedToken));
      assert.ok(tokens.background !== "" && tokens.border !== "");
    }, { theme });
  }

  assert.deepEqual(errors, [], "page errors");
  if (failures.length) {
    console.error(`\n${failures.length} scenario(s) failed: ${failures.join(" | ")}`);
    process.exitCode = 1;
  } else {
    console.log("\nPASS: every Clone dialog scenario");
  }
});
