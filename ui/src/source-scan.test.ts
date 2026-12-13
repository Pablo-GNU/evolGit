import { expect, it } from "vitest";
import indexHtml from "../index.html?raw";

// CSP is default-src 'self'; script-src 'self'; style-src 'self': no markup injection, eval or inline styles.
const sources = import.meta.glob(["./**/*.ts", "!./**/*.test.ts"], { query: "?raw", import: "default", eager: true });
const forbidden = [
  /\binnerHTML\b/, /\bouterHTML\b/, /\binsertAdjacentHTML\b/, /\beval\s*\(/, /new\s+Function\b/,
  /setAttribute\(\s*["'`]style["'`]/, /\bdocument\.write\b/, /["'`]style["'`]\s*:/,
];

it("scans the application sources", () => {
  expect(Object.keys(sources).length).toBeGreaterThan(10);
});

it.each(Object.entries(sources))("%s has no CSP-unsafe constructs", (_name, code) => {
  for (const pattern of forbidden) expect(String(code), String(pattern)).not.toMatch(pattern);
});

it("has no UI route to Discard confirmation while recovery is unverified", () => {
  const uiSources = Object.entries(sources).filter(([path]) => !path.startsWith("./ipc/"));
  for (const [path, code] of uiSources) {
    expect(String(code), path).not.toMatch(/\bworktreeDiscard\b|\bworktree_discard\b/);
  }
});

it("index.html has no inline style or script", () => {
  expect(indexHtml).not.toMatch(/\sstyle\s*=/i);
  expect(indexHtml).not.toMatch(/<style\b/i);
  expect(indexHtml).not.toMatch(/<script(?![^>]*\ssrc=)/i);
});

it("renders exactly one level-one heading: the brand in the header", () => {
  const withH1 = Object.entries(sources).filter(([, code]) => /\bh\(\s*["'`]h1["'`]/.test(String(code)));
  expect(withH1.map(([name]) => name)).toEqual(["./components/header.ts"]);
  expect(String(sources["./components/header.ts"])).toMatch(/h\(\s*"h1"\s*,\s*\{\s*class:\s*"brand"\s*\}\s*,\s*"EvolGit"\s*\)/);
});

it("renders the location banners inside a labelled landmark", () => {
  expect(String(sources["./app.ts"])).toMatch(
    /const locations = h\(\s*"section"\s*,\s*\{[^}]*"aria-label":\s*"Notices"[^}]*\}\s*\)/);
});
