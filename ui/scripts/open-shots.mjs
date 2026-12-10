// Screenshots and computed-style comparison of the Open repository dialog in the app mock build against the board,
// same theme, for the states both have: nothing entered, a ready path, a folder that is not a repository and a
// distribution that is not enabled (design/evolgit-desktop/01-workbench.html #open-repository-dialog).
// It writes <app|board>-<theme>-open-<state>.png and compare-<theme>.txt, and compare-summary.txt with the parts that
// differ per state and whether the same parts differ in every theme.
// Usage, from the repository root: node ui/scripts/open-shots.mjs [theme[,theme...]] [outDir]   (`pnpm --dir ui build:mock` first)
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { boardURL } from "../../tests/design/lib/helpers.mjs";

const themes = (process.argv[2] ?? "latte,evolgit").split(",");
const out = resolve(process.argv[3] ?? "/tmp/evolgit-shots/slice4");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// The properties that make up the look of each part, read from the live page.
const props = ["display", "gridTemplateColumns", "gridTemplateRows", "gap", "padding", "margin", "minHeight", "maxHeight", "width", "height",
  "borderTopWidth", "borderLeftWidth", "borderBottomWidth", "borderTopColor", "borderLeftColor", "borderBottomColor", "borderRadius",
  "backgroundColor", "color", "fontFamily", "fontSize", "fontWeight", "lineHeight", "textAlign", "alignItems", "justifyContent",
  "overflow", "overflowX", "textOverflow", "whiteSpace", "position", "flexDirection", "flexWrap", "listStyle", "outlineStyle", "boxShadow",
  "cursor", "textDecorationLine", "textUnderlineOffset"];
const headerParts = ["#open-repository", "#open-repository .icon", "#open-repository .global-label"];
const dialogParts = ["#open-repository-dialog", "#open-repository-form", "#open-repository-dialog .dialog-head", "#open-repository-title",
  "#open-repository-dialog .dialog-head .icon", "#open-repository-dialog .acquire-body", "#open-repository-dialog .acquire-body section",
  "#recent-repositories-title", "#recent-repositories", "#recent-repositories li", "#recent-repositories li button",
  "#recent-repositories li button .icon", "#recent-repositories li strong", "#recent-repositories li .meta", "#recent-repositories li code",
  "#open-location-title", ".acquire-fields", ".acquire-fields label", "#open-environment", "#open-path", "#open-browse",
  "#open-validation", "#open-repository-dialog .dialog-foot", "#open-cancel", "#open-submit"];
const statusParts = ["#open-validation", ".acquire-status-item", ".acquire-status .icon"];
const linkParts = ["#open-validation .acquire-link", ".acquire-unavailable", ".acquire-unavailable .acquire-link"];
const measure = (selectors, names) => selectors.map((selector) => {
  const el = document.querySelector(selector);
  if (!el) return [selector, null];
  const style = getComputedStyle(el);
  const box = el.getBoundingClientRect();
  return [selector, { ...Object.fromEntries(names.map((n) => [n, style[n]])), box: [box.x, box.y, box.width, box.height].map((n) => Math.round(n * 100) / 100).join(",") }];
});
const rectOf = (selector) => { const r = document.querySelector(selector).getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; };
const typePath = (path) => {
  const field = document.querySelector("#open-path");
  field.value = path;
  field.dispatchEvent(new Event("input", { bubbles: true }));
};

// Sizes and positions follow the data (three pinned Recent rows against the board's five, a longer state word, the
// dialog centring itself), so they are read as content, not as style.
const content = new Set(["box", "height", "maxHeight", "minHeight", "width", "gridTemplateRows", "gridTemplateColumns", "margin"]);
// A part whose styles match but whose box moved or grew differs only because the two sides hold different data
// (three pinned Recent rows against the board's five, a shorter path, another state word): that is not a style
// difference, and it is reported apart so the summary stays readable.
const report = (label, app, board) => {
  const rows = [`## ${label}`];
  const styled = [];
  for (const [i, [selector, a]] of app.entries()) {
    const b = board[i][1];
    if (!a && !b) { rows.push(`${selector}: absent in both, identical`); continue; }
    if (!a || !b) { rows.push(`${selector}: app=${a ? "present" : "MISSING"} board=${b ? "present" : "MISSING"}`); styled.push(selector); continue; }
    const diffs = Object.keys(a).filter((k) => a[k] !== b[k]).map((k) => ({ key: k, text: `${k}: app=${a[k]} | board=${b[k]}` }));
    const styles = diffs.filter(({ key }) => !content.has(key));
    if (styles.length) { rows.push(`${selector}:\n    ${styles.map(({ text }) => text).join("\n    ")}`); styled.push(selector); continue; }
    rows.push(`${selector}: identical styles${diffs.length ? " (box differs with the content)" : ""}`);
  }
  return { rows, styled };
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
  const until = async (predicate, ms = 6000) => {
    for (let i = 0; i < ms / 50; i++) { if (await ev(predicate)) return true; await wait(50); }
    throw new Error(`timed out waiting for ${predicate}`);
  };

  // One flow is written once and run on the app and on the board; `side.app` tells them apart where the two differ.
  // The paths differ (each side has its own repository fixtures) but the state they reach is the same.
  const flows = [
    ["empty", async (side) => {
      await side.openDialog();
      await side.snap("Open dialog, nothing entered", [...headerParts, ...dialogParts], "empty");
    }],
    ["ready", async (side) => {
      await side.openDialog();
      await side.type(side.app ? "/demo/main" : "C:\\src\\evolcampus-docs");
      await side.snap("Open dialog, ready to open", [...dialogParts, ...statusParts], "ready");
    }],
    ["not-repository", async (side) => {
      await side.openDialog();
      await side.type(side.app ? "/demo/errors/agent_failed" : "C:\\src\\notes");
      await side.snap("Open dialog, not a Git repository", [...dialogParts, ...statusParts], "not-repository");
    }],
    ["recent-not-enabled", async (side) => {
      if (side.app) await side.disableDebian();
      await side.openDialog();
      await side.snap("Open dialog, a Recent row of a distribution that is not enabled", [...dialogParts, ...linkParts], "recent-not-enabled");
    }],
    ["not-enabled", async (side) => {
      await side.openDialog();
      await side.type(side.app ? "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\repo" : "\\\\wsl.localhost\\Debian\\home\\example-author\\src\\legacy");
      await side.snap("Open dialog, a distribution that is not enabled", [...dialogParts, ...statusParts, ...linkParts], "not-enabled");
    }],
  ];

  for (const theme of themes) {
    const lines = [];
    for (const [name, flow] of flows) {
      const run = async (app) => {
        const taken = [];
        let loaded = false;
        const side = {
          app, theme,
          snap: async (label, parts, file) => {
            await wait(150);
            taken.push([label, await ev(measure, parts, props)]);
            await shot(`${app ? "app" : "board"}-${theme}-open-${file}`, "#open-repository-dialog");
          },
          // The page is loaded once per state: a flow may change Settings before it opens the dialog.
          async load() {
            if (loaded) return;
            loaded = true;
            if (app) {
              await open(resolve("ui/dist-mock/index.html"), `?theme=${theme}`);
              await until(() => document.querySelector("#open-repository") !== null);
            } else {
              await open(boardURL("01-workbench.html"), `?theme=${theme}`);
              await wait(500);
            }
          },
          async openDialog() {
            await side.load();
            await click("#open-repository");
            await until(() => document.querySelector("#open-repository-dialog")?.open === true);
            await wait(200);
          },
          // The app's Debian is enabled in the mock and the board's is not: turn it off, as the user would in Settings.
          async disableDebian() {
            await side.load();
            await click("#settings-link");
            await until(() => document.querySelector("#settings")?.open === true && document.querySelector("#wsl-list li") !== null);
            await ev(() => document.querySelector('input[data-name="Debian"]').click());
            await until(() => document.querySelector("#wsl-scan-status").textContent.includes("turned off"));
            await ev(() => document.querySelector("#close-settings").click());
            await until(() => document.querySelector("#settings")?.open === false);
          },
          // Both validate while typing; the app's check answers a moment later.
          async type(path) {
            await ev(typePath, path);
            await until(() => document.querySelector("#open-validation").textContent.trim() !== "");
            await wait(200);
          },
        };
        await flow(side);
        return taken;
      };
      const appTaken = await run(true);
      const boardTaken = await run(false);
      for (const [i, [label, measured]] of appTaken.entries()) {
        const { rows, styled } = report(label, measured, boardTaken[i][1]);
        lines.push(...rows);
        const key = `${name} · ${label}`;
        const perTheme = summary.get(key) ?? new Map();
        perTheme.set(theme, styled);
        summary.set(key, perTheme);
      }
    }
    writeFileSync(`${out}/compare-${theme}.txt`, lines.join("\n") + "\n");
    console.log(`== ${theme}: ${lines.filter((row) => !row.startsWith("##")).length} parts compared, ${lines.filter((row) => row.includes("\n")).length} with style differences`);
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
