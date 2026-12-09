// Screenshots and computed-style comparison of the app mock build against the Workbench board, same theme:
// the Commits column, and the open commit composer (Command open; then Amend, the skip-hooks question and Advanced open;
// then the hook states: a hook running with Stop, a hook that refused, and the Commit without hooks… question), and the
// Settings "Commits" group against design/evolgit-desktop/02-settings.html.
// Usage, from the repository root: node ui/scripts/commits-shots.mjs [theme[,theme...]] [outDir]   (`pnpm --dir ui build:mock` first)
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { demoEvent } from "../../tests/design/lib/demo-events.mjs";

const themes = (process.argv[2] ?? "evolgit,latte").split(",");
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
// App path and the board's demo event that lead to the same state, and what to do once the composer is open.
const hookStates = [
  { name: "running", path: "/demo/commit/slow", demo: "Hook runs long", waitMs: 3800, ready: () => !document.querySelector("#commit-hook-stop").hidden },
  { name: "failed", path: "/demo/commit/hook", demo: "Hook fails (pre-commit)", waitMs: 1500, ready: () => !document.querySelector("#commit-hook-retry").hidden },
  { name: "question", path: "/demo/commit/hook", demo: "Hook fails (pre-commit)", waitMs: 1500, ready: () => !document.querySelector("#commit-hook-retry").hidden, then: "question" },
];
// The Settings "Commits" group (the app: Settings › Git; the board: its Git category).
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
    if (!a || !b) { rows.push(`${selector}: app=${a ? "present" : "MISSING"} board=${b ? "present" : "MISSING"}`); continue; }
    const diffs = Object.keys(a).filter((k) => a[k] !== b[k]).map((k) => `${k}: app=${a[k]} | board=${b[k]}`);
    rows.push(`${selector}: ${diffs.length ? "\n    " + diffs.join("\n    ") : "identical"}`);
  }
  return rows;
};

await inChrome(async ({ open, size, ev, call }) => {
  const shot = async (name, clip) => {
    const { data } = await call("Page.captureScreenshot", { format: "png", ...(clip && { clip: { ...clip, scale: 1 } }) });
    writeFileSync(`${out}/${name}.png`, Buffer.from(data, "base64"));
  };
  await size(1440, 900);
  for (const theme of themes) {
    // The app mock: the Commits column, then the composer with a draft, then with Command open.
    await open(resolve("ui/dist-mock/index.html"), `?theme=${theme}`);
    await ev(() => { document.querySelector("#repo-path").value = "/demo/main"; document.querySelector(".path-form").requestSubmit(); });
    for (let i = 0; i < 80 && !(await ev(() => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden)); i++) await wait(50);
    await wait(200);
    const appColumn = await ev(measure, columnParts, props);
    const appBox = await ev(rectOf, "#repository-history");
    await shot(`app-${theme}-full`);
    await shot(`app-${theme}-commits`, appBox);
    await ev(() => document.querySelector("#commit-open").click());
    await wait(300);
    await ev(draftIn);
    await wait(150);
    const appComposer = await ev(measure, composerParts, props);
    await shot(`app-${theme}-composer`);
    await ev(() => { document.querySelector("#commit-command-details summary").click(); });
    await wait(300);
    const appCommand = await ev(measure, commandParts, props);
    await shot(`app-${theme}-composer-command`);
    await ev(optionsIn);
    await wait(300);
    const appOptions = await ev(measure, optionParts, props);
    await shot(`app-${theme}-composer-options`);

    // The board: it starts on the Working tree row of its first repository; one hunk is staged so the list has an entry.
    await open(resolve("design/evolgit-desktop/01-workbench.html"), `?theme=${theme}`);
    await wait(500);
    const boardColumn = await ev(measure, columnParts, props);
    const boardBox = await ev(rectOf, "#repository-history");
    await shot(`board-${theme}-full`);
    await shot(`board-${theme}-commits`, boardBox);
    await ev(() => document.querySelector("#stage-0").click());
    await wait(700);
    await ev(() => document.querySelector("#commit-open").click());
    await wait(300);
    await ev(draftIn);
    await wait(150);
    const boardComposer = await ev(measure, composerParts, props);
    await shot(`board-${theme}-composer`);
    await ev(() => { document.querySelector("#commit-command-details summary").click(); });
    await wait(300);
    const boardCommand = await ev(measure, commandParts, props);
    await shot(`board-${theme}-composer-command`);
    await ev(optionsIn);
    await wait(300);
    const boardOptions = await ev(measure, optionParts, props);
    await shot(`board-${theme}-composer-options`);

    // The hook states: the app on its own mock path, the board through its demo event; the same draft and the same clicks.
    const hooks = [];
    for (const state of hookStates) {
      await open(resolve("ui/dist-mock/index.html"), `?theme=${theme}`);
      await ev((path) => { document.querySelector("#repo-path").value = path; document.querySelector(".path-form").requestSubmit(); }, state.path);
      for (let i = 0; i < 80 && !(await ev(() => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden)); i++) await wait(50);
      await ev(() => document.querySelector("#commit-open").click());
      await wait(300);
      await ev(draftIn);
      await ev(() => document.querySelector("#commit-submit").click());
      for (let i = 0; i < 80 && !(await ev(state.ready)); i++) await wait(50);
      if (state.then === "question") { await wait(700); await ev(() => document.querySelector("#commit-hook-skip").click()); await wait(200); }
      await wait(200);
      const appHooks = await ev(measure, hookParts, props);
      await shot(`app-${theme}-composer-hooks-${state.name}`);

      await open(resolve("design/evolgit-desktop/01-workbench.html"), `?theme=${theme}`);
      await wait(500);
      await ev(() => document.querySelector("#stage-0").click());
      await wait(700);
      await demoEvent(ev, state.demo);
      await ev(() => document.querySelector("#commit-open").click());
      await wait(300);
      await ev(draftIn);
      await ev(() => document.querySelector("#commit-submit").click());
      await wait(state.waitMs);
      if (state.then === "question") { await wait(700); await ev(() => document.querySelector("#commit-hook-skip").click()); await wait(200); }
      const boardHooks = await ev(measure, hookParts, props);
      await shot(`board-${theme}-composer-hooks-${state.name}`);
      hooks.push(...report(`Composer, hooks ${state.name}`, appHooks, boardHooks));
    }

    // The Settings group: same state in both (Always for Show hook output, the sign-off switch on).
    await open(resolve("ui/dist-mock/index.html"), `?theme=${theme}`);
    await ev(() => document.querySelector("#settings-link").click());
    await wait(300);
    await ev(() => document.querySelector('#settings .category-rail [aria-controls="git"]').click());
    await wait(300);
    await ev(() => { document.querySelector("#signoff-default").click(); const f = document.querySelector("#hook-output"); f.value = "Always"; f.dispatchEvent(new Event("change", { bubbles: true })); });
    await wait(200);
    const appSettings = await ev(measure, settingsParts.map((part) => part.replace("#commit-signoff", "#signoff-default").replace("#signoff-default-label", "#commit-signoff-label").replace("#signoff-default-help", "#commit-signoff-help")), props);
    await shot(`app-${theme}-settings-commits`);
    await open(resolve("design/evolgit-desktop/02-settings.html"), `?theme=${theme}#git`);
    await wait(500);
    await ev(() => { document.querySelector("#commit-signoff").click(); const f = document.querySelector("#hook-output"); f.value = "Always"; f.dispatchEvent(new Event("change", { bubbles: true })); });
    await ev(() => document.querySelector("#commit-settings").scrollIntoView({ block: "start" }));
    await wait(200);
    const boardSettings = await ev(measure, settingsParts, props);
    await shot(`board-${theme}-settings-commits`);
    hooks.push(...report("Settings, Commits group", appSettings, boardSettings));

    const rows = [
      ...hooks,
      ...report("Commits column", appColumn, boardColumn),
      ...report("Composer, Command closed", appComposer, boardComposer),
      ...report("Composer, Command open", appCommand, boardCommand),
      ...report("Composer, Amend on, skip-hooks question and Advanced open", appOptions, boardOptions),
    ];
    writeFileSync(`${out}/compare-${theme}.txt`, rows.join("\n") + "\n");
    console.log(`== ${theme}\n${rows.join("\n")}`);
  }
});
