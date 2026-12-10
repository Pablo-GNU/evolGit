// Screenshots and computed-style comparison of the Clone repository dialog in the app mock build against the board,
// same theme, for the states both have: nothing entered, a URL it can read, an unencrypted HTTP source, a URL it
// cannot read, a destination that already holds a repository, a distribution that is not enabled, a clone running
// with Stop, and a failure with Try again (design/evolgit-desktop/01-workbench.html #clone-repository-dialog).
// It writes <app|board>-<theme>-clone-<state>.png and compare-<theme>.txt, and compare-summary.txt with the parts that
// differ per state and whether the same parts differ in every theme.
// Usage, from the repository root: node ui/scripts/clone-shots.mjs [theme[,theme...]] [outDir]   (`pnpm --dir ui build:mock` first)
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
const headerParts = ["#clone-repository", "#clone-repository .icon", "#clone-repository .global-label"];
const dialogParts = ["#clone-repository-dialog", "#clone-repository-form", "#clone-repository-dialog .dialog-head", "#clone-repository-title",
  "#clone-repository-dialog .dialog-head .icon", "#clone-repository-dialog .acquire-body", "#clone-fields", "#clone-fields section",
  "#clone-source-title", ".source-tabs", "#clone-url-tab", "#clone-accounts-tab", "#clone-accounts-reason",
  "#clone-accounts-reason .acquire-link", "#clone-url-panel", "#clone-url-panel label", "#clone-url", "#clone-source-description",
  "#clone-source-facts", "#clone-source-facts div", "#clone-source-facts dt", "#clone-source-facts dd", "#clone-source-status",
  "#clone-destination-title", "#clone-fields .acquire-fields", "#clone-fields .acquire-fields label", "#clone-environment",
  "#clone-path", "#clone-browse", "#clone-environment-settings", "#clone-validation", "#clone-credentials",
  "#clone-repository-dialog .dialog-foot", "#clone-cancel", "#clone-submit"];
const statusParts = ["#clone-source-status", "#clone-validation", ".acquire-status-item", ".acquire-status .icon"];
const progressParts = ["#clone-milestone", "#clone-operation", "#clone-operation-title", "#clone-phase", "#clone-meter", "#clone-fill",
  "#clone-result", "#clone-stop"];
const measure = (selectors, names) => selectors.map((selector) => {
  const el = document.querySelector(selector);
  if (!el) return [selector, null];
  const style = getComputedStyle(el);
  const box = el.getBoundingClientRect();
  return [selector, { ...Object.fromEntries(names.map((n) => [n, style[n]])), box: [box.x, box.y, box.width, box.height].map((n) => Math.round(n * 100) / 100).join(",") }];
});
const rectOf = (selector) => { const r = document.querySelector(selector).getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; };
const typeField = (selector, value) => {
  const field = document.querySelector(selector);
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true }));
};

// Sizes and positions follow the data (a longer destination, the board's Demo outcome selector, a distribution's own
// name), so they are read as content, not as style.
const content = new Set(["box", "height", "maxHeight", "minHeight", "width", "gridTemplateRows", "gridTemplateColumns", "margin"]);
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
  const until = async (predicate, ms = 8000, ...args) => {
    for (let i = 0; i < ms / 50; i++) { if (await ev(predicate, ...args)) return true; await wait(50); }
    throw new Error(`timed out waiting for ${predicate}`);
  };
  const choose = (selector, value) => ev((s, v) => {
    const field = document.querySelector(s);
    field.value = v;
    field.dispatchEvent(new Event("change", { bubbles: true }));
  }, selector, value);

  // One flow is written once and run on the app and on the board; `side.app` tells them apart where the two differ.
  // The two sides hold their own paths and their own URL fixtures, but they reach the same state.
  const flows = [
    ["empty", async (side) => {
      await side.openDialog();
      await side.snap("Clone dialog, nothing entered", [...headerParts, ...dialogParts], "empty");
    }],
    ["source", async (side) => {
      await side.openDialog();
      await side.type("#clone-url", "https://git.example.test/owner/sample.git");
      await side.type("#clone-path", side.app ? "C:\\dev\\clone-target" : "C:\\src\\t19-clone-target");
      await side.snap("Clone dialog, a URL it reads and a destination it can use", [...dialogParts, ...statusParts], "source");
    }],
    ["http", async (side) => {
      await side.openDialog();
      await side.type("#clone-url", "http://git.example.test/owner/sample.git");
      await side.type("#clone-path", side.app ? "C:\\dev\\clone-target" : "C:\\src\\t19-clone-target");
      await side.snap("Clone dialog, an unencrypted HTTP source", [...dialogParts, ...statusParts], "http");
    }],
    ["invalid-source", async (side) => {
      await side.openDialog();
      await side.type("#clone-url", "not a repository URL");
      await side.snap("Clone dialog, a URL it cannot read", [...dialogParts, ...statusParts], "invalid-source");
    }],
    ["destination-refused", async (side) => {
      // The board refuses a path that already holds something (its notes folder is a plain one) with the sentence the
      // app uses for a destination that is a repository: the state both sides reach is the same refusal.
      await side.openDialog();
      await side.type("#clone-url", "https://git.example.test/owner/sample.git");
      await side.type("#clone-path", side.app ? "C:\\demo\\main" : "C:\\src\\notes");
      await side.snap("Clone dialog, a destination that is already in use", [...dialogParts, ...statusParts], "destination-refused");
    }],
    ["not-enabled", async (side) => {
      await side.openDialog();
      await side.type("#clone-url", "https://git.example.test/owner/sample.git");
      await side.type("#clone-path", side.app ? "\\\\wsl.localhost\\Ubuntu-24.04\\home\\u\\sample" : "\\\\wsl.localhost\\Debian\\home\\example-author\\src\\sample");
      await side.snap("Clone dialog, a distribution that is not enabled", [...dialogParts, ...statusParts, "#clone-environment-settings"],
        "not-enabled");
    }],
    ["progress", async (side) => {
      await side.openDialog();
      await side.type("#clone-url", side.app ? "https://git.example.test/slow/sample.git" : "https://git.example.test/owner/sample.git");
      await side.type("#clone-path", side.app ? "/demo/shot-clone" : "C:\\src\\t19-clone-target");
      if (!side.app) await choose("#clone-outcome", "success");
      await side.submit();
      await side.running();
      await side.snap("Clone dialog, cloning with Stop", [...dialogParts, ...statusParts, ...progressParts], "progress");
    }],
    ["failed", async (side) => {
      await side.openDialog();
      await side.type("#clone-url", side.app ? "https://git.example.test/auth/sample.git" : "https://git.example.test/owner/sample.git");
      await side.type("#clone-path", side.app ? "/demo/shot-clone" : "C:\\src\\t19-clone-target");
      if (!side.app) await choose("#clone-outcome", "auth");
      await side.submit();
      await side.failed();
      await side.snap("Clone dialog, a failed clone with Try again", [...dialogParts, ...statusParts, ...progressParts], "failed");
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
            await shot(`${app ? "app" : "board"}-${theme}-clone-${file}`, "#clone-repository-dialog");
          },
          async load() {
            if (loaded) return;
            loaded = true;
            if (app) {
              await open(resolve("ui/dist-mock/index.html"), `?theme=${theme}`);
              await until(() => document.querySelector("#clone-repository") !== null);
            } else {
              await open(boardURL("01-workbench.html"), `?theme=${theme}`);
              await wait(500);
            }
          },
          async openDialog() {
            await side.load();
            await click("#clone-repository");
            await until(() => document.querySelector("#clone-repository-dialog")?.open === true);
            await wait(200);
          },
          // Both sides validate while typing; the app's check answers a moment later.
          async type(selector, value) {
            await ev(typeField, selector, value);
            await until(() => document.querySelector("#clone-validation").textContent.trim() !== "");
            await wait(250);
          },
          async submit() {
            await click("#clone-submit");
          },
          // The board steps its demo clone every 500 ms; the app's mock reports Git's phases as they come.
          async running() {
            await until(() => document.querySelector("#clone-stop").hidden === false
              && document.querySelector("#clone-milestone").textContent !== "");
            await wait(app ? 120 : 600);
          },
          async failed() {
            await until(() => document.querySelector("#clone-result").textContent.trim() !== ""
              && document.querySelector("#clone-submit").textContent === "Try again");
            await wait(150);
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
    writeFileSync(`${out}/compare-clone-${theme}.txt`, lines.join("\n") + "\n");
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
writeFileSync(`${out}/compare-clone-summary.txt`, report2.join("\n") + "\n");
console.log(report2.join("\n"));
