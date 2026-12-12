import { expect, it } from "vitest";
import { createTabModel, tabNavigation } from "./tabs";

it("appends a tab for each repository and focuses the one just opened", () => {
  const tabs = createTabModel<string>();
  expect(tabs.list()).toEqual([]);
  expect(tabs.active()).toBeUndefined();
  expect(tabs.index()).toBe(-1);
  tabs.open("r1", () => "one");
  tabs.open("r2", () => "two");
  expect(tabs.list()).toEqual([{ id: "r1", session: "one" }, { id: "r2", session: "two" }]);
  expect(tabs.active()).toEqual({ id: "r2", session: "two" });
  expect(tabs.index()).toBe(1);
});

it("focuses the tab a repository already has and keeps its session (D2, S6, D9)", () => {
  const tabs = createTabModel<{ selected?: string; status?: string }>();
  const first = tabs.open("r1", () => ({ selected: "/one", status: "changes" }));
  tabs.open("r2", () => ({ selected: "/two" }));
  first.session.selected = "/one-worktree";
  const opened = tabs.open("r1", () => { throw new Error("an open repository keeps the session it has"); });
  expect(opened).toBe(first);
  expect(tabs.index()).toBe(0);
  expect(opened.session.selected).toBe("/one-worktree");
  expect(opened.session.status).toBe("changes");
  expect(tabs.list()).toHaveLength(2);
});

it("focuses a tab by index and hands back exactly that tab's session", () => {
  const tabs = createTabModel<{ selected?: string; status?: string }>();
  const one = tabs.open("r1", () => ({ selected: "/one", status: "changes" }));
  const two = tabs.open("r2", () => ({ selected: "/two" }));
  expect(tabs.focus(0)).toBe(one);
  expect(tabs.active()?.session).toBe(one.session);
  expect(tabs.focus(-1)).toBeUndefined();
  expect(tabs.focus(2)).toBeUndefined();
  expect(tabs.index()).toBe(0);
  expect(tabs.focus(1)).toBe(two);
  expect(tabs.active()?.session).toBe(two.session);
});

it("cycles through the tabs and wraps in both directions (Alt+PageUp/Alt+PageDown)", () => {
  const tabs = createTabModel<string>();
  tabs.open("r1", () => "one");
  tabs.open("r2", () => "two");
  tabs.open("r3", () => "three");
  expect(tabs.active()?.id).toBe("r3");
  expect(tabs.cycle(1)?.id).toBe("r1");
  expect(tabs.cycle(-1)?.id).toBe("r3");
  expect(tabs.cycle(-1)?.id).toBe("r2");
  expect(createTabModel<string>().cycle(1)).toBeUndefined();
  expect(createTabModel<string>().cycle(-1)).toBeUndefined();
});

it("closes a tab and selects the next one, else the previous one, else nothing", () => {
  const tabs = createTabModel<string>();
  tabs.open("r1", () => "one");
  tabs.open("r2", () => "two");
  tabs.open("r3", () => "three");
  // The last tab has no next one: the previous one is selected.
  expect(tabs.close(2)?.id).toBe("r2");
  // A tab with a next one selects it.
  expect(tabs.close(0)?.id).toBe("r2");
  expect(tabs.list().map((tab) => tab.id)).toEqual(["r2"]);
  expect(tabs.index()).toBe(0);
  // Closing the last open tab leaves no tab and no session to show.
  expect(tabs.close(0)).toBeUndefined();
  expect(tabs.list()).toEqual([]);
  expect(tabs.active()).toBeUndefined();
  expect(tabs.close(0)).toBeUndefined();
});

it("moves between tabs with ArrowLeft/ArrowRight wrapping and Home/End (D8, D19)", () => {
  expect(tabNavigation("ArrowRight", 0, 3)).toBe(1);
  expect(tabNavigation("ArrowRight", 2, 3)).toBe(0);
  expect(tabNavigation("ArrowLeft", 0, 3)).toBe(2);
  expect(tabNavigation("ArrowLeft", 2, 3)).toBe(1);
  expect(tabNavigation("Home", 2, 3)).toBe(0);
  expect(tabNavigation("End", 0, 3)).toBe(2);
  expect(tabNavigation("ArrowDown", 0, 3)).toBeUndefined();
  expect(tabNavigation("Enter", 0, 3)).toBeUndefined();
  expect(tabNavigation("Delete", 0, 3)).toBeUndefined();
  expect(tabNavigation("ArrowRight", 0, 0)).toBeUndefined();
});
