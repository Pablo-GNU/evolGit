// From the repository root: pnpm --dir ui build:mock && node ui/scripts/slice5-shots.mjs
// Compare the shipping state with Demo events > Toggle slice 5 availability, not the offline Discard demo.
import assert from "node:assert/strict";
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { demoEvent } from "../../tests/design/lib/demo-events.mjs";
import { boardURL, click, focus, settleScroll, waitFor } from "../../tests/design/lib/helpers.mjs";
import { openWorkingTree, waitForDiffs, workingTreePath } from "./working-tree-fixture.mjs";

const page = resolve("ui/dist-mock/index.html");
assert.ok(existsSync(page), "run `pnpm --dir ui build:mock` first");
const out = "/tmp/evolgit-shots/slice5";
mkdirSync(out, { recursive: true });
const themes = ["evolgit", "latte", "frappe", "macchiato", "mocha"];
const scroll = "#repository-inspector .inspector-scroll";

// Compare the controls and patch, not fixture-specific file names, text lengths or surrounding rails.
function measure(selector) {
  const area = document.querySelector(selector);
  const bar = document.querySelector("#working-tree-actions");
  const buttons = [...bar.querySelectorAll("button")].map(el => el.getBoundingClientRect());
  const region = area.getBoundingClientRect();
  const diff = document.querySelector("#diff").getBoundingClientRect();
  const parts = ["#working-tree-actions", "#stage-all", "#discard-all-reason", "#stash-open-reason", "#file-0",
    "#stage-file", "#discard-file-0", ".hunk-bar", ".hunk-pick code", ".hunk-actions", "#stage-0", "#discard-hunk-0-0", ".line-code", "#write-status"];
  const styles = {};
  for (const part of parts) {
    const el = document.querySelector(part);
    if (!el?.getClientRects().length) continue;
    const css = getComputedStyle(el);
    styles[part] = { color: css.color, background: css.backgroundColor, font: css.fontSize, weight: css.fontWeight,
      padding: css.padding, gap: css.gap, minHeight: css.minHeight };
  }
  return {
    theme: document.documentElement.dataset.theme, styles,
    hidden: [...document.querySelectorAll("[hidden]")].filter(el => el.getClientRects().length).map(el => el.id || el.localName),
    overflow: Math.max(document.documentElement.scrollWidth - innerWidth, area.scrollWidth - area.clientWidth,
      bar.scrollWidth - bar.clientWidth, -region.left, region.right - innerWidth),
    rows: new Set(buttons.map(b => Math.round((b.top + b.bottom) / 2))).size,
    fits: buttons.every((b, i) => b.height >= 24 && b.left >= region.left && b.right <= region.right &&
      buttons.slice(i + 1).every(c => b.right <= c.left || c.right <= b.left || b.bottom <= c.top || c.bottom <= b.top)),
    top: area.scrollTop, visibleDiff: Math.max(0, Math.min(diff.bottom, region.bottom, innerHeight) - Math.max(diff.top, region.top, 0)),
    files: [...document.querySelectorAll("#files .file")].map(el => el.getAttribute("aria-expanded") === "true"),
    names: [...document.querySelectorAll("#files .file strong")].map(el => el.innerText),
    hunks: [...document.querySelectorAll("#files > li")].flatMap(row => [...row.querySelectorAll(".hunk-bar")]
      .map((_, i) => `Discard hunk ${i + 1} of ${row.querySelector(".file strong").innerText}`)),
    letters: [...document.querySelectorAll("#files .file-kind")].map(el => el.innerText),
    layout: document.querySelector("#working-tree-actions [aria-pressed=true]").innerText,
    summary: document.querySelector("#index-summary").innerText, notice: document.querySelector("#write-message").innerText,
    badge: document.querySelector("#diff .update-badge")?.innerText, focus: document.activeElement.id,
  };
}

// The board's a11y-tree assertions with each fixture's own file names and number of regions.
async function checkTree(call, { files, names, hunks, layout }) {
  const { nodes } = await call("Accessibility.getFullAXTree");
  const named = (role, pattern) => nodes.filter(n => !n.ignored && n.role.value === role && pattern.test(n.name?.value));
  const prop = (node, key) => node.properties.find(p => p.name === key)?.value.value;
  assert.equal(named("toolbar", /^Working tree actions$/).length, 1);
  assert.equal(named("group", /^Diff layout$/).length, 1);
  for (const mode of ["Unified", "Split"]) {
    assert.equal(prop(named("button", new RegExp(`^${mode}$`))[0], "pressed"), String(layout === mode));
  }
  assert.equal(named("region", new RegExp(`^${layout} diff for `)).length, files.filter(Boolean).length);
  for (const [i, name] of names.entries()) {
    const toggles = named("button", /./).filter(n => n.name.value.includes(name) && prop(n, "expanded") !== undefined
      && !n.name.value.startsWith("Discard"));
    assert.deepEqual(toggles.map(n => prop(n, "expanded")), [files[i]], name);
  }
  const actions = named("button", /^(Stash changes…|Discard all…|Discard changes to |Discard hunk )/);
  const expected = ["Stash changes…", "Discard all…", ...names.map(name => `Discard changes to ${name}…`), ...hunks];
  assert.deepEqual(actions.map(action => action.name.value).sort(), expected.sort());
  for (const action of actions) {
    assert.equal(prop(action, "disabled"), true);
    assert.equal(action.description.value, action.name.value === "Stash changes…"
      ? "Stash changes will be available in a later slice." : "Discard is unavailable until Undo is verified on Windows and WSL.");
  }
  assert.equal(named("button", /^Undo$/).length, 0);
}

const report = [];
await inChrome(async ({ open, size, ev, call, key, errors }) => {
  for (const theme of themes) {
    const reference = new Map();
    for (const app of [false, true]) {
      const start = async (suffix = "", event) => {
        await open(app ? page : boardURL("01-workbench.html"), `?theme=${theme}`);
        if (app) await openWorkingTree(ev, workingTreePath + suffix);
        else {
          await demoEvent(ev, "Toggle slice 5 availability");
          if (event) await demoEvent(ev, event);
        }
      };
      const shot = async (state, expanded = "first", layout = "Unified") => {
        await waitForDiffs(ev);
        await settleScroll(ev, scroll);
        const name = `${app ? "app" : "board"}-${theme}-s5-${state}`;
        const { styles, ...facts } = await ev(measure, scroll);
        assert.equal(facts.theme, theme, name);
        assert.deepEqual(facts.hidden, [], name);
        assert.equal(facts.overflow, 0, name);
        assert.ok(facts.files.length > 0, name);
        assert.deepEqual(facts.files, facts.files.map((_, i) => expanded === "all" || (expanded === "first" && !i)), name);
        assert.equal(facts.layout, layout, name);
        if (state === "wide" || state === "default") {
          assert.ok(facts.fits && facts.top === 0 && facts.rows <= (state === "wide" ? 1 : 2), JSON.stringify(facts));
          assert.ok(facts.visibleDiff >= (state === "wide" ? 250 : 150), JSON.stringify(facts));
        }
        if (state === "staged" || state === "unstaged") assert.equal(facts.letters.at(-1), state === "staged" ? "A" : "?");
        if (state === "drift" || state === "lock-details") {
          assert.equal(facts.focus, "stage-file");
          assert.equal(styles["#write-status"].padding, "4px 8px", name);
        }
        if (state === "drift") assert.equal(facts.badge, "Changed", name);
        if (state === "default") {
          assert.equal(styles[".hunk-actions"].gap, "8px", name);
          for (const part of ["#stage-0", "#discard-hunk-0-0"]) assert.equal(styles[part].minHeight, "27px", name);
        }
        if (theme === "evolgit") await checkTree(call, facts);
        const { data } = await call("Page.captureScreenshot", { format: "png" });
        writeFileSync(`${out}/${name}.png`, Buffer.from(data, "base64"));
        report.push(`${name}: ${JSON.stringify(facts)}`);
        if (!app) reference.set(state, styles);
        else {
          const board = reference.get(state);
          const differences = Object.keys({ ...board, ...styles }).filter(k => JSON.stringify(styles[k]) !== JSON.stringify(board[k]));
          report.push(`  style differences: ${differences.join(", ") || "none"}`);
          for (const part of differences) report.push(`    ${part}: app=${JSON.stringify(styles[part])} board=${JSON.stringify(board[part])}`);
        }
      };
      await size(1440, 900);
      await start();
      await shot("wide");
      await size(1024, 640);
      await shot("default");
      await click(ev, "#collapse-all");
      await shot("collapsed", "none");
      await click(ev, "#expand-all");
      await waitForDiffs(ev);
      await ev(() => document.querySelector("#files > li:last-child").scrollIntoView({ block: "end", behavior: "instant" }));
      await shot("expanded", "all");
      if (app && theme === "evolgit") {
        // Unlike the board's offline review, there are no Confirm/Cancel stops or synthetic untracked patch.
        const order = ["expand-all", "collapse-all", "unified-view", "split-view", "stage-all", "discard-all", "stash-open",
          "file-0", "stage-file", "discard-file-0", "diff",
          ...[0, 1, 2].flatMap(i => [`hunk-${i}`, `stage-${i}`, `discard-hunk-0-${i}`]),
          ...[1, 2, 3].flatMap(i => [`file-${i}`, `stage-file-${i}`, `discard-file-${i}`, `file-diff-${i}`]), "discard-hunk-3-0"];
        await focus(ev, "#expand-all");
        for (const id of order) {
          assert.equal(await ev(() => document.activeElement.id), id);
          await key("Tab");
        }
        assert.equal(await ev(() => document.activeElement.closest("#repository-inspector") === null), true);
      }
      await focus(ev, "#split-view");
      await click(ev, "#split-view");
      await shot("split", "all", "Split");
      await click(ev, "#unified-view");
      for (const [state, label] of [["staged", "Unstage all"], ["unstaged", "Stage all"]]) {
        await click(ev, "#stage-all");
        await waitFor(ev, label => document.querySelector("#stage-all").innerText.trim() === label, label, label);
        await shot(state, "all");
      }
      await start("-stale", "Change a file right before staging");
      await focus(ev, "#stage-file");
      await click(ev, "#stage-file");
      await waitFor(ev, () => document.querySelector("#write-message")?.innerText.includes("Review"), "fresh review after drift");
      await shot("drift");
      await start("-locked", "Git is busy (stays busy)");
      await focus(ev, "#stage-file");
      await click(ev, "#stage-file");
      await waitFor(ev, () => document.querySelector("#show-lock-details")?.getClientRects().length, "lock exhaustion");
      await click(ev, "#show-lock-details");
      await shot("lock-details");
    }
    console.log(`PASS: ${theme}: ${reference.size} pairs`);
  }
  assert.deepEqual(errors, []);
});
writeFileSync(`${out}/compare-slice5-summary.txt`, `${report.join("\n")}\n`);
console.log(`Shots and comparison: ${out}`);
