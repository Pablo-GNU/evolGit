// The repositories open at once, in the order they were opened, and which one the app shows (S4, D19): every open
// repository is one tab with one session, and opening a repository that already has a tab focuses that tab instead
// of making a second one (D2). The session itself belongs to the caller: this model only guarantees that switching
// hands back the same session it was given, never another tab's (S6, D9).
export interface RepoTab<T> {
  id: string;
  session: T;
}

export interface TabModel<T> {
  // The tabs in the order they were opened.
  list(): readonly RepoTab<T>[];
  active(): RepoTab<T> | undefined;
  // The index of the tab the app shows, -1 when no tab is open.
  index(): number;
  // Adds a tab for a repository it does not have, or focuses the tab it already has and keeps that tab's session.
  open(id: string, session: () => T): RepoTab<T>;
  focus(index: number): RepoTab<T> | undefined;
  // The next tab in the given direction, wrapping at either end (Alt+PageUp/Alt+PageDown and the arrows).
  cycle(step: number): RepoTab<T> | undefined;
  // Removes one tab and selects the next one, else the previous one, else nothing.
  close(index: number): RepoTab<T> | undefined;
}

export function createTabModel<T>(): TabModel<T> {
  const tabs: RepoTab<T>[] = [];
  let active = -1;
  const select = (index: number): void => { active = index; };
  return {
    list: () => tabs,
    active: () => tabs[active],
    index: () => active,
    open(id, session) {
      const found = tabs.findIndex((tab) => tab.id === id);
      if (found >= 0) {
        select(found);
        return tabs[found]!;
      }
      const created = { id, session: session() };
      tabs.push(created);
      select(tabs.length - 1);
      return created;
    },
    focus(index) {
      if (index < 0 || index >= tabs.length) return undefined;
      select(index);
      return tabs[index];
    },
    cycle(step) {
      if (tabs.length === 0) return undefined;
      select((active + step + tabs.length) % tabs.length);
      return tabs[active];
    },
    close(index) {
      if (index < 0 || index >= tabs.length) return undefined;
      tabs.splice(index, 1);
      if (tabs.length === 0) {
        select(-1);
        return undefined;
      }
      select(Math.min(index, tabs.length - 1));
      return tabs[active];
    },
  };
}

// The keys inside the tab strip, as the board's #repo-tabs handles them: the arrows move one tab and wrap, Home and
// End go to the first and the last tab (D8, D19); undefined means the key is not the strip's.
export function tabNavigation(key: string, current: number, count: number): number | undefined {
  if (count <= 0) return undefined;
  switch (key) {
    case "ArrowRight": return (Math.max(current, 0) + 1) % count;
    case "ArrowLeft": return (Math.max(current, 0) - 1 + count) % count;
    case "Home": return 0;
    case "End": return count - 1;
    default: return undefined;
  }
}
