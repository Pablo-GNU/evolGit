// Screenshots and computed-style comparison of the app mock build against the boards, same theme, for every composer state
// that both have, the Commits column and the Settings "Commits" group (design/evolgit-desktop/02-settings.html):
//   Commits column · composer: nothing staged, with a draft, Command open, Amend + skip-hooks question + Advanced open ·
//   Amend on a published tip, with and without the warning · a hook running (default and Show hook output Always), stopped,
//   refused, and the Commit without hooks… question · signing: waiting and refused · a hook notice kept on reopening.
// It writes <app|board>-<theme>-<state>.png and compare-<theme>.txt, and compare-summary.txt with the parts that differ per state
// and whether the same parts differ in every theme.
// Usage, from the repository root: node ui/scripts/commits-shots.mjs [theme[,theme...]] [outDir]   (`pnpm --dir ui build:mock` first)
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { demoEvent } from "../../tests/design/lib/demo-events.mjs";

const themes = (process.argv[2] ?? "evolgit,latte,frappe,macchiato,mocha").split(",");
const out = resolve(process.argv[3] ?? "/tmp/evolgit-shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// The properties that make up the look of each part, read from the live page.
const props = ["display", "gridTemplateColumns", "gap", "padding", "margin", "minHeight", "maxHeight", "width", "height", "borderTopWidth", "borderLeftWidth",
  "borderBottomWidth", "borderTopColor", "borderLeftColor", "borderBottomColor", "borderRadius", "backgroundColor", "color",
  "fontFamily", "fontSize", "fontWeight", "lineHeight", "textAlign", "alignItems", "justifyContent", "overflow", "textOverflow", "whiteSpace", "position",
  "flexDirection", "flexGrow", "outlineStyle", "boxShadow", "resize", "cursor"];
const columnParts = ["#repository-history", ".pane-label", "#history-heading", "#revisions > li", "#revision-0", ".revision-content", ".revision-title",
  ".revision-meta", ".graph", ".dot", "#commit-trigger", "#commit-staged", "#commit-staged .icon", "#commit-draft", "#commit-open"];
const composerParts = ["#commit-composer", "#commit-composer .dialog-head", "#commit-title", "#commit-form", ".commit-scroll", ".commit-message",
  "#commit-message-title", ".commit-subject", "#commit-subject-label", "#commit-length", "#commit-message", "#commit-expanded", "#commit-expanded label",
  "#commit-body", ".commit-option", ".commit-option label", ".commit-coauthor", "#commit-coauthor", "#commit-add-coauthor", "#commit-coauthor-error",
  "#commit-coauthors", "#commit-coauthors button", "#commit-coauthors button .icon", "#commit-coauthors .profile-person", "#commit-coauthors .profile-avatar",
  "#commit-coauthors .profile-name", ".commit-sidebar", ".commit-staged-group", "#commit-staged-title", "#commit-staged-list", "#commit-staged-list li",
  ".commit-staged-path", "#commit-staged-list .meta", ".commit-footer", "#commit-announcement", "#commit-blocked", "#commit-command-details",
  "#commit-command-details summary", ".commit-actions", "#commit-cancel", "#commit-submit"];
const commandParts = ["#commit-command-details", "#commit-preview", "#commit-command", ".commit-footer", "#commit-composer"];
// The Commit, Signing and Advanced groups with Amend on, the skip-hooks question open and Advanced open.
const optionParts = ["[aria-labelledby=\"commit-actions-title\"]", "#commit-actions-title", ".commit-quick", ".commit-quick .commit-check", ".commit-quick .commit-check input",
  "#commit-amend-reason", "#commit-amend-target", "#commit-replaces", "#commit-replaces .commit-target-verb", "#commit-replaces code", "#commit-replaces .commit-target-title",
  "#commit-amend-options", "label[for=commit-amend-mode]", "#commit-amend-mode", "#commit-amend-options .commit-check", "#commit-upstream", "#commit-upstream .icon",
  "#commit-skip-help", "#commit-confirm", "#commit-confirm > div", "#commit-confirm strong", "#commit-skip-scope", "#commit-confirm-skip", "#commit-cancel-skip",
  "[aria-labelledby=\"commit-signing-title\"]", "#commit-signing-title", "#commit-signing", "#commit-signing .commit-check", "label[for=commit-sign]", "#commit-sign", "#commit-sign-default",
  "#commit-options", "#commit-options summary", ".commit-options-list", "#commit-allow-empty-option", "#commit-allow-empty-note", ".commit-sidebar", "#commit-submit", "#commit-blocked"];
// The hook feedback of the footer and what sits around it.
const hookParts = [".commit-footer", ".commit-hook-feedback", "#commit-hook-status", "#commit-hook-status .icon", "#commit-hook-consequence", "#commit-hook-actions",
  "#commit-hook-stop", "#commit-hook-retry", "#commit-hook-skip", "#commit-hooks", "#commit-hook-log", "#commit-confirm", "#commit-confirm-skip", "#commit-cancel-skip",
  "#commit-blocked", "#commit-command-details", ".commit-actions", ".commit-actions [data-confirm-hint]", "#commit-confirm [data-confirm-hint]", "#commit-cancel", "#commit-submit"];
// The banner of a refused attempt, and what sits around it.
const bannerParts = ["#commit-composer .dialog-head", "#commit-banner", "#commit-banner .commit-banner", "#commit-banner .commit-banner .icon", ".commit-scroll",
  "#commit-message", "#commit-blocked", ".commit-actions", "#commit-submit"];
const upstreamParts = ["#commit-amend-target", "#commit-replaces", "#commit-upstream", "#commit-upstream .icon", ".commit-sidebar", "#commit-submit"];
const settingsParts = ["#commit-settings", "#commits-title", "#commit-settings .setting-row", "#commit-settings label.refresh-toggle", "#commit-settings .refresh-toggle > .group-title",
  "#confirm-skip-hooks + .refresh-track", "#confirm-skip-hooks ~ .refresh-on", "#confirm-skip-hooks ~ .refresh-off", "label[for=hook-output]", "#hook-output",
  "#warn-amend-remote + .refresh-track", ".commit-signoff-copy", "#commit-signoff-label", "#commit-signoff-help", "label[for=sign-commits]", "#sign-commits",
  "#commit-environment-help", "#commit-settings-status"];
const measure = (selectors, names) => selectors.map((selector) => {
  const el = document.querySelector(selector);
  if (!el) return [selector, null];
  const style = getComputedStyle(el);
  const box = el.getBoundingClientRect();
  return [selector, { ...Object.fromEntries(names.map((n) => [n, style[n]])), box: [box.x, box.y, box.width, box.height].map((n) => Math.round(n * 100) / 100).join(",") }];
});
const rectOf = (selector) => { const r = document.querySelector(selector).getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; };
// The same draft in both: a subject, a body and one co-author, typed as `input` events.
const draftIn = () => {
  const set = (selector, value) => { const f = document.querySelector(selector); f.value = value; f.dispatchEvent(new Event("input", { bubbles: true })); };
  set("#commit-message", "fix: round course progress");
  set("#commit-body", "Keep fractional values until rendering.");
  set("#commit-coauthor", "Example User <user@example.invalid>");
  document.querySelector("#commit-add-coauthor").click();
};

// Amend on (the tip's message is loaded), the skip-hooks question open, Advanced open.
const optionsIn = () => {
  document.querySelector("#commit-amend").click();
  document.querySelector("#commit-skip-hooks").click();
  document.querySelector("#commit-options summary").click();
};

const report = (label, app, board) => {
  const rows = [`## ${label}`];
  for (const [i, [selector, a]] of app.entries()) {
    const b = board[i][1];
    if (!a && !b) { rows.push(`${selector}: absent in both, identical`); continue; }
    if (!a || !b) { rows.push(`${selector}: app=${a ? "present" : "MISSING"} board=${b ? "present" : "MISSING"}`); continue; }
    const diffs = Object.keys(a).filter((k) => a[k] !== b[k]).map((k) => `${k}: app=${a[k]} | board=${b[k]}`);
    rows.push(`${selector}: ${diffs.length ? "\n    " + diffs.join("\n    ") : "identical"}`);
  }
  return rows;
};

const summary = new Map();
await inChrome(async ({ open, size, ev, call }) => {
  await size(1440, 900);
  const shot = async (name, clipSelector) => {
    const clip = clipSelector && await ev(rectOf, clipSelector);
    const { data } = await call("Page.captureScreenshot", { format: "png", ...(clip && { clip: { ...clip, scale: 1 } }) });
    writeFileSync(`${out}/${name}.png`, Buffer.from(data, "base64"));
  };
  const click = (selector) => ev((s) => document.querySelector(s).click(), selector);
  const choose = (selector, value) => ev((s, v) => { const f = document.querySelector(s); f.value = v; f.dispatchEvent(new Event("change", { bubbles: true })); }, selector, value);
  const until = async (predicate, ms = 4000) => { for (let i = 0; i < ms / 50 && !(await ev(predicate)); i++) await wait(50); };

  // One flow is written once and run on the app and on the board; `side.app` tells them apart where the two differ.
  const flows = [
    ["main", async (side) => {
      await side.load({ path: "/demo/main" });
      await side.snap("Commits column", columnParts, "commits", "#repository-history");
      await side.stage();
      await click("#commit-open"); await wait(300); await ev(draftIn); await wait(150);
      await side.snap("Composer, with a draft", composerParts, "composer");
      await click("#commit-command-details summary"); await wait(300);
      await side.snap("Composer, Command open", commandParts, "composer-command");
      await ev(optionsIn); await wait(300);
      await side.snap("Composer, Amend on, skip-hooks question and Advanced open", optionParts, "composer-options");
    }],
    ["initial", async (side) => {
      await side.load({ path: "/demo/clean" });
      await click("#commit-open"); await wait(400);
      await side.snap("Composer, nothing staged, nothing typed", composerParts, "composer-initial");
    }],
    ["refused", async (side) => {
      await side.load({ path: "/demo/main" });
      await side.stage();
      await click("#commit-open"); await wait(300); await click("#commit-submit"); await wait(300);
      await side.snap("Composer, refused: Enter a commit subject", bannerParts, "composer-refused", "#commit-composer");
    }],
    ["published", async (side) => {
      await side.load({ path: "/demo/commit/published", tab: 1 });
      await click("#commit-open"); await wait(300); await click("#commit-amend"); await wait(300);
      await side.snap("Composer, Amend on a published tip", upstreamParts, "composer-published");
    }],
    ["warn-off", async (side) => {
      await side.load({ path: "/demo/commit/published", tab: 1, demo: ["Settings: Warn before amending · Off"], settings: { toggle: ["warn-amend-remote"] } });
      await click("#commit-open"); await wait(300); await click("#commit-amend"); await wait(300);
      await side.snap("Composer, Amend on a published tip, Warn before amending Off", upstreamParts, "composer-warn-off");
    }],
    ["hooks-running", async (side) => {
      await side.load({ path: "/demo/commit/slow", demo: ["Hook runs long"] });
      await side.stage();
      await click("#commit-open"); await wait(300); await ev(draftIn); await click("#commit-submit");
      if (side.app) await until(() => !document.querySelector("#commit-hook-stop").hidden); else await wait(3800);
      await wait(200);
      await side.snap("Composer, hooks running", hookParts, "composer-hooks-running");
      await click("#commit-hook-stop"); await wait(400);
      await side.snap("Composer, hook stopped", hookParts, "composer-hooks-stopped");
    }],
    ["hooks-running-always", async (side) => {
      await side.load({ path: "/demo/commit/slow", demo: ["Settings: Show hook output · Always", "Hook runs long"], settings: { select: [["hook-output", "Always"]] } });
      await side.stage();
      await click("#commit-open"); await wait(300); await ev(draftIn); await click("#commit-submit");
      if (side.app) await until(() => !document.querySelector("#commit-hook-stop").hidden && document.querySelector("#commit-hook-log").textContent.includes("lint")); else await wait(3800);
      await wait(200);
      await side.snap("Composer, hooks running, Show hook output Always", hookParts, "composer-hooks-running-always");
    }],
    ["hooks-failed", async (side) => {
      await side.load({ path: "/demo/commit/hook", demo: ["Hook fails (pre-commit)"] });
      await side.stage();
      await click("#commit-open"); await wait(300); await ev(draftIn); await click("#commit-submit");
      if (side.app) await until(() => !document.querySelector("#commit-hook-retry").hidden); else await wait(1500);
      await wait(200);
      await side.snap("Composer, hooks refused", hookParts, "composer-hooks-failed");
      await wait(700); await click("#commit-hook-skip"); await wait(300);
      await side.snap("Composer, Commit without hooks… question", hookParts, "composer-hooks-question");
    }],
    ["signing-waits", async (side) => {
      await side.load({ path: "/demo/commit/slow", demo: ["Signing waits for a key"] });
      await side.stage();
      await click("#commit-open"); await wait(300); await ev(draftIn); await choose("#commit-sign", "on"); await click("#commit-submit");
      if (side.app) await until(() => document.querySelector("#commit-hook-status").textContent.includes("Waiting for signing")); else await wait(2000);
      await wait(200);
      await side.snap("Composer, waiting for signing", hookParts, "composer-hooks-signing-waits");
    }],
    ["signing-failed", async (side) => {
      await side.load({ path: "/demo/commit/signing", demo: ["Signing fails"] });
      await side.stage();
      await click("#commit-open"); await wait(300); await ev(draftIn); await choose("#commit-sign", "on"); await click("#commit-submit");
      if (side.app) await until(() => !document.querySelector("#commit-hook-retry").hidden); else await wait(2000);
      await wait(200);
      await side.snap("Composer, signature refused", hookParts, "composer-hooks-signing-failed");
    }],
    ["notice", async (side) => {
      await side.load({ path: "/demo/commit/hookedit", demo: ["Hook changes files"] });
      await side.stage();
      await click("#commit-open"); await wait(300);
      if (side.app) { await click("#commit-amend"); await choose("#commit-amend-mode", "reword"); } else await ev(draftIn);
      await click("#commit-submit");
      if (side.app) await until(() => !document.querySelector("#commit-composer").open && !document.querySelector("#commit-trigger").hidden); else await wait(2500);
      await wait(400);
      await click("#commit-open"); await wait(400);
      await side.snap("Composer, a hook notice kept when the editor opens again", hookParts, "composer-hooks-notice");
    }],
    ["settings", async (side) => {
      if (side.app) {
        await side.load({ path: "/demo/main" });
        await click("#settings-link"); await wait(300);
        await click('#settings .category-rail [aria-controls="git"]'); await wait(300);
        await ev(() => { document.querySelector("#signoff-default").click(); const f = document.querySelector("#hook-output"); f.value = "Always"; f.dispatchEvent(new Event("change", { bubbles: true })); });
      } else {
        await open(resolve("design/evolgit-desktop/02-settings.html"), `?theme=${side.theme}#git`);
        await wait(500);
        await ev(() => { document.querySelector("#commit-signoff").click(); const f = document.querySelector("#hook-output"); f.value = "Always"; f.dispatchEvent(new Event("change", { bubbles: true })); });
        await ev(() => document.querySelector("#commit-settings").scrollIntoView({ block: "start" }));
      }
      await wait(250);
      await side.snap("Settings, Commits group", side.app
        ? settingsParts.map((part) => part.replace("#commit-signoff", "#signoff-default").replace("#signoff-default-label", "#commit-signoff-label").replace("#signoff-default-help", "#commit-signoff-help"))
        : settingsParts, "settings-commits");
    }],
  ];

  for (const theme of themes) {
    const lines = [];
    for (const [name, flow] of flows) {
      const run = async (app) => {
        const taken = [];
        const side = {
          app, theme,
          snap: async (label, parts, file, clip) => { await wait(100); taken.push([label, await ev(measure, parts, props)]); await shot(`${app ? "app" : "board"}-${theme}-${file}`, clip); },
          // The app: open the mock on a path, then change the Settings the flow needs. The board: its demo events, the repository tab.
          async load({ path, tab, demo = [], settings }) {
            if (app) {
              await open(resolve("ui/dist-mock/index.html"), `?theme=${theme}`);
              // Open is a dialog from slice 4 on: its Path field is checked while typing, then its button opens.
              await click("#open-repository");
              await until(() => document.querySelector("#open-repository-dialog")?.open);
              await ev((p) => {
                const field = document.querySelector("#open-path");
                field.value = p;
                field.dispatchEvent(new Event("input", { bubbles: true }));
              }, path);
              await until(() => !document.querySelector("#open-submit").disabled);
              await click("#open-submit");
              await until(() => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden, 6000);
              await wait(200);
              if (settings) {
                await click("#settings-link"); await wait(300);
                await click('#settings .category-rail [aria-controls="git"]'); await wait(200);
                for (const id of settings.toggle ?? []) await click(`#${id}`);
                for (const [id, value] of settings.select ?? []) await choose(`#${id}`, value);
                await click("#close-settings"); await wait(300);
              }
            } else {
              await open(resolve("design/evolgit-desktop/01-workbench.html"), `?theme=${theme}`);
              await wait(500);
              for (const label of demo) await demoEvent(ev, label);
              if (tab !== undefined) { await click(`#repo-tab-${tab}`); await wait(400); }
            }
          },
          // The board's composer needs a staged hunk; the app's mock repository already has a staged file.
          async stage() { if (!app) { await click("#stage-0"); await wait(700); } },
        };
        await flow(side);
        return taken;
      };
      const appTaken = await run(true);
      const boardTaken = await run(false);
      for (const [i, [label, measured]] of appTaken.entries()) {
        const rows = report(label, measured, boardTaken[i][1]);
        lines.push(...rows);
        const differing = rows.filter((row) => !row.startsWith("##") && !row.endsWith("identical")).map((row) => row.split(":")[0]);
        const key = `${name} · ${label}`;
        const perTheme = summary.get(key) ?? new Map();
        perTheme.set(theme, differing);
        summary.set(key, perTheme);
      }
    }
    writeFileSync(`${out}/compare-${theme}.txt`, lines.join("\n") + "\n");
    console.log(`== ${theme}: ${lines.filter((row) => !row.startsWith("##")).length} parts compared`);
  }
});

const report2 = ["Parts whose computed style or box differs from the board, per state; 'same in all themes' says every theme differs in the same parts.", ""];
for (const [key, perTheme] of summary) {
  const sets = [...perTheme.values()].map((parts) => JSON.stringify(parts));
  const same = sets.every((set) => set === sets[0]);
  const parts = [...perTheme.values()][0] ?? [];
  report2.push(`${key}: ${parts.length} parts differ${same ? " (same in all themes)" : " (DIFFERENT ACROSS THEMES: " + [...perTheme].map(([t, p]) => `${t}=${p.length}`).join(" ") + ")"}${parts.length ? "\n    " + parts.join("\n    ") : ""}`);
}
writeFileSync(`${out}/compare-summary.txt`, report2.join("\n") + "\n");
console.log(report2.join("\n"));
