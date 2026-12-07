// Minimal port of the Workbench board's theme runtime (design/evolgit-desktop/01-workbench.html).
// Like the board, it ignores prefers-color-scheme; the stored preference or ?theme= decides.
export const themes = ["evolgit", "latte", "frappe", "macchiato", "mocha"] as const;
export type Theme = (typeof themes)[number];
export const STORAGE_KEY = "evolgit-desktop.appearance";

const isTheme = (value: unknown): value is Theme => themes.some((theme) => theme === value);

function storedTheme(raw: string | null): Theme | undefined {
  try {
    const parsed: unknown = JSON.parse(raw || "{}");
    const theme = typeof parsed === "object" && parsed !== null ? (parsed as { theme?: unknown }).theme : undefined;
    return isTheme(theme) ? theme : undefined;
  } catch {
    return undefined;
  }
}

export function resolveTheme(search: string, stored: string | null): Theme {
  const requested = new URLSearchParams(search).get("theme");
  if (isTheme(requested)) return requested;
  return storedTheme(stored) ?? "evolgit";
}

interface ThemeStorage { getItem(name: string): string | null; setItem(name: string, value: string): void }

export function initTheme(root: { dataset: DOMStringMap }, storage: ThemeStorage | null, search: string): Theme {
  let stored: string | null = null;
  try { stored = storage?.getItem(STORAGE_KEY) ?? null; } catch { /* storage unavailable */ }
  const theme = resolveTheme(search, stored);
  root.dataset.theme = theme;
  try { storage?.setItem(STORAGE_KEY, JSON.stringify({ theme })); } catch { /* storage unavailable */ }
  return theme;
}
