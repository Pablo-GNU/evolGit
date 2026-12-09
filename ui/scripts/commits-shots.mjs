// Screenshots and computed-style comparison of the Commits column: the app mock build against the Workbench board, same theme.
// Usage, from the repository root: node ui/scripts/commits-shots.mjs [theme] [outDir]   (`pnpm --dir ui build:mock` first)
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";

const theme = process.argv[2] ?? "evolgit";
const out = resolve(process.argv[3] ?? "/tmp/evolgit-shots");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// The properties that make up the look of each part, read from the live page.
const props = ["display", "gridTemplateColumns", "gap", "padding", "margin", "minHeight", "width", "height", "borderTopWidth", "borderLeftWidth",
  "borderBottomWidth", "borderTopColor", "borderLeftColor", "borderBottomColor", "borderRadius", "backgroundColor", "color",
  "fontFamily", "fontSize", "fontWeight", "lineHeight", "textAlign", "alignItems", "justifyContent", "overflow", "textOverflow", "whiteSpace", "position"];
const parts = ["#repository-history", ".pane-label", "#history-heading", "#revisions > li", "#revision-0", ".revision-content", ".revision-title",
  ".revision-meta", ".graph", ".dot", "#commit-trigger", "#commit-staged", "#commit-staged .icon", "#commit-draft", "#commit-open"];
const measure = (selectors, names) => selectors.map((selector) => {
  const el = document.querySelector(selector);
  if (!el) return [selector, null];
  const style = getComputedStyle(el);
  const box = el.getBoundingClientRect();
  return [selector, { ...Object.fromEntries(names.map((n) => [n, style[n]])), box: [box.x, box.y, box.width, box.height].map((n) => Math.round(n * 100) / 100).join(",") }];
});

const shot = async (call, name, clip) => {
  const { data } = await call("Page.captureScreenshot", { format: "png", ...(clip && { clip: { ...clip, scale: 1 } }) });
  writeFileSync(`${out}/${name}.png`, Buffer.from(data, "base64"));
};

await inChrome(async ({ open, size, ev, call }) => {
  await size(1440, 900);
  await open(resolve("ui/dist-mock/index.html"), `?theme=${theme}`);
  await ev(() => { document.querySelector("#repo-path").value = "/demo/main"; document.querySelector(".path-form").requestSubmit(); });
  for (let i = 0; i < 80 && !(await ev(() => document.querySelector("#commit-trigger") && !document.querySelector("#commit-trigger").hidden)); i++) await wait(50);
  await wait(200);
  const app = await ev(measure, parts, props);
  const appBox = await ev(() => { const r = document.querySelector("#repository-history").getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; });
  await shot(call, `app-${theme}-full`);
  await shot(call, `app-${theme}-commits`, appBox);

  await open(resolve("design/evolgit-desktop/01-workbench.html"), `?theme=${theme}`);
  await wait(500);
  // The board starts on the Working tree row of its first repository with the trigger shown.
  const board = await ev(measure, parts, props);
  const boardBox = await ev(() => { const r = document.querySelector("#repository-history").getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }; });
  await shot(call, `board-${theme}-full`);
  await shot(call, `board-${theme}-commits`, boardBox);

  const rows = [];
  for (const [i, [selector, a]] of app.entries()) {
    const b = board[i][1];
    if (!a || !b) { rows.push(`${selector}: app=${a ? "present" : "MISSING"} board=${b ? "present" : "MISSING"}`); continue; }
    const diffs = Object.keys(a).filter((k) => a[k] !== b[k]).map((k) => `${k}: app=${a[k]} | board=${b[k]}`);
    rows.push(`${selector}: ${diffs.length ? "\n    " + diffs.join("\n    ") : "identical"}`);
  }
  writeFileSync(`${out}/compare-${theme}.txt`, rows.join("\n") + "\n");
  console.log(rows.join("\n"));
});
