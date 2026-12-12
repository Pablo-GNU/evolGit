// Headless check of the host-key confirmation (slice 4 T11) in the mock build: the assertions of
// tests/design/specs/workbench-host-key.spec.mjs that apply to the app, run against the app instead of the board, plus
// the states the backend adds (a refused known_hosts write). The mock's first-time key is ED25519 and its changed key
// is RSA, as the board draws them; the destination environment's own name and known_hosts path are what the report
// says, so a Linux host shows "Linux" where the board's stand-in fixture says "Windows".
// Usage, from the repository root: node ui/scripts/host-key-check.mjs   (`pnpm --dir ui build:mock` first)
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { enter, renderedControlIssues, wait, waitFor } from "../../tests/design/lib/helpers.mjs";
import {
  assertPoliteAnnouncements, clearLiveRegions, installLiveRegions, readLiveRegions,
} from "../../tests/design/lib/live-regions.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const dialog = "#clone-repository-dialog", trigger = "#clone-repository";
const url = "#clone-url", path = "#clone-path", submit = "#clone-submit", milestone = "#clone-milestone", result = "#clone-result";
const hostKey = "#clone-host-key-dialog", reject = "#clone-host-key-reject", accept = "#clone-host-key-accept";

await inChrome(async ({ open, size, ev, key, call, errors }) => {
  const failures = [];
  const click = (selector) => ev((s) => document.querySelector(s).click(), selector);
  const text = (selector) => ev((s) => {
    const el = document.querySelector(s);
    return el && el.getClientRects().length ? el.innerText.replace(/\s+/g, " ").trim() : "";
  }, selector);
  const active = () => ev(() => `#${document.activeElement.id}`);
  const modalOpen = (selector) => ev((s) => Boolean(document.querySelector(s)?.matches(":modal")), selector);
  const hostKeyOpen = () => modalOpen(hostKey);
  const facts = () => ev(() => Object.fromEntries([...document.querySelectorAll("#clone-host-key-facts div")]
    .map((row) => [row.querySelector("dt").textContent, row.querySelector("dd").textContent])));
  // A real pointer click (detail 1): the P2/P3 guard ignores a keyboard activation, as on the board.
  const pointerClick = (selector) => ev((s) => document.querySelector(s)
    .dispatchEvent(new MouseEvent("click", { detail: 1, bubbles: true, cancelable: true })), selector);
  const guardOver = async () => {
    const deadline = await ev(() => performance.now() + 680);
    await waitFor(ev, (value) => performance.now() >= value, "the 600 ms guard", deadline);
  };
  const waitHostKey = (label) => waitFor(ev, () => document.querySelector("#clone-host-key-dialog")?.matches(":modal"),
    label ?? "the host key confirmation");
  // A failed SSH clone: the source opens the confirmation once the mock ends the clone with the report.
  const sshHostKey = async (source) => {
    await click(trigger);
    await waitFor(ev, (s) => document.querySelector(s)?.open === true, "the Clone dialog", dialog);
    await wait(ev, 120);
    await enter(ev, url, source);
    await wait(ev, 120);
    await enter(ev, path, "/demo/ssh-clone");
    await waitFor(ev, (s) => !document.querySelector(s).disabled, "the destination to be ready", submit);
    await click(submit);
    await waitHostKey();
  };
  // The polite publications under test, as the board's own live-region assertions read them (once each, in order).
  const polite = async (id, expected, label) => {
    const entries = (await readLiveRegions(ev)).filter((entry) => entry.id === id);
    assertPoliteAnnouncements(entries, expected, label);
    return entries;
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

  await scenario("the confirmation shows host, port, algorithm, SHA-256 fingerprint and the destination environment", async () => {
    await sshHostKey("ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
    assert.equal(await hostKeyOpen(), true, "the confirmation is modal");
    assert.equal(await modalOpen(dialog), true, "the Clone dialog stays open underneath");
    assert.equal(await text("#clone-host-key-title"), "Confirm host key");
    assert.equal(await text("#clone-host-key-write-title"), "If you accept");
    const shown = await facts();
    assert.deepEqual(Object.keys(shown), ["Host", "Port", "Key algorithm", "SHA-256 fingerprint", "Environment"]);
    assert.deepEqual([shown.Host, shown.Port, shown.Environment], ["git.example.test", "2222", "Linux"]);
    assert.equal(shown["Key algorithm"], "ED25519");
    assert.match(shown["SHA-256 fingerprint"], /^SHA256:[A-Za-z0-9+/]{43}$/);
    assert.equal(await ev(() => document.querySelector("#clone-host-key-facts code.mono")?.textContent),
      shown["SHA-256 fingerprint"], "the fingerprint is the board's mono code");
    assert.match(await text("#clone-host-key-copy"),
      /^Linux does not know this host key · Compare the fingerprint with the server before you accept\.$/);
    assert.match(await text("#clone-host-key-write"),
      /^Accepting adds this key to the known_hosts file of Linux\. Nothing is trusted before you accept\.$/);
    assert.equal(await text("#clone-host-key-status"), "Accept only if the fingerprint matches the server you expect.");
    assert.equal(await ev(() => document.querySelector("#clone-host-key-status").getAttribute("role")), "status");
    assert.equal(await ev(() => document.querySelector("#clone-host-key-status").getAttribute("aria-atomic")), "true");
    // Reject is focused by default, and a first-time key offers both choices.
    assert.equal(await active(), "#clone-host-key-reject", "Reject is focused by default");
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#clone-host-key-dialog button")]
      .filter((button) => button.getClientRects().length).map((button) => [button.id, button.disabled])),
    [["clone-host-key-reject", false], ["clone-host-key-accept", false]]);
    assert.equal(await ev((s) => document.querySelector(s).textContent, accept), "Accept and retry");
    // The polite announcement says what rejecting keeps untrusted.
    assert.deepEqual(await ev(() => {
      const region = document.querySelector("#clone-host-key-announcement");
      return [region.textContent, region.getAttribute("role"), region.getAttribute("aria-live")];
    }), ["Confirm the host key for git.example.test:2222 · Reject keeps the key untrusted.", "status", null]);
    // The failed clone keeps its result, its inputs and its Try again, with the host and port the report named.
    assert.equal(await text(result), "The host key for git.example.test:2222 is not known by Linux.");
    assert.equal(await ev((s) => document.querySelector(s).textContent, submit), "Try again");
    assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), true, "nothing is cloned before the decision");
    assert.deepEqual(errors, []);
  });

  await scenario("Accept is explicit and guarded, carries the key shown and retries that clone", async () => {
    await sshHostKey("ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
    // A pointer click inside the 600 ms guard accepts nothing and asks for the second press politely (P2/P3).
    await pointerClick(accept);
    await wait(ev, 120);
    assert.equal(await hostKeyOpen(), true, "an early click does not accept");
    assert.equal(await text("#clone-host-key-dialog [data-confirm-hint]"), "Press again to confirm.");
    assert.equal(await ev(() => document.querySelector("#clone-host-key-dialog [data-confirm-hint]").getAttribute("role")), "status");
    // A repeated keydown on Accept is stopped by the input gate (M1): nothing below the document sees it.
    const delivered = await ev((s) => {
      const button = document.querySelector(s);
      let seen = false;
      button.addEventListener("keydown", () => { seen = true; }, { once: true });
      button.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", repeat: true, bubbles: true, cancelable: true }));
      return seen;
    }, accept);
    assert.equal(delivered, false, "a repeated keydown on Accept is blocked by the input gate");
    assert.equal(await hostKeyOpen(), true, "a repeated key does not accept");
    await guardOver();
    await ev(() => {
      const live = document.querySelector("#clone-milestone");
      const trace = [];
      window.hostKeyTrace = trace;
      new MutationObserver(() => trace.push(live.textContent)).observe(live, { childList: true, subtree: true, characterData: true });
    });
    await pointerClick(accept);
    await waitFor(ev, () => !document.querySelector("#clone-host-key-dialog").open, "the accepted confirmation to close");
    assert.equal(await modalOpen(dialog), true, "the clone continues in its own dialog");
    // The mock writes a key only when the request carries exactly the fingerprint it presents, so a finished clone
    // proves the acceptance carried the key the screen showed; the same clone then runs and finishes.
    await waitFor(ev, (s) => !document.querySelector(s).open, "the retried clone to finish", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent === "Cloned ssh-clone to /demo/ssh-clone",
      "the clone announcement");
    const trace = await ev(() => window.hostKeyTrace);
    assert.ok(trace.includes("Host key accepted · The clone can be retried."), JSON.stringify(trace));
    assert.deepEqual(errors, []);
  });

  await scenario("Escape and Reject keep the key untrusted, restore focus and leave the clone retryable", async () => {
    await sshHostKey("ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#clone-host-key-dialog").open, "Escape to reject");
    assert.equal(await modalOpen(dialog), true, "the Clone dialog stays open");
    assert.equal(await active(), "#clone-submit", "focus returns to the control that opened the Clone dialog");
    assert.equal(await ev((s) => document.querySelector(s).textContent, milestone), "Host key rejected · The clone was not retried.");
    assert.match(await text(result), /not known/, "rejecting keeps the failed clone and its inputs");
    assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), true, "rejecting starts nothing");
    // Try again (after the clone cooldown) reopens the confirmation; its Reject button refuses the same way.
    await guardOver();
    await click(submit);
    await waitHostKey("the confirmation after Try again");
    await click(reject);
    await waitFor(ev, () => !document.querySelector("#clone-host-key-dialog").open, "Reject to close");
    assert.equal(await active(), "#clone-submit");
    assert.equal(await ev((s) => document.querySelector(s).textContent, milestone), "Host key rejected · The clone was not retried.");
    assert.deepEqual(errors, []);
  });

  await scenario("a changed host key has only Reject and leaves the changed-key result in Clone", async () => {
    const source = "ssh://git@git.example.test:2222/changedkey/ssh-clone.git";
    await sshHostKey(source);
    assert.equal(await text("#clone-host-key-title"), "Host key changed");
    const acceptanceHeading = await text("#clone-host-key-write-title");
    const shown = await facts();
    assert.deepEqual([shown.Host, shown.Port, shown.Environment], ["git.example.test", "2222", "Linux"]);
    assert.equal(shown["Key algorithm"], "RSA");
    assert.match(shown["SHA-256 fingerprint"], /^SHA256:[A-Za-z0-9+/]{43}$/);
    assert.match(await text("#clone-host-key-copy"),
      /^This key differs from the one Linux already stores for git\.example\.test · EvolGit will not accept a changed key\.$/);
    assert.match(await text("#clone-host-key-write"),
      /^The stored known_hosts entry for git\.example\.test:2222 stays untouched\.$/);
    assert.equal(await text("#clone-host-key-status"), "Nothing is written for a changed key · Check with the server administrator.");
    assert.equal(await ev(() => document.querySelector("#clone-host-key-announcement").textContent),
      "The host key for git.example.test:2222 changed · Only Reject is available.");
    // The changed-key state offers no acceptance at all: the button is not rendered, and Reject has the focus.
    assert.deepEqual(await ev(() => [...document.querySelectorAll("#clone-host-key-dialog button")]
      .filter((button) => button.getClientRects().length).map((button) => button.id)), ["clone-host-key-reject"]);
    assert.equal(await ev(() => document.querySelector("#clone-host-key-accept").hidden), true);
    assert.equal(await active(), "#clone-host-key-reject");
    await click(reject);
    await waitFor(ev, () => !document.querySelector("#clone-host-key-dialog").open, "Reject to close the changed-key dialog");
    assert.equal(await modalOpen(dialog), true);
    assert.equal(await active(), "#clone-submit");
    assert.equal(await text(submit), "Try again");
    assert.deepEqual(await ev((selectors) => selectors.map((s) => document.querySelector(s).value), [url, path]),
      [source, "/demo/ssh-clone"], "Reject keeps the clone inputs");
    assert.deepEqual({ acceptanceHeading, result: await text(result) }, {
      acceptanceHeading: "", result: "The host key for git.example.test:2222 has changed since Linux last trusted it.",
    });
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#clone-repository-dialog").open, "Escape to close the Clone dialog");
    assert.deepEqual(errors, []);
  });

  await scenario("a changed host key accepts nothing from a click, a submit or a focused Accept", async () => {
    await sshHostKey("ssh://git@git.example.test:2222/changedkey/ssh-clone.git");
    const unchanged = await text(result);
    assert.equal(unchanged, "The host key for git.example.test:2222 has changed since Linux last trusted it.");
    assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), true, "nothing is cloned before the decision");
    // Every route to the acceptance the screen does not render: a programmatic click, a pointer click, the form's own
    // requestSubmit, a dispatched submit event and a focus on the button that is not there.
    await click(accept);
    await pointerClick(accept);
    await ev((s) => document.querySelector(s).requestSubmit(), "#clone-host-key-form");
    await ev((s) => document.querySelector(s)
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })), "#clone-host-key-form");
    await ev((s) => document.querySelector(s).focus(), accept);
    await wait(ev, 200);
    assert.equal(await hostKeyOpen(), true, "the changed-key confirmation stays open");
    assert.equal(await text("#clone-host-key-title"), "Host key changed");
    assert.equal(await text(result), unchanged, "nothing was written for the changed key");
    assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), true, "no clone starts");
    assert.equal(await ev(() => document.querySelector("#clone-milestone").textContent), "", "nothing is announced as accepted");
    // After the cooldown Try again reopens the same changed key, so nothing was accepted in between.
    await guardOver();
    await click(submit);
    await waitHostKey("the changed-key confirmation after Try again");
    assert.equal(await text("#clone-host-key-title"), "Host key changed");
    assert.deepEqual(errors, []);
  });

  await scenario("a closed confirmation writes nothing and Try again respects the clone cooldown", async () => {
    await sshHostKey("ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
    const unchanged = await text(result);
    assert.equal(unchanged, "The host key for git.example.test:2222 is not known by Linux.");
    // A programmatic close takes no decision: the key stays untrusted and the failed clone stays as it was.
    await ev((s) => document.querySelector(s).close(), hostKey);
    assert.equal(await hostKeyOpen(), false, "the confirmation is closed");
    assert.equal(await modalOpen(dialog), true, "the Clone dialog stays open underneath");
    // Losing the window's focus and hiding the page are not an acceptance either.
    await ev(() => {
      window.dispatchEvent(new Event("blur"));
      document.dispatchEvent(new Event("visibilitychange"));
    });
    // A synthetic submit on the closed form accepts nothing: the report went with the close.
    await ev((s) => document.querySelector(s).requestSubmit(), "#clone-host-key-form");
    await ev((s) => document.querySelector(s)
      .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })), "#clone-host-key-form");
    await pointerClick(accept);
    // Try again inside the clone cooldown is ignored, and the closed form still accepts nothing after it.
    await click(submit);
    await wait(ev, 150);
    assert.equal(await hostKeyOpen(), false, "the cooldown ignores Try again");
    await guardOver();
    await ev((s) => document.querySelector(s).requestSubmit(), "#clone-host-key-form");
    await wait(ev, 200);
    assert.equal(await hostKeyOpen(), false, "a closed confirmation does not reopen by itself");
    assert.equal(await text(result), unchanged, "the closed form accepted no key");
    assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), true, "nothing was cloned");
    assert.equal(await ev(() => document.querySelector("#clone-milestone").textContent), "", "nothing is announced as accepted");
    // The confirmation reopens with the same untrusted key: nothing was written by any of the routes above.
    await click(submit);
    await waitHostKey("the confirmation after the cooldown");
    assert.equal(await text("#clone-host-key-title"), "Confirm host key");
    assert.deepEqual(errors, []);
  });

  await scenario("Escape during the write is answered politely and lets the write finish", async () => {
    await sshHostKey("ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
    await guardOver();
    // Escape reaches the dialog as its cancel event; the acceptance is already being written, so the screen says what
    // happens instead of dropping the press silently (D11: an acceptance is never undone by a later key).
    const during = await ev((acceptSelector, hostKeySelector) => {
      const button = document.querySelector(acceptSelector);
      const region = document.querySelector("#clone-host-key-announcement");
      button.dispatchEvent(new MouseEvent("click", { detail: 1, bubbles: true, cancelable: true }));
      const writing = button.disabled;
      document.querySelector(hostKeySelector).dispatchEvent(new Event("cancel", { cancelable: true }));
      return {
        writing, open: document.querySelector(hostKeySelector).open, note: region.textContent,
        role: region.getAttribute("role"),
      };
    }, accept, hostKey);
    assert.equal(during.writing, true, "the acceptance was in flight when Escape arrived");
    assert.equal(during.open, true, "Escape does not abandon a write in flight");
    assert.equal(during.note, "Saving the host key · The confirmation closes when the write finishes.");
    assert.equal(during.role, "status", "the note is polite");
    // The write finishes, the confirmation closes and the clone it retried runs to its end.
    await waitFor(ev, (s) => !document.querySelector(s).open, "the accepted confirmation", hostKey);
    await waitFor(ev, (s) => !document.querySelector(s).open, "the retried clone to finish", dialog);
    await waitFor(ev, () => document.querySelector("#status")?.textContent === "Cloned ssh-clone to /demo/ssh-clone",
      "the clone announcement");
    assert.deepEqual(errors, []);
  });

  await scenario("the confirmation and its rejection are announced politely, once each", async () => {
    await installLiveRegions(ev);
    await clearLiveRegions(ev);
    await sshHostKey("ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
    assert.equal((await polite("clone-host-key-announcement",
      ["Confirm the host key for git.example.test:2222 · Reject keeps the key untrusted."], "the confirmation")).length, 1);
    // Escape rejects: the Clone dialog publishes the refusal once, politely, and the clone stays retryable.
    await clearLiveRegions(ev);
    await key("Escape");
    await waitFor(ev, () => !document.querySelector("#clone-host-key-dialog").open, "Escape to reject");
    assert.equal((await polite("clone-milestone", ["Host key rejected · The clone was not retried."], "the rejection")).length, 1);
    assert.equal(await text(result), "The host key for git.example.test:2222 is not known by Linux.");
    assert.deepEqual(errors, []);
  });

  await scenario("a refused known_hosts write is reported in the Clone dialog and the clone stays retryable", async () => {
    await sshHostKey("ssh://git@readonly.example.invalid:2222/keywrite/ssh-clone.git");
    await guardOver();
    await pointerClick(accept);
    await waitFor(ev, () => !document.querySelector("#clone-host-key-dialog").open, "the refused acceptance");
    assert.equal(await modalOpen(dialog), true, "the Clone dialog reports the refusal");
    await waitFor(ev, (s) => document.querySelector(s).innerText.includes("could not be saved"), "the write failure", result);
    assert.equal(await text(result),
      "The host key could not be saved known_hosts in this environment could not be written, so the key is not trusted "
      + "and nothing was cloned. Check the file's permissions, then accept the key again.");
    assert.equal(await ev(() => document.querySelector("#clone-result").getAttribute("role")), "status");
    assert.deepEqual(await ev((s) => {
      const button = document.querySelector(s);
      return [button.textContent, button.hidden, button.disabled];
    }, submit), ["Try again", false, false], "the clone stays retryable");
    assert.equal(await ev(() => document.querySelector("#clone-stop").hidden), true, "nothing was written");
    // Try again asks for the same key again: the refused write trusted nothing.
    await guardOver();
    await click(submit);
    await waitHostKey("the confirmation after the refused write");
    assert.equal(await text("#clone-host-key-title"), "Confirm host key");
    assert.deepEqual(errors, []);
  });

  await scenario("the confirmation fits at 1024 × 640 with no clipped control", async () => {
    await size(1024, 640);
    await open(page, "?theme=evolgit");
    await waitFor(ev, (s) => document.querySelector(s) !== null, "the app", trigger);
    await sshHostKey("ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
    const geometry = await ev((s) => {
      const area = document.querySelector(s);
      const { left, right, width, top, bottom } = area.getBoundingClientRect();
      return {
        left, right, width, top, bottom, scroll: document.documentElement.scrollWidth, viewport: innerWidth,
        modal: area.matches(":modal"),
      };
    }, hostKey);
    assert.ok(geometry.modal && geometry.width > 0 && geometry.left >= 0 && geometry.right <= geometry.viewport
      && geometry.scroll <= geometry.viewport, `the confirmation must fit at 1024 × 640: ${JSON.stringify(geometry)}`);
    assert.deepEqual(await renderedControlIssues(ev, hostKey, { minSize: 23.5, clipping: true }), []);
  }, { width: 1024, height: 640 });

  for (const theme of ["latte", "macchiato"]) {
    await scenario(`the confirmation keeps its tokens in ${theme}`, async () => {
      await sshHostKey("ssh://git@git.example.test:2222/hostkey/ssh-clone.git");
      const tokens = await ev((s) => {
        const area = document.querySelector(s);
        const style = getComputedStyle(area);
        const root = getComputedStyle(document.documentElement);
        return {
          theme: document.documentElement.dataset.theme, background: style.backgroundColor,
          panel: root.getPropertyValue("--panel").trim(), line: root.getPropertyValue("--line").trim(),
          border: style.borderTopColor, label: style.color, text: root.getPropertyValue("--text").trim(),
        };
      }, hostKey);
      const hex = (value) => `rgb(${parseInt(value.slice(1, 3), 16)}, ${parseInt(value.slice(3, 5), 16)}, ${parseInt(value.slice(5, 7), 16)})`;
      assert.equal(tokens.theme, theme);
      assert.equal(tokens.label, hex(tokens.text));
      assert.equal(tokens.border, hex(tokens.line));
      assert.ok(tokens.background !== "" && tokens.panel !== "");
    }, { theme });
  }

  await call("Emulation.setEmulatedMedia", { features: [] });
  assert.deepEqual(errors, [], "page errors");  if (failures.length) {
    console.error(`\n${failures.length} scenario(s) failed: ${failures.join(" | ")}`);
    process.exitCode = 1;
  } else {
    console.log("\nPASS: every host-key confirmation scenario");
  }
});
