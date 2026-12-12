// Screenshots of every slice 4 (Open, Clone, host key and tabs) state the board draws, the app mock build beside the
// board, same theme, in one pass (design/evolgit-desktop/01-workbench.html): the Open dialog, the Clone dialog idle,
// running and failed, the host-key confirmation in its unknown and changed states, the repository strip when it
// overflows, the empty state and the close confirmation with a draft. It writes <app|board>-<theme>-s4-<state>.png,
// compare-slice4-<theme>.txt and compare-slice4-summary.txt with the parts whose look differs per state.
// Usage, from the repository root: node ui/scripts/slice4-shots.mjs [theme[,theme...]] [outDir]   (`pnpm --dir ui build:mock` first)
import { mkdirSync, writeFileSync } from "node:fs";
import { resolve } from "node:path";
import { inChrome } from "../../tests/design/lib/browser.mjs";
import { boardURL } from "../../tests/design/lib/helpers.mjs";

const themes = (process.argv[2] ?? "evolgit").split(",");
const out = resolve(process.argv[3] ?? "/tmp/evolgit-shots/slice4");
mkdirSync(out, { recursive: true });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));

// The properties that make up the look of a part, read from the live page.
const props = ["display", "gridTemplateColumns", "gridTemplateRows", "gap", "padding", "margin", "minHeight", "maxHeight", "width", "height",
  "borderTopWidth", "borderLeftWidth", "borderBottomWidth", "borderTopColor", "borderLeftColor", "borderBottomColor", "borderRadius",
  "backgroundColor", "color", "fontFamily", "fontSize", "fontWeight", "lineHeight", "textAlign", "alignItems", "justifyContent",
  "overflow", "overflowX", "textOverflow", "whiteSpace", "position", "flexDirection", "flexWrap", "listStyle", "outlineStyle", "boxShadow",
  "cursor", "textDecorationLine", "textUnderlineOffset"];
const measure = (selectors, names) => selectors.map((selector) => {
  const element = document.querySelector(selector);
  if (!element) return [selector, null];
  const style = getComputedStyle(element);
  const box = element.getBoundingClientRect();
  return [selector, {
    ...Object.fromEntries(names.map((name) => [name, style[name]])),
    box: [box.x, box.y, box.width, box.height].map((n) => Math.round(n * 100) / 100).join(","),
  }];
});
const rectOf = (selector) => {
  const { x, y, width, height } = document.querySelector(selector).getBoundingClientRect();
  return { x, y, width, height };
};
const typeField = (selector, value) => {
  const field = document.querySelector(selector);
  field.value = value;
  field.dispatchEvent(new Event("input", { bubbles: true }));
};

// Sizes and positions follow the data on each side (the board's five Recent fixtures against the app's three, the
// board's Demo outcome selector, its own paths and environment names), so they are read as content, not as style.
const content = new Set(["box", "height", "maxHeight", "minHeight", "width", "gridTemplateRows", "gridTemplateColumns", "margin"]);
const report = (label, app, board) => {
  const rows = [`## ${label}`];
  const styled = [];
  for (const [i, [selector, a]] of app.entries()) {
    const b = board[i][1];
    if (!a && !b) { rows.push(`${selector}: absent in both, identical`); continue; }
    if (!a || !b) { rows.push(`${selector}: app=${a ? "present" : "MISSING"} board=${b ? "present" : "MISSING"}`); styled.push(selector); continue; }
    const diffs = Object.keys(a).filter((key) => a[key] !== b[key]).map((key) => ({ key, text: `${key}: app=${a[key]} | board=${b[key]}` }));
    const styles = diffs.filter(({ key }) => !content.has(key));
    if (styles.length) { rows.push(`${selector}:\n    ${styles.map(({ text }) => text).join("\n    ")}`); styled.push(selector); continue; }
    rows.push(`${selector}: identical styles${diffs.length ? " (box differs with the content)" : ""}`);
  }
  return { rows, styled };
};

// The dialog pieces the states below compare; a state adds its own when it has more.
const header = ["#open-repository", "#open-repository .icon", "#open-repository .global-label",
  "#clone-repository", "#clone-repository .icon", "#clone-repository .global-label"];
const openParts = ["#open-repository-dialog", "#open-repository-form", "#open-repository-title",
  "#open-repository-dialog .dialog-head .icon", "#open-repository-dialog .acquire-body", "#recent-repositories-title",
  "#recent-repositories", "#recent-repositories li", "#recent-repositories li button", "#recent-repositories li button .icon",
  "#recent-repositories li strong", "#recent-repositories li .meta", "#recent-repositories li code", "#open-location-title",
  ".acquire-fields", ".acquire-fields label", "#open-environment", "#open-path", "#open-browse", "#open-validation",
  ".acquire-status-item", "#open-repository-dialog .dialog-foot", "#open-cancel", "#open-submit"];
const cloneParts = ["#clone-repository-dialog", "#clone-repository-form", "#clone-repository-title",
  "#clone-repository-dialog .dialog-head .icon", "#clone-repository-dialog .acquire-body", "#clone-fields",
  "#clone-source-title", ".source-tabs", "#clone-url-tab", "#clone-accounts-tab", "#clone-accounts-reason",
  "#clone-url-panel", "#clone-url", "#clone-source-facts", "#clone-source-status", "#clone-destination-title",
  "#clone-fields .acquire-fields", "#clone-environment", "#clone-path", "#clone-browse", "#clone-environment-settings",
  "#clone-validation", "#clone-credentials", "#clone-repository-dialog .dialog-foot", "#clone-cancel", "#clone-submit"];
const operationParts = ["#clone-milestone", "#clone-operation", "#clone-operation-title", "#clone-phase", "#clone-meter",
  "#clone-fill", "#clone-result", ".clone-meter", "#clone-stop"];
const hostKeyParts = ["#clone-host-key-dialog", "#clone-host-key-form", "#clone-host-key-title",
  "#clone-host-key-dialog .dialog-head .icon", "#clone-host-key-dialog .acquire-body", "#clone-host-key-facts-title",
  "#clone-host-key-facts", "#clone-host-key-facts div", "#clone-host-key-facts dt", "#clone-host-key-facts dd",
  "#clone-host-key-write-title", "#clone-host-key-copy", "#clone-host-key-write", "#clone-host-key-status",
  ".dialog-foot", "#clone-host-key-reject", "#clone-host-key-accept"];
const stripParts = ["#repo-strip", "#repo-tabs", "#repo-tabs .repo-tab-item", "#repo-tabs [role=\"tab\"]",
  "#repo-tabs [role=\"tab\"] .icon", "#repo-tabs [role=\"tab\"] strong", "#repo-tabs [role=\"tab\"] .meta",
  "#repo-strip .repo-tab-close"];
const emptyParts = ["#repo-empty", "#repo-empty > .icon", "#repo-empty h1, #repo-empty h2", ".repo-empty .tools",
  "#empty-open", "#empty-clone"];
const closeParts = ["#close-repository-dialog", "#close-repository-form", "#close-repository-title",
  "#close-repository-dialog .dialog-head .icon", "#close-repository-dialog .acquire-body", "#close-repository-copy",
  "#close-repository-disk", "#close-repository-files", "#close-repository-merge", "#close-repository-draft",
  "#close-repository-dialog .dialog-foot", "#close-repository-cancel", "#close-repository-confirm"];

const states = [
  {
    name: "open-dialog", label: "Open dialog, the App's Recent list and an empty Location", clip: "#open-repository-dialog",
    parts: [...header, ...openParts],
    facts: {
      "dialog title": () => document.querySelector("#open-repository-title").textContent,
      "Recent rows": () => document.querySelectorAll("#recent-repositories li").length,
      validation: () => document.querySelector("#open-validation").textContent,
      submit: () => [document.querySelector("#open-submit").textContent, document.querySelector("#open-submit").disabled],
    },
    app: async (side) => { await side.openDialog(); },
    board: async (side) => { await side.openDialog(); },
  },
  {
    name: "clone-idle", label: "Clone dialog, nothing entered", clip: "#clone-repository-dialog",
    parts: [...header, ...cloneParts],
    facts: {
      "dialog title": () => document.querySelector("#clone-repository-title").textContent,
      "source tabs": () => [...document.querySelectorAll("#clone-repository-dialog .source-tabs [role=\"tab\"]")].map((tab) => [tab.textContent, tab.disabled]),
      "source status": () => document.querySelector("#clone-source-status").textContent,
      "accounts reason": () => document.querySelector("#clone-accounts-reason").textContent,
      credentials: () => document.querySelector("#clone-credentials").textContent,
      submit: () => [document.querySelector("#clone-submit").textContent, document.querySelector("#clone-submit").disabled],
    },
    app: async (side) => { await side.openClone(); },
    board: async (side) => { await side.openClone(); },
  },
  {
    name: "clone-progress", label: "Clone dialog, a clone running with Stop", clip: "#clone-repository-dialog",
    parts: [...cloneParts, ...operationParts],
    facts: {
      "operation title": () => document.querySelector("#clone-operation-title").textContent,
      phase: () => document.querySelector("#clone-phase").textContent,
      milestone: () => document.querySelector("#clone-milestone").textContent,
      "fields hidden": () => document.querySelector("#clone-fields").hidden,
      "Stop shown": () => !document.querySelector("#clone-stop").hidden,
    },
    app: async (side) => {
      await side.cloneReady("https://git.example.test/slow/shot-clone.git", "C:\\dev\\shots-clone");
      await side.click("#clone-submit");
      await side.until(() => !document.querySelector("#clone-stop").hidden && document.querySelector("#clone-milestone").textContent !== "");
      await wait(200);
    },
    board: async (side) => {
      await side.cloneReady("https://git.example.test/owner/shot-clone.git", "C:\\src\\shot-clone");
      await side.choose("#clone-outcome", "success");
      await side.click("#clone-submit");
      await side.until(() => !document.querySelector("#clone-stop").hidden && document.querySelector("#clone-phase").textContent !== "");
      await wait(700);
    },
  },
  {
    name: "clone-failure", label: "Clone dialog, a network failure with Try again", clip: "#clone-repository-dialog",
    parts: [...cloneParts, ...operationParts],
    facts: {
      result: () => document.querySelector("#clone-result").textContent,
      submit: () => document.querySelector("#clone-submit").textContent,
      "inputs kept": () => [document.querySelector("#clone-url").value, document.querySelector("#clone-path").value],
    },
    app: async (side) => {
      await side.cloneReady("https://git.example.test/network/shot-clone.git", "C:\\dev\\shots-clone");
      await side.click("#clone-submit");
      await side.until(() => document.querySelector("#clone-submit").textContent === "Try again"
        && document.querySelector("#clone-result").textContent.includes("Network unreachable"));
      await wait(150);
    },
    board: async (side) => {
      await side.cloneReady("https://git.example.test/owner/shot-clone.git", "C:\\src\\shot-clone");
      await side.choose("#clone-outcome", "network");
      await side.click("#clone-submit");
      await side.until(() => document.querySelector("#clone-submit").textContent === "Try again"
        && document.querySelector("#clone-result").textContent.includes("Network unreachable"));
      await wait(150);
    },
  },
  {
    name: "host-key-unknown", label: "Host-key confirmation, a key the environment does not know", clip: "#clone-host-key-dialog",
    parts: [...hostKeyParts],
    facts: {
      title: () => document.querySelector("#clone-host-key-title").textContent,
      facts: () => [...document.querySelectorAll("#clone-host-key-facts div")].map((row) => [...row.children].map((part) => part.textContent)),
      copy: () => document.querySelector("#clone-host-key-copy").textContent,
      "choices shown": () => [...document.querySelectorAll("#clone-host-key-dialog button")]
        .filter((button) => button.getClientRects().length).map((button) => button.textContent),
      result: () => document.querySelector("#clone-result").textContent,
    },
    app: async (side) => { await side.hostKey("hostkey"); },
    board: async (side) => { await side.hostKey("hostkey"); },
  },
  {
    name: "host-key-changed", label: "Host-key confirmation, a changed key that cannot be accepted", clip: "#clone-host-key-dialog",
    parts: [...hostKeyParts],
    facts: {
      title: () => document.querySelector("#clone-host-key-title").textContent,
      facts: () => [...document.querySelectorAll("#clone-host-key-facts div")].map((row) => [...row.children].map((part) => part.textContent)),
      copy: () => document.querySelector("#clone-host-key-copy").textContent,
      "choices shown": () => [...document.querySelectorAll("#clone-host-key-dialog button")]
        .filter((button) => button.getClientRects().length).map((button) => button.textContent),
      result: () => document.querySelector("#clone-result").textContent,
    },
    app: async (side) => { await side.hostKey("changedkey"); },
    board: async (side) => { await side.hostKey("hostkey-changed"); },
  },
  {
    name: "tabs-overflow", label: "Repository strip, one line with horizontal scroll", clip: "#repo-strip", height: 640,
    // Each side at a width its own strip really overflows at: the board's only does below 900 (it has four possible
    // repositories), and 900 is the app's minimum window width (body min-width in ui/src/styles/app.css).
    boardWidth: 700, appWidth: 900,
    parts: [...stripParts],
    facts: {
      viewport: () => [innerWidth, document.documentElement.scrollWidth],
      tabs: () => [...document.querySelectorAll("#repo-tabs [role=\"tab\"]")].map((tab) => tab.querySelector("strong").textContent),
      "one line": () => new Set([...document.querySelectorAll("#repo-tabs .repo-tab-item")]
        .map((item) => Math.round(item.getBoundingClientRect().top))).size,
      "scrolls": () => {
        const list = document.querySelector("#repo-tabs");
        return [list.scrollWidth > list.clientWidth, getComputedStyle(list).flexWrap, getComputedStyle(list).overflowX,
          Math.round(list.scrollLeft), list.scrollWidth, list.clientWidth];
      },
    },
    app: async (side) => {
      for (const path of ["/demo/main", "/demo/clean", "/demo/conflict", "/demo/commit/hook", "/demo/commit/identity",
        "/demo/commit/signing", "/demo/wsl", "C:\\demo\\main"]) await side.openPath(path);
    },
    board: async (side) => {
      for (const name of ["evolcampus-docs", "evolcampus-infra"]) {
        await side.openDialog();
        await side.until((n) => [...document.querySelectorAll("#recent-repositories button")]
          .some((button) => button.querySelector("strong")?.textContent === n), name);
        await side.ev((n) => [...document.querySelectorAll("#recent-repositories button")]
          .find((button) => button.querySelector("strong")?.textContent === n).click(), name);
        await side.until(() => document.querySelector("#open-repository-dialog").open === false);
      }
    },
  },
  {
    name: "empty-state", label: "Empty state, no repository open", clip: "#repo-empty",
    parts: [...emptyParts],
    facts: {
      heading: () => document.querySelector("#repo-empty h1, #repo-empty h2").textContent,
      controls: () => [...document.querySelectorAll("#empty-open, #empty-clone")].map((button) => button.textContent),
      "strip hidden": () => document.querySelector("#repo-strip").hidden,
      "workspace hidden": () => document.querySelector("#repo-workspace").hidden,
    },
    app: async (side) => {
      await side.until(() => document.querySelector("#repo-empty").hidden === false);
    },
    board: async (side) => {
      // The board opens both of its repositories: closing them is the only way to its empty state.
      for (const index of [0, 1]) {
        await side.click(`#repo-close-${index}`);
        await side.until(() => document.querySelector("#close-repository-dialog").open === true);
        await wait(700);
        await side.click("#close-repository-confirm");
        await side.until(() => document.querySelector("#close-repository-dialog").open === false);
      }
      await side.until(() => document.querySelector("#repo-empty").hidden === false);
    },
  },
  {
    name: "close-dialog-draft", label: "Close confirmation of a tab with an unsaved commit message", clip: "#close-repository-dialog",
    parts: [...closeParts],
    facts: {
      title: () => document.querySelector("#close-repository-title").textContent,
      copy: () => [...document.querySelectorAll("#close-repository-copy p")].filter((line) => !line.hidden).map((line) => line.textContent),
      cancel: () => document.querySelector("#close-repository-cancel").textContent,
      confirm: () => document.querySelector("#close-repository-confirm").textContent,
      focused: () => document.activeElement.id,
    },
    app: async (side) => {
      await side.openPath("/demo/main");
      await side.until(() => !document.querySelector("#commit-trigger").hidden);
      await side.click("#commit-open");
      await side.until(() => document.querySelector("#commit-composer").open === true);
      await side.ev(typeField, "#commit-message", "Slice 4 shot draft");
      await side.key("Escape");
      await side.until(() => document.querySelector("#commit-composer").open === false);
      await side.click("#repo-close-0");
      await side.until(() => document.querySelector("#close-repository-dialog").open === true);
    },
    board: async (side) => {
      await side.click("#commit-open");
      await side.until(() => document.querySelector("#commit-composer").open === true);
      await side.ev(typeField, "#commit-message", "Slice 4 shot draft");
      await side.key("Escape");
      await side.until(() => document.querySelector("#commit-composer").open === false);
      await side.click("#repo-close-0");
      await side.until(() => document.querySelector("#close-repository-dialog").open === true);
    },
  },
];

const summary = new Map();
await inChrome(async ({ open, size, ev, call, key }) => {
  const shoot = async (name, clipSelector) => {
    const clip = clipSelector && await ev(rectOf, clipSelector);
    const { data } = await call("Page.captureScreenshot", { format: "png", ...(clip && { clip: { ...clip, scale: 1 } }) });
    writeFileSync(`${out}/${name}.png`, Buffer.from(data, "base64"));
  };
  const sideFor = (app, theme) => {
    const side = {
      app, theme,
      ev, key,
      click: (selector) => ev((s) => document.querySelector(s).click(), selector),
      choose: (selector, value) => ev((s, v) => {
        const field = document.querySelector(s);
        field.value = v;
        field.dispatchEvent(new Event("change", { bubbles: true }));
      }, selector, value),
      // Both dialogs validate while typing; the app's check answers a moment later.
      openDialog: async () => {
        await side.click("#open-repository");
        await until(side, () => document.querySelector("#open-repository-dialog")?.open === true);
        await wait(200);
      },
      openClone: async () => {
        await side.click("#clone-repository");
        await until(side, () => document.querySelector("#clone-repository-dialog")?.open === true);
        await wait(200);
      },
      // A source and a destination both sides accept, each in its own paths.
      cloneReady: async (urlValue, pathValue) => {
        await side.openClone();
        await ev(typeField, "#clone-url", urlValue);
        await until(side, () => document.querySelector("#clone-source-status").textContent.trim() !== "");
        await wait(200);
        await ev(typeField, "#clone-path", pathValue);
        await until(side, () => document.querySelector("#clone-validation").textContent.trim() !== ""
          && document.querySelector("#clone-submit").disabled === false);
        await wait(200);
      },
      // An SSH clone whose host key the destination environment does not know (or knows differently).
      hostKey: async (kind) => {
        const app = side.app;
        const changed = kind === "changedkey" || kind === "hostkey-changed";
        await side.cloneReady(app ? `ssh://git@git.example.test:2222/${changed ? "changedkey" : "hostkey"}/shot-clone.git`
          : "ssh://git@git.example.test:2222/owner/shot-clone.git", app ? "C:\\dev\\shots-clone" : "C:\\src\\shot-clone");
        if (!app) await side.choose("#clone-outcome", changed ? "hostkey-changed" : "hostkey");
        await side.click("#clone-submit");
        await until(side, () => document.querySelector("#clone-host-key-dialog")?.matches(":modal"));
        await wait(200);
      },
      openPath: async (path) => {
        const before = await ev(() => document.querySelectorAll("#repo-tabs [role=\"tab\"]").length);
        // The mock serves a distribution's repository at its Linux root, so /demo/wsl is "repo".
        const name = path === "/demo/wsl" ? "repo" : path.split(/[\\/]+/).filter(Boolean).at(-1);
        await side.openDialog();
        await ev(typeField, "#open-path", path);
        await until(side, () => document.querySelector("#open-validation").textContent.trim() !== ""
          && document.querySelector("#open-submit").disabled === false);
        await side.click("#open-submit");
        await until(side, () => document.querySelector("#open-repository-dialog").open === false);
        await until(side, (n) => document.querySelectorAll("#repo-tabs [role=\"tab\"]").length === n, before + 1);
        // Open stays refused while the tab it just added is still being read (S13): wait for its own announcement.
        await until(side, (n) => document.querySelector("#status")?.textContent.startsWith(`Opened ${n}.`), name);
      },
      until: (predicate, ...args) => until(side, predicate, ...args),
    };
    return side;
  };
  const until = async (side, predicate, ...args) => {
    for (let i = 0; i < 200; i++) {
      if (await ev(predicate, ...args)) return true;
      await wait(50);
    }
    throw new Error(`timed out waiting for ${predicate}`);
  };

  for (const theme of themes) {
    const lines = [];
    for (const state of states) {
      const run = async (app) => {
        const appWidth = state.appWidth ?? 1440;
        await size(app ? appWidth : state.boardWidth ?? appWidth, state.height ?? 900);
        if (app) {
          await open(resolve("ui/dist-mock/index.html"), `?theme=${theme}`);
          await until(sideFor(true, theme), () => document.querySelector("#open-repository") !== null);
        } else {
          await open(boardURL("01-workbench.html"), `?theme=${theme}`);
          await wait(500);
        }
        const side = sideFor(app, theme);
        await (app ? state.app : state.board)(side);
        await wait(150);
        const measured = await ev(measure, state.parts, props);
        const facts = {};
        for (const [label, read] of Object.entries(state.facts)) {
          try { facts[label] = await ev(read); } catch (error) { facts[label] = `ERROR: ${error.message}`; }
        }
        await shoot(`${app ? "app" : "board"}-${theme}-s4-${state.name}`, state.clip);
        return { measured, facts };
      };
      const appSide = await run(true);
      const boardSide = await run(false);
      const { rows, styled } = report(state.label, appSide.measured, boardSide.measured);
      // The content each side holds for the same state, so a visual difference can be told from a data difference.
      rows.push("facts:");
      for (const label of Object.keys(state.facts)) {
        rows.push(`  ${label}: app=${JSON.stringify(appSide.facts[label])} | board=${JSON.stringify(boardSide.facts[label])}`);
      }
      lines.push(...rows);
      const perTheme = summary.get(state.name) ?? new Map();
      perTheme.set(theme, styled);
      summary.set(state.name, perTheme);
    }
    writeFileSync(`${out}/compare-slice4-${theme}.txt`, `${lines.join("\n")}\n`);
    console.log(`== ${theme}: ${states.length} states, ${lines.filter((row) => !row.startsWith("##") && !row.startsWith("facts:")).length} parts compared, ${lines.filter((row) => row.includes("\n")).length} with style differences`);
  }
});

const report2 = ["Parts whose computed style or box differs from the board, per state; 'same in all themes' says every theme differs in the same parts.", ""];
for (const [key, perTheme] of summary) {
  const sets = [...perTheme.values()].map((parts) => JSON.stringify(parts));
  const same = sets.every((set) => set === sets[0]);
  const parts = [...perTheme.values()][0] ?? [];
  report2.push(`${key}: ${parts.length} parts differ${same ? " (same in all themes)" : " (DIFFERENT ACROSS THEMES: " + [...perTheme].map(([t, p]) => `${t}=${p.length}`).join(" ") + ")"}${parts.length ? "\n    " + parts.join("\n    ") : ""}`);
}
writeFileSync(`${out}/compare-slice4-summary.txt`, `${report2.join("\n")}\n`);
console.log(report2.join("\n"));
