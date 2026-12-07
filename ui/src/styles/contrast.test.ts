import { expect, it } from "vitest";
import { themes } from "../theme";
import themesCss from "./themes.css?raw";

// Every foreground/background pair used by app.css; text must reach WCAG AA (4.5:1) in all five themes.
const pairs: [fg: string, bg: string][] = [
  ...["bg", "panel", "raised", "selection", "conflict-bg"].map((bg): [string, string] => ["text", bg]),
  ...["bg", "panel", "raised", "selection"].map((bg): [string, string] => ["muted", bg]),
  ...["bg", "panel", "raised", "selection"].map((bg): [string, string] => ["accent", bg]),
  ...["green", "red", "amber"].flatMap((fg) => ["bg", "panel", "selection"].map((bg): [string, string] => [fg, bg])),
  ["amber", "conflict-bg"],
  ["on-accent", "accent"],
];

function tokens(theme: string): Record<string, string> {
  const block = new RegExp(`data-theme="${theme}"\\]\\{([^}]*)\\}`).exec(themesCss)?.[1] ?? "";
  return Object.fromEntries([...block.matchAll(/--([\w-]+):(#[0-9a-f]{6})/g)].map((m) => [m[1] ?? "", m[2] ?? ""]));
}

function luminance(hex: string): number {
  const [r = 0, g = 0, b = 0] = [1, 3, 5].map((i) => {
    const channel = Number.parseInt(hex.slice(i, i + 2), 16) / 255;
    return channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

const ratio = (a: string, b: string) => {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return ((hi ?? 0) + 0.05) / ((lo ?? 0) + 0.05);
};

it.each(themes)("meets 4.5:1 for every used text pair in %s", (theme) => {
  const palette = tokens(theme);
  const failures = pairs.flatMap(([fg, bg]) => {
    const value = ratio(palette[fg] ?? "#000000", palette[bg] ?? "#000000");
    return value >= 4.5 ? [] : [`${fg} on ${bg}: ${value.toFixed(2)}`];
  });
  expect(failures).toEqual([]);
});
