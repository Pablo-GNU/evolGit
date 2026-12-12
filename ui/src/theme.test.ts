import { expect, it } from "vitest";
import themesCss from "./styles/themes.css?raw";
import { STORAGE_KEY, initTheme, resolveTheme, themes } from "./theme";

it("defaults to the EvolGit theme and accepts only known stored themes", () => {
  expect(themes).toEqual(["evolgit", "latte", "frappe", "macchiato", "mocha"]);
  expect(resolveTheme("", null)).toBe("evolgit");
  expect(resolveTheme("", JSON.stringify({ theme: "mocha" }))).toBe("mocha");
  expect(resolveTheme("", JSON.stringify({ theme: "neon" }))).toBe("evolgit");
  expect(resolveTheme("", "not json")).toBe("evolgit");
  expect(resolveTheme("", "null")).toBe("evolgit");
  expect(resolveTheme("", JSON.stringify({ theme: 3 }))).toBe("evolgit");
});

it("lets a valid ?theme= override the stored preference like the board runtime", () => {
  const stored = JSON.stringify({ theme: "mocha" });
  expect(resolveTheme("?theme=latte", stored)).toBe("latte");
  expect(resolveTheme("?theme=bogus", stored)).toBe("mocha");
});

it("applies data-theme and persists the choice under the board's storage key", () => {
  const data: Record<string, string> = {};
  const storage = { getItem: (name: string) => data[name] ?? null, setItem: (name: string, value: string) => { data[name] = value; } };
  const root = { dataset: {} as Record<string, string> };
  expect(initTheme(root, storage, "?theme=frappe")).toBe("frappe");
  expect(root.dataset.theme).toBe("frappe");
  expect(JSON.parse(data[STORAGE_KEY] ?? "")).toEqual({ theme: "frappe" });
  expect(initTheme(root, storage, "")).toBe("frappe");
});

it("survives unavailable storage", () => {
  const root = { dataset: {} as Record<string, string> };
  const broken = { getItem: () => { throw new Error("denied"); }, setItem: () => { throw new Error("denied"); } };
  expect(initTheme(root, broken, "")).toBe("evolgit");
  expect(initTheme(root, null, "?theme=mocha")).toBe("mocha");
  expect(root.dataset.theme).toBe("mocha");
});

it("ships the five board theme blocks", () => {
  for (const theme of themes) expect(themesCss).toContain(`data-theme="${theme}"`);
});
