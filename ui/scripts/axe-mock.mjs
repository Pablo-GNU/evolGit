// axe-core run over the mock build (`pnpm --dir ui build:mock` first) in headless Chrome, in all five themes.
// Reuses the board test harness (tests/design/lib: Chrome over a pipe, the vendored axe-core 4.x), no dependencies.
// Usage, from the repository root: node ui/scripts/axe-mock.mjs [--only <label substring>]
import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { AXE, axeScan } from "../../tests/design/lib/axe.mjs";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { openWorkingTree, waitForDiffs, workingTreePath } from "./working-tree-fixture.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const themes = ["evolgit", "latte", "frappe", "macchiato", "mocha"];
const only = process.argv.includes("--only") ? process.argv[process.argv.indexOf("--only") + 1] : "";

// Steps run inside the page. `until` polls a page predicate (a function) from Node for up to 4 s.
const until = async (ev, predicate, ...args) => {
  for (let i = 0; i < 80; i++) {
    if (await ev(predicate, ...args)) return true;
    await new Promise((r) => setTimeout(r, 50));
  }
  throw new Error(`timed out waiting for ${predicate}`);
};
const click = (ev, selector) => ev((s) => document.querySelector(s).click(), selector);
// Open is a dialog from slice 4 on: its Path field is checked while typing and its button waits for a ready answer.
const openDialog = async (ev) => {
  await click(ev, "#open-repository");
  await until(ev, () => document.querySelector("#open-repository-dialog")?.open);
};
const openPath = async (ev, path) => {
  await openDialog(ev);
  await ev((p) => {
    const field = document.querySelector("#open-path");
    field.value = p;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }, path);
  await until(ev, () => !document.querySelector("#open-submit").disabled);
  await click(ev, "#open-submit");
};
const open = async (ev, path) => {
  await openPath(ev, path);
  // "Opened" is announced with the status; the commit trigger arrives after the commit context. It is replaced by the
  // error banner, or silently by the location note when that note already explains why a WSL path cannot commit.
  await until(ev, () => (document.querySelector("#status")?.textContent.startsWith("Opened")
    && (!document.querySelector("#commit-trigger")?.hidden || document.querySelector("[data-banner]")))
    || document.querySelector(".banner.error"));
};
// Open dialog with a path entered (or none): the validation line has answered once it shows anything.
const openState = async (ev, path) => {
  await openDialog(ev);
  if (path !== undefined) {
    await ev((p) => {
      const field = document.querySelector("#open-path");
      field.value = p;
      field.dispatchEvent(new Event("input", { bubbles: true }));
    }, path);
  }
  await until(ev, () => document.querySelector("#open-validation").textContent.trim() !== "");
};
// A Recent row opens its repository without a check, so a row that is no longer a repository ends in the error banner.
const openRecent = async (ev, name) => {
  await openDialog(ev);
  await ev((n) => [...document.querySelectorAll("#recent-repositories button")]
    .find((button) => button.querySelector("strong").textContent === n).click(), name);
  await until(ev, () => document.querySelector(".banner.error"));
};
// Clone is its own dialog (slice 4 T10): its URL and its destination are checked while they are typed.
const cloneDialog = async (ev) => {
  await click(ev, "#clone-repository");
  await until(ev, () => document.querySelector("#clone-repository-dialog")?.open);
};
const cloneField = async (ev, selector, text) => {
  await ev((s, t) => {
    const field = document.querySelector(s);
    field.value = t;
    field.dispatchEvent(new Event("input", { bubbles: true }));
  }, selector, text);
  await until(ev, () => document.querySelector("#clone-validation").textContent.trim() !== "");
};
// A source and a destination the dialog accepts, ready to clone.
const cloneReady = async (ev, source, destination) => {
  await cloneDialog(ev);
  await cloneField(ev, "#clone-url", source);
  await cloneField(ev, "#clone-path", destination);
  await until(ev, () => !document.querySelector("#clone-submit").disabled);
};
// Settings opens as an overlay from the title bar, as on the board; its list loads when it opens.
const environments = async (ev) => {
  await click(ev, "#settings-link");
  await until(ev, () => document.querySelector("#settings")?.open && document.querySelector("#wsl-list li, #wsl-missing:not([hidden]), #wsl-list-failed:not([hidden]), #wsl-none:not([hidden]), #wsl-linux-note:not([hidden])"));
};
const toggle = (ev, name) => ev((n) => document.querySelector(`input[data-name="${n}"]`).click(), name);
const repair = (ev, name) => click(ev, `[data-repair='${name}']`);
const dialog = (ev) => until(ev, () => document.querySelector("#enable-confirm")?.open);
const accept = (ev) => ev(() => [...document.querySelectorAll("#enable-confirm button")].find((b) => b.textContent === "Confirm").click());
const settled = (ev) => until(ev, () => !document.querySelector("#enable-confirm").open);
const rowHas = (ev, name, text) => until(ev, (n, t) =>
  [...document.querySelectorAll(".wsl-row")].find((r) => r.querySelector("h4")?.textContent === n)?.textContent.includes(t), name, text);

// The commit composer opens from the trigger the board has; text is typed by setting the value and sending `input`.
const composer = async (ev, path) => {
  await open(ev, path);
  await click(ev, "#commit-open");
  await until(ev, () => document.querySelector("#commit-composer")?.open && document.querySelector("#commit-command") !== null);
};
const typeInto = (ev, selector, text) => ev((s, t) => {
  const field = document.querySelector(s); field.value = t; field.dispatchEvent(new Event("input", { bubbles: true }));
}, selector, text);

const choose = (ev, selector, value) => ev((s, v) => {
  const field = document.querySelector(s); field.value = v; field.dispatchEvent(new Event("change", { bubbles: true }));
}, selector, value);

// Show hook output is in Settings › Git; "Only when a hook fails" is the default, so a log that shows while a hook runs needs Always.
const showHookOutput = async (ev, option) => {
  await click(ev, "#settings-link");
  await until(ev, () => document.querySelector("#settings")?.open);
  await click(ev, '#settings .category-rail [aria-controls="git"]');
  await choose(ev, "#hook-output", option);
  await click(ev, "#close-settings");
  await until(ev, () => !document.querySelector("#settings").open);
};

const scenarios = [
  ["empty", "", async () => {}],
  ["repository /demo/main (Linux)", "", async (ev) => { await open(ev, "/demo/main"); }],
  ["repository C:\\demo\\main (Windows)", "", async (ev) => { await open(ev, "C:\\demo\\main"); }],
  ["repository conflicts", "", async (ev) => { await open(ev, "/demo/conflict"); }],
  // The app always uses the board's slice 5 availability state: no destructive reviews or Undo.
  ["Working tree, first diff and unavailable actions", "", async (ev) => { await openWorkingTree(ev); }],
  ["Working tree, expanded all", "", async (ev) => {
    await openWorkingTree(ev);
    await click(ev, "#expand-all");
    await waitForDiffs(ev);
  }],
  ["Working tree, collapsed all", "", async (ev) => {
    await openWorkingTree(ev);
    await click(ev, "#collapse-all");
  }],
  ["Working tree, Split", "", async (ev) => {
    await openWorkingTree(ev);
    await click(ev, "#split-view");
    await until(ev, () => document.querySelector("#diff .split-row"));
  }],
  ["Working tree, all staged", "", async (ev) => {
    await openWorkingTree(ev);
    await click(ev, "#stage-all");
    await until(ev, () => document.querySelector("#stage-all").innerText.trim() === "Unstage all");
    await waitForDiffs(ev);
  }],
  ["Working tree, clean", "", async (ev) => {
    await open(ev, "/demo/clean");
    await until(ev, () => document.querySelector("#diff-empty")?.getClientRects().length);
  }],
  ["Working tree, stale hunk", "", async (ev) => {
    await openWorkingTree(ev, `${workingTreePath}-stale`);
    await click(ev, "#stage-1");
    await until(ev, () => document.querySelector("#write-message")?.innerText.includes("Review the refreshed changes."));
    await waitForDiffs(ev);
  }],
  ["Working tree, Retry and lock Details", "", async (ev) => {
    await openWorkingTree(ev, `${workingTreePath}-locked`);
    await click(ev, "#stage-file");
    await until(ev, () => document.querySelector("#show-lock-details")?.getClientRects().length);
    await click(ev, "#show-lock-details");
  }],
  ["error banner from a Recent row that is no longer a repository", "", async (ev) => { await openRecent(ev, "evolgit"); }],
  ["repository served by the Debian agent (WSL · Debian)", "", async (ev) => { await open(ev, "/demo/wsl"); }],
  ["repository strip with several open repositories and their close buttons", "", async (ev) => {
    // `open()` returns as soon as a repository reads; each tab is awaited until it is read, so the next Open is not
    // refused while the previous repository is still opening (S13).
    for (const [path, name] of [["/demo/main", "main"], ["/demo/clean", "clean"], ["/demo/conflict", "conflict"], ["/demo/wsl", "repo"]]) {
      const before = await ev(() => document.querySelectorAll("#repo-tabs [role=tab]").length);
      await open(ev, path);
      await until(ev, (n, wanted) => document.querySelectorAll("#repo-tabs [role=tab]").length === n
        && document.querySelector("#status")?.textContent.startsWith(`Opened ${wanted}.`), before + 1, name);
    }
  }],
  ["close confirmation with the changed files and paused merge lines", "", async (ev) => {
    await open(ev, "/demo/main");
    await click(ev, "#repo-close-0");
    await until(ev, () => document.querySelector("#close-repository-dialog")?.open
      && !document.querySelector("#close-repository-files").hidden
      && !document.querySelector("#close-repository-merge").hidden);
  }],
  ["close confirmation with the unsaved commit message line", "", async (ev) => {
    await composer(ev, "/demo/main");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-cancel");
    await until(ev, () => document.querySelector("#commit-composer").open === false);
    await click(ev, "#repo-close-0");
    await until(ev, () => document.querySelector("#close-repository-dialog")?.open
      && !document.querySelector("#close-repository-draft").hidden);
  }],
  ["close confirmation of a tab with no changes", "", async (ev) => {
    await open(ev, "/demo/clean");
    await click(ev, "#repo-close-0");
    await until(ev, () => document.querySelector("#close-repository-dialog")?.open);
  }],
  ["Open dialog, the Recent list with a distribution that is not enabled", "", async (ev) => {
    await environments(ev); await toggle(ev, "Debian");
    await until(ev, () => document.querySelector("#wsl-scan-status").textContent.includes("turned off"));
    await click(ev, "#close-settings"); await until(ev, () => !document.querySelector("#settings").open);
    await openDialog(ev);
    await until(ev, () => document.querySelector("#open-repository-dialog").open && document.querySelector("#recent-repositories li"));
  }],
  ["Open dialog, Enable in Settings from a distribution that is not enabled", "", async (ev) => {
    // Ubuntu-24.04 is off in the mock, as a distribution the user has not enabled is.
    await openDialog(ev);
    await ev(() => {
      const field = document.querySelector("#open-path");
      field.value = "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\repo";
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await until(ev, () => document.querySelector("#open-validation .acquire-link"));
  }],
  ["Settings opened from the Open dialog's Enable in Settings", "", async (ev) => {
    await openDialog(ev);
    await ev(() => {
      const field = document.querySelector("#open-path");
      field.value = "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\repo";
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await until(ev, () => document.querySelector("#open-validation .acquire-link"));
    await click(ev, "#open-validation .acquire-link");
    await until(ev, () => document.querySelector("#settings")?.open && document.querySelector("#wsl-list li"));
  }],
  ["Settings, WSL distributions listed (Windows host)", "", async (ev) => { await environments(ev); }],
  // Every state of the Open dialog's Location, as the board draws them (slice 4 T9).
  ["Open dialog, nothing entered", "", async (ev) => { await openState(ev); }],
  ["Open dialog, ready to open", "", async (ev) => { await openState(ev, "/demo/main"); }],
  ["Open dialog, already open (Go to tab)", "", async (ev) => {
    await open(ev, "/demo/main"); await openState(ev, "/demo/main");
  }],
  ["Open dialog, subfolder of a repository", "", async (ev) => { await openState(ev, "/demo/main/src"); }],
  ["Open dialog, a linked worktree's folder", "", async (ev) => { await openState(ev, "/demo/worktree"); }],
  ["Open dialog, not a Git repository", "", async (ev) => { await openState(ev, "/demo/errors/agent_failed"); }],
  ["Open dialog, a folder that is not there", "", async (ev) => { await openState(ev, "/demo/missing"); }],
  ["Open dialog, the slow Windows mount note", "", async (ev) => { await openState(ev, "/mnt/c/Users/user/evolgit"); }],
  // Every state of the Clone dialog, as the board draws them (slice 4 T10).
  ["Clone dialog, nothing entered", "", async (ev) => { await cloneDialog(ev); }],
  ["Clone dialog, a source URL and a destination it can use", "", async (ev) => {
    await cloneReady(ev, "https://git.example.test/ok/sample.git", "C:\\dev\\clone-target");
  }],
  ["Clone dialog, an unencrypted HTTP source", "", async (ev) => {
    await cloneDialog(ev);
    await cloneField(ev, "#clone-url", "http://git.example.test/ok/sample.git");
    await cloneField(ev, "#clone-path", "C:\\dev\\clone-target");
  }],
  ["Clone dialog, a source URL it cannot read", "", async (ev) => {
    await cloneDialog(ev);
    await cloneField(ev, "#clone-url", "not a repository URL");
  }],
  ["Clone dialog, a destination that already has a repository", "", async (ev) => {
    await cloneDialog(ev);
    await cloneField(ev, "#clone-url", "https://git.example.test/ok/sample.git");
    await cloneField(ev, "#clone-path", "C:\\demo\\main");
  }],
  ["Clone dialog, Already cloned here (the destination holds that clone)", "", async (ev) => {
    await cloneReady(ev, "https://git.example.test/owner/cloned.git", "/demo/cloned");
    await until(ev, () => document.querySelector("#clone-validation").textContent.includes("Already cloned here")
      && document.querySelector("#clone-submit").textContent === "Open");
  }],
  ["Clone dialog, a destination in a distribution that is not enabled", "", async (ev) => {
    await cloneDialog(ev);
    await cloneField(ev, "#clone-url", "https://git.example.test/ok/sample.git");
    await cloneField(ev, "#clone-path", "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\sample");
  }],
  ["Clone dialog, cloning with Stop", "", async (ev) => {
    await cloneReady(ev, "https://git.example.test/slow/sample.git", "/demo/axe-clone");
    await click(ev, "#clone-submit");
    await until(ev, () => !document.querySelector("#clone-stop").hidden && document.querySelector("#clone-milestone").textContent !== "");
  }],
  ["Clone dialog, a failed clone with Try again", "", async (ev) => {
    await cloneReady(ev, "https://git.example.test/notfound/sample.git", "/demo/axe-clone");
    await click(ev, "#clone-submit");
    await until(ev, () => document.querySelector("#clone-submit").textContent === "Try again"
      && document.querySelector("#clone-result").textContent.trim() !== "");
  }],
  ["Clone dialog, a network failure with Try again", "", async (ev) => {
    await cloneReady(ev, "https://git.example.test/network/sample.git", "/demo/axe-clone");
    await click(ev, "#clone-submit");
    await until(ev, () => document.querySelector("#clone-submit").textContent === "Try again"
      && document.querySelector("#clone-result").textContent.includes("Network unreachable"));
  }],
  ["Clone dialog, a stopped clone", "", async (ev) => {
    await cloneReady(ev, "https://git.example.test/slow/sample.git", "/demo/axe-clone");
    await click(ev, "#clone-submit");
    await until(ev, () => !document.querySelector("#clone-stop").hidden);
    await click(ev, "#clone-stop");
    await until(ev, () => document.querySelector("#clone-result").textContent.trim() !== "" && document.querySelector("#clone-stop").hidden);
  }],
  ["Clone dialog, a host key the environment does not know", "", async (ev) => {
    await cloneReady(ev, "ssh://git@git.example.test:2222/hostkey/sample.git", "/demo/axe-clone");
    await click(ev, "#clone-submit");
    await until(ev, () => document.querySelector("#clone-host-key-dialog")?.matches(":modal"));
  }],
  ["Clone dialog, a changed host key that cannot be accepted", "", async (ev) => {
    await cloneReady(ev, "ssh://git@git.example.test:2222/changedkey/sample.git", "/demo/axe-clone");
    await click(ev, "#clone-submit");
    await until(ev, () => document.querySelector("#clone-host-key-dialog")?.matches(":modal"));
  }],
  ["Clone dialog, a host key whose known_hosts cannot be written", "", async (ev) => {
    await cloneReady(ev, "ssh://git@readonly.example.invalid:2222/keywrite/sample.git", "/demo/axe-clone");
    await click(ev, "#clone-submit");
    await until(ev, () => document.querySelector("#clone-host-key-dialog")?.matches(":modal"));
    // The pointer guard opens with the dialog; a keyboard activation after the guard writes and fails.
    await new Promise((r) => setTimeout(r, 700));
    await ev(() => document.querySelector("#clone-host-key-accept").click());
    await until(ev, () => document.querySelector("#clone-result").textContent.includes("could not be saved"));
  }],
  ["tool-owned distributions shown (Managed by, disabled switch)", "", async (ev) => {    await environments(ev); await click(ev, "#wsl-show-tool");
    await rowHas(ev, "docker-desktop", "Managed by Docker Desktop");
  }],
  ["rescanning", "", async (ev) => {
    await environments(ev); await click(ev, "#wsl-rescan");
    await until(ev, () => document.querySelector("#wsl-scan-status").textContent.startsWith("Rescanning"));
  }],
  ["confirmation, distribution stopped (willStart)", "", async (ev) => {
    await environments(ev); await toggle(ev, "Ubuntu-24.04"); await dialog(ev);
  }],
  ["confirmation, distribution running (no start)", "", async (ev) => {
    await environments(ev); await toggle(ev, "Fedora"); await dialog(ev);
  }],
  ["Not checked with its hint (opening Settings only lists)", "", async (ev) => {
    await environments(ev);
    await rowHas(ev, "Gentoo", "Agent: Not checked · Press Rescan while it is running to check it.");
    await rowHas(ev, "Fedora", "Agent: Not checked");
    assert.equal(await ev(() => !!document.querySelector("[data-repair='Gentoo'], [data-repair='Fedora']")), false, "no agent button while not checked");
  }],
  ["after Rescan the running distribution is looked at, the stopped one is not", "", async (ev) => {
    await environments(ev); await click(ev, "#wsl-rescan"); await rowHas(ev, "Fedora", "Agent: Not installed");
    await rowHas(ev, "Gentoo", "Agent: Not checked");
  }],
  ["confirmation of Install agent", "", async (ev) => {
    await environments(ev); await repair(ev, "kali-linux"); await dialog(ev);
  }],
  ["confirmation of Reinstall agent on a disabled distribution", "", async (ev) => {
    await environments(ev); await repair(ev, "Ubuntu-24.04"); await dialog(ev);
  }],
  ["fresh plan after confirming", "", async (ev) => {
    await environments(ev); await toggle(ev, "Fedora"); await dialog(ev); await accept(ev);
    await settled(ev); await dialog(ev);
    await until(ev, () => document.querySelector("#enable-description").textContent.includes("is stopped"));
  }],
  ["enabling, agent starting", "", async (ev) => {
    await environments(ev); await toggle(ev, "Ubuntu-24.04"); await dialog(ev); await accept(ev);
    await rowHas(ev, "Ubuntu-24.04", "Starting");
  }],
  ["enabled, agent installed with its Git", "", async (ev) => {
    await environments(ev); await toggle(ev, "Ubuntu-24.04"); await dialog(ev); await accept(ev);
    await rowHas(ev, "Ubuntu-24.04", "Git: Found");
  }],
  ["Install agent on a running distribution after Rescan, installed and still off", "", async (ev) => {
    await environments(ev); await click(ev, "#wsl-rescan"); await rowHas(ev, "Fedora", "Not installed");
    await repair(ev, "Fedora"); await dialog(ev); await accept(ev);
    await rowHas(ev, "Fedora", "Installed · 0.1.0");
    assert.equal(await ev(() => document.querySelector('input[data-name="Fedora"]').checked), false, "Install agent must not enable");
  }],
  ["Install agent on an enabled distribution whose agent is missing", "", async (ev) => {
    await environments(ev); await repair(ev, "kali-linux"); await dialog(ev); await accept(ev);
    await until(ev, () => document.querySelector("#wsl-scan-status").textContent.includes("Agent installed in kali-linux"));
    await rowHas(ev, "kali-linux", "Installed · 0.1.0");
    assert.equal(await ev(() => document.querySelector('input[data-name="kali-linux"]').checked), true, "stays enabled");
  }],
  ["failed with reason", "", async (ev) => {
    await environments(ev);
    await rowHas(ev, "Arch", "Failed · The EvolGit agent did not answer");
  }],
  ["failed repair shows the error", "", async (ev) => {
    await environments(ev); await repair(ev, "Arch"); await dialog(ev); await accept(ev);
    await until(ev, () => document.querySelector("#settings .banner.error"));
  }],
  ["disabled", "", async (ev) => {
    await environments(ev); await toggle(ev, "Debian");
    await until(ev, () => document.querySelector("#wsl-scan-status").textContent.includes("turned off"));
  }],
  ["Open dialog after its Enable in Settings link enabled the distribution", "", async (ev) => {
    await openDialog(ev);
    await ev(() => {
      const field = document.querySelector("#open-path");
      field.value = "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\repo";
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await until(ev, () => document.querySelector("#open-validation .acquire-link"));
    await click(ev, "#open-validation .acquire-link");
    await until(ev, () => document.querySelector("#wsl-list li"));
    await toggle(ev, "Ubuntu-24.04"); await dialog(ev); await accept(ev); await settled(ev);
    await rowHas(ev, "Ubuntu-24.04", "Git: Found");
    await click(ev, "#close-settings");
    await until(ev, () => !document.querySelector("#settings").open);
    await openDialog(ev);
    await until(ev, () => [...document.querySelectorAll("#open-environment option")]
      .find((option) => option.value === "Ubuntu-24.04" && !option.disabled && option.textContent === "WSL · Ubuntu-24.04"));
  }],
  ["commit composer open, nothing typed (blocked on the subject)", "", async (ev) => { await composer(ev, "/demo/main"); }],
  ["commit composer, a refused commit shows its banner (empty subject)", "", async (ev) => {
    await composer(ev, "/demo/main");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-banner").textContent === "Enter a commit subject");
  }],
  ["commit composer, a refused commit shows its banner (nothing staged)", "", async (ev) => {
    await composer(ev, "/demo/clean");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-banner").textContent === "Stage changes to commit");
  }],
  ["commit composer with a subject, body, co-author chip and Command open", "", async (ev) => {
    await composer(ev, "/demo/main");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await typeInto(ev, "#commit-body", "Keep fractional values until rendering.");
    await typeInto(ev, "#commit-coauthor", "Example User <user@example.test>");
    await click(ev, "#commit-add-coauthor");
    await typeInto(ev, "#commit-message", "x".repeat(80));
    await click(ev, "#commit-command-details summary");
    await until(ev, () => document.querySelector("#commit-command").textContent.includes("commit -F -"));
  }],
  ["commit composer with an invalid co-author", "", async (ev) => {
    await composer(ev, "/demo/main");
    await typeInto(ev, "#commit-coauthor", "Not an email");
    await click(ev, "#commit-add-coauthor");
  }],
  ["commit composer with forty staged files (the list scrolls)", "", async (ev) => { await composer(ev, "/demo/commit/many"); }],
  ["commit composer, Amend on a local tip, reword only with Reset author", "", async (ev) => {
    await composer(ev, "/demo/main");
    await click(ev, "#commit-amend");
    await choose(ev, "#commit-amend-mode", "reword");
    await click(ev, "#commit-reset-author");
    await until(ev, () => document.querySelector("#commit-command").textContent.endsWith("--amend --only --reset-author"));
  }],
  ["commit composer, Amend on a published tip (force-push warning)", "", async (ev) => {
    await composer(ev, "/demo/commit/published");
    await click(ev, "#commit-amend");
    await until(ev, () => document.querySelector("#commit-upstream")?.textContent.includes("force push"));
  }],
  ["commit composer, no commit to amend", "", async (ev) => { await composer(ev, "/demo/commit/unborn"); }],
  ["commit composer, skip-hooks question open", "", async (ev) => {
    await composer(ev, "/demo/main");
    await click(ev, "#commit-amend");
    await click(ev, "#commit-skip-hooks");
    await until(ev, () => !document.querySelector("#commit-confirm").hidden);
  }],
  ["commit composer, hooks skipped and signing forced on, Advanced open", "", async (ev) => {
    await composer(ev, "/demo/main");
    await click(ev, "#commit-skip-hooks");
    await click(ev, "#commit-confirm-skip");
    await click(ev, "#commit-signoff");
    await choose(ev, "#commit-sign", "on");
    await click(ev, "#commit-options summary");
    await until(ev, () => document.querySelector("#commit-command").textContent.endsWith("--no-verify -s -S"));
  }],
  ["commit composer, Advanced open with Allow empty (nothing staged)", "", async (ev) => {
    await composer(ev, "/demo/clean");
    await click(ev, "#commit-options summary");
    await click(ev, "#commit-allow-empty");
    await typeInto(ev, "#commit-message", "chore: mark the release");
    await until(ev, () => document.querySelector("#commit-command").textContent.endsWith("--allow-empty"));
  }],
  ["commit composer, the signature failed", "", async (ev) => {
    await composer(ev, "/demo/commit/signing");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-hook-status")?.textContent.includes("exit 128"));
  }],
  ["commit composer, waiting for signing with Cancel", "", async (ev) => {
    await composer(ev, "/demo/commit/slow");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await choose(ev, "#commit-sign", "on");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-hook-status")?.textContent.includes("Waiting for signing"));
  }],
  ["commit composer, a hook running with Stop and its streamed output", "", async (ev) => {
    await open(ev, "/demo/commit/slow");
    await showHookOutput(ev, "Always");
    await click(ev, "#commit-open");
    await until(ev, () => document.querySelector("#commit-composer")?.open && document.querySelector("#commit-command") !== null);
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-hook-log")?.textContent.includes("Waiting for lint checks") && !document.querySelector("#commit-hook-stop").hidden);
  }],
  ["commit composer, the hook was stopped", "", async (ev) => {
    await composer(ev, "/demo/commit/slow");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-hook-stop").hidden);
    await click(ev, "#commit-hook-stop");
    await until(ev, () => document.querySelector("#commit-hook-status")?.textContent.includes("Hook stopped. Nothing was committed."));
  }],
  ["commit composer, the hook refused with Retry and Commit without hooks…", "", async (ev) => {
    await composer(ev, "/demo/commit/hook");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-hook-retry").hidden && !document.querySelector("#commit-hook-skip").hidden);
  }],
  ["commit composer, the Commit without hooks… question open", "", async (ev) => {
    await composer(ev, "/demo/commit/hook");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-hook-skip").hidden);
    // After a failure the same action waits 600 ms (the cooldown).
    await ev(() => new Promise((r) => setTimeout(r, 650)));
    await click(ev, "#commit-hook-skip");
    await until(ev, () => !document.querySelector("#commit-confirm").hidden);
  }],
  ["commit composer, the index lock stayed busy (Retry only)", "", async (ev) => {
    await composer(ev, "/demo/commit/locked");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-hook-retry").hidden);
  }],
  ["commit composer, output past the stream's cap while it runs", "", async (ev) => {
    await open(ev, "/demo/commit/capped");
    await showHookOutput(ev, "Always");
    await click(ev, "#commit-open");
    await until(ev, () => document.querySelector("#commit-composer")?.open && document.querySelector("#commit-command") !== null);
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-hook-log")?.textContent.includes("live output stopped after 60 bytes"));
  }],
  ["commit composer, a refusal after a cap shows the end of the output", "", async (ev) => {
    await composer(ev, "/demo/commit/cappedfail");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-hook-log")?.textContent.includes("showing the end of the output"));
  }],
  ["commit composer, a hook modified files (notice kept when the editor opens again)", "", async (ev) => {
    await open(ev, "/demo/commit/hookedit");
    await showHookOutput(ev, "Always");
    await click(ev, "#commit-open");
    await until(ev, () => document.querySelector("#commit-composer")?.open && document.querySelector("#commit-command") !== null);
    await click(ev, "#commit-amend");
    await choose(ev, "#commit-amend-mode", "reword");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-composer").open);
    await until(ev, () => !document.querySelector("#commit-trigger").hidden);
    await click(ev, "#commit-open");
    await until(ev, () => document.querySelector("#commit-composer")?.open && document.querySelector("#commit-hook-status")?.textContent.includes("A hook modified files"));
  }],
  ["commit composer, Amend with the pointer-confirmation hint showing", "", async (ev) => {
    await composer(ev, "/demo/main");
    await click(ev, "#commit-amend");
    await ev(() => document.querySelector("#commit-submit").dispatchEvent(new MouseEvent("click", { detail: 1, bubbles: true, cancelable: true })));
    await until(ev, () => document.querySelector(".commit-actions [data-confirm-hint]")?.textContent === "Press again to confirm.");
  }],
  ["commit composer, the Skip hooks question with its hint after an early pointer yes", "", async (ev) => {
    await composer(ev, "/demo/main");
    await click(ev, "#commit-skip-hooks");
    await ev(() => document.querySelector("#commit-confirm-skip").dispatchEvent(new MouseEvent("click", { detail: 1, bubbles: true, cancelable: true })));
    await until(ev, () => document.querySelector("#commit-confirm [data-confirm-hint]")?.textContent === "Press again to confirm.");
  }],
  ["commit composer, the stop ended with HEAD moved", "", async (ev) => {
    await composer(ev, "/demo/commit/moved");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-hook-stop").hidden);
    await click(ev, "#commit-hook-stop");
    await until(ev, () => document.querySelector("#commit-hook-consequence")?.textContent.includes("HEAD moved"));
  }],
  ["commit composer, the stop left the staged files changed", "", async (ev) => {
    await composer(ev, "/demo/commit/indexchanged");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-hook-stop").hidden);
    await click(ev, "#commit-hook-stop");
    await until(ev, () => document.querySelector("#commit-hook-consequence")?.textContent.includes("staged files changed"));
  }],
  ["commit composer, the stop left Git not fully stopped", "", async (ev) => {
    await composer(ev, "/demo/commit/stuck");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-hook-stop").hidden);
    await click(ev, "#commit-hook-stop");
    await until(ev, () => document.querySelector("#commit-hook-status")?.textContent.includes("may not have stopped completely"));
  }],
  ["commit composer, a reword whose tree could not be checked (notice kept when the editor opens again)", "", async (ev) => {
    await composer(ev, "/demo/commit/unchecked");
    await click(ev, "#commit-amend");
    await choose(ev, "#commit-amend-mode", "reword");
    await click(ev, "#commit-submit");
    await until(ev, () => !document.querySelector("#commit-composer").open);
    await until(ev, () => !document.querySelector("#commit-trigger").hidden);
    await click(ev, "#commit-open");
    await until(ev, () => document.querySelector("#commit-composer")?.open && document.querySelector("#commit-hook-status")?.textContent.includes("could not check"));
  }],
  ["commit composer, another commit is still running", "", async (ev) => {
    await composer(ev, "/demo/commit/busy");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-hook-status")?.textContent.includes("A commit is already running"));
  }],
  ["commit composer, the command preview could not be made", "", async (ev) => {
    await composer(ev, "/demo/commit/nopreview");
    await click(ev, "#commit-command-details summary");
    await until(ev, () => document.querySelector("#commit-command").textContent.startsWith("Unavailable:"));
  }],
  ["commit composer, nothing staged", "", async (ev) => { await composer(ev, "/demo/clean"); }],
  ["commit composer after the hook refused", "", async (ev) => {
    await composer(ev, "/demo/commit/hook");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-hook-status")?.textContent.includes("Git refused the commit"));
  }],
  ["commit composer, identity unset", "", async (ev) => {
    await composer(ev, "/demo/commit/identity");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-hook-status")?.textContent.includes("Git does not know who you are"));
  }],
  ["commit composer while a commit runs", "", async (ev) => {
    await composer(ev, "/demo/commit/slow");
    await typeInto(ev, "#commit-message", "fix: round course progress");
    await click(ev, "#commit-submit");
    await until(ev, () => document.querySelector("#commit-blocked")?.textContent.includes("Commit in progress"));
  }],
  ["Settings › Git, the Commits group with its defaults", "", async (ev) => {
    await click(ev, "#settings-link");
    await until(ev, () => document.querySelector("#settings")?.open);
    await click(ev, '#settings .category-rail [aria-controls="git"]');
    await until(ev, () => !document.querySelector("#git").hidden && document.querySelector("#commit-settings"));
  }],
  ["Settings › Git, the Commits group with every setting changed", "", async (ev) => {
    await click(ev, "#settings-link");
    await until(ev, () => document.querySelector("#settings")?.open);
    await click(ev, '#settings .category-rail [aria-controls="git"]');
    await ev(() => {
      for (const id of ["confirm-skip-hooks", "warn-amend-remote", "signoff-default"]) document.querySelector(`#${id}`).click();
      for (const [id, value] of [["hook-output", "Never"], ["sign-commits", "Always"]]) {
        const field = document.querySelector(`#${id}`); field.value = value; field.dispatchEvent(new Event("change", { bubbles: true }));
      }
    });
    await until(ev, () => document.querySelector("#commit-settings-status").textContent === "Sign commits: Always.");
  }],
  ["commit composer after Commits settings were changed (sign-off and signing preset, no skip question)", "", async (ev) => {
    await click(ev, "#settings-link");
    await until(ev, () => document.querySelector("#settings")?.open);
    await click(ev, '#settings .category-rail [aria-controls="git"]');
    await ev(() => {
      for (const id of ["confirm-skip-hooks", "signoff-default"]) document.querySelector(`#${id}`).click();
      const field = document.querySelector("#sign-commits"); field.value = "Always"; field.dispatchEvent(new Event("change", { bubbles: true }));
      document.querySelector("#close-settings").click();
    });
    await composer(ev, "/demo/main");
    await click(ev, "#commit-skip-hooks");
    await until(ev, () => document.querySelector("#commit-command").textContent.endsWith("--no-verify -s -S"));
  }],
  ["Linux host", "&host=linux", async (ev) => { await environments(ev); }],
  ["Windows without WSL (Install WSL disabled)", "&host=nowsl", async (ev) => {
    await environments(ev);
    await until(ev, () => document.querySelector("#wsl-missing:not([hidden])")?.textContent.includes("WSL isn't installed on this PC"));
  }],
  ["WSL couldn't be listed (real message, Rescan available)", "&host=listfailed", async (ev) => {
    await environments(ev);
    await until(ev, () => document.querySelector("#wsl-list-failed:not([hidden]) .wsl-error")?.textContent.includes("E_UNEXPECTED"));
    assert.equal(await ev(() => document.querySelector("#wsl-rescan").hasAttribute("aria-disabled")), false);
  }],
  ["Windows with no distributions (Install a distribution disabled)", "&host=nodistros", async (ev) => { await environments(ev); }],
];

const rows = [];
await inChrome(async ({ open: navigate, size, ev, call, errors }) => {
  await size(1440, 900);
  for (const theme of themes) {
    for (const [label, query, run] of scenarios) {
      if (only && !label.includes(only)) continue;
      await navigate(page, `?theme=${theme}${query}`);
      const { exceptionDetails } = await call("Runtime.evaluate", { expression: AXE });
      assert.ok(!exceptionDetails, "axe-core injection failed");
      await run(ev);
      await ev(() => new Promise((r) => setTimeout(r, 150)));
      const result = await ev(axeScan, false);
      rows.push({ label, theme, ...result });
    }
  }
  assert.deepEqual(errors, [], "page errors");
});

const bad = rows.filter((row) => row.violations.length);
for (const label of new Set(rows.map((row) => row.label))) {
  const runs = rows.filter((row) => row.label === label);
  const violations = runs.reduce((sum, row) => sum + row.violations.length, 0);
  const incomplete = runs.reduce((sum, row) => sum + row.incomplete.length, 0);
  console.log(`${violations === 0 ? "ok  " : "FAIL"} ${label}: ${violations} violations in ${runs.length} themes (${incomplete} incomplete)`);
}
for (const row of bad) console.log(JSON.stringify(row, null, 1));
if (process.argv.includes("--incomplete")) for (const row of rows) for (const i of row.incomplete) console.log(row.label, row.theme, i.id, i.nodes, i.targets.join(" ; "));
const incomplete = rows.filter((row) => row.incomplete.length).map((row) => `${row.label}/${row.theme}: ${row.incomplete.map((i) => i.id).join(",")}`);
if (incomplete.length) console.log("needs review (incomplete):", incomplete.slice(0, 12).join(" | "));
console.log(`runs: ${rows.length} | violating runs: ${bad.length}`);
assert.equal(bad.length, 0, "axe-core found violations");
console.log(`PASS: axe-core found no violations in ${rows.length} scenario/theme runs`);
