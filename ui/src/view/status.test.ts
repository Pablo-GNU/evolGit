import { expect, it } from "vitest";
import status from "../../../src-tauri/tests/fixtures/ipc/status.json";
import { parseWorktreeStatusDto } from "../ipc/guards";
import { conflictKinds, type WorktreeStatusDto } from "../ipc/types";
import { PAGE_SIZE, changeSummary, conflictsFirst, statusSections, windowRows } from "./status";

const dto = parseWorktreeStatusDto(status);
const path = (display: string) => ({ display, raw: btoa(display) });
const clean: WorktreeStatusDto = {
  ...dto, groups: { staged: [], unstaged: [], untracked: [], conflicted: [] },
};

it("orders Staged, Unstaged, Untracked, Conflicted with counts and text labels", () => {
  const sections = statusSections(dto);
  expect(sections.map((section) => [section.id, section.title, section.count])).toEqual([
    ["staged", "Staged changes", 1],
    ["unstaged", "Unstaged changes", 1],
    ["untracked", "Untracked files", 1],
    ["conflicted", "Conflicts", 1],
  ]);
  expect(sections[0]?.rows[0]).toMatchObject({
    letter: "R", label: "Renamed", path: "renamed file.txt", originalPath: "rename me.txt",
    text: "rename me.txt → renamed file.txt",
  });
  expect(sections[1]?.rows[0]).toMatchObject({ letter: "M", label: "Modified", text: "renamed file.txt" });
  expect(sections[2]?.rows[0]).toMatchObject({ letter: "?", label: "Untracked", text: "new file.txt" });
  expect(sections[3]?.rows[0]).toMatchObject({ letter: "U", label: "Both modified", text: "tracked.txt" });
  expect(sections[1]?.rows[0]).not.toHaveProperty("originalPath");
});

it("keeps raw path keys for IPC and decodes every change kind to a word", () => {
  const kinds = ["unmodified", "modified", "typeChanged", "added", "deleted", "renamed", "copied", "updatedUnmerged"] as const;
  const staged = kinds.map((kind) => ({ path: path(kind), kind }));
  const rows = statusSections({ ...clean, groups: { ...clean.groups, staged } })[0]?.rows ?? [];
  expect(rows.map((row) => [row.letter, row.label])).toEqual([
    ["·", "Unmodified"], ["M", "Modified"], ["T", "Type changed"], ["A", "Added"],
    ["D", "Deleted"], ["R", "Renamed"], ["C", "Copied"], ["U", "Unmerged"],
  ]);
  expect(rows[0]?.key).toBe(btoa("unmodified"));
});

it("decodes every conflict kind as words", () => {
  const conflicted = conflictKinds.map((kind) => ({ path: path(kind), kind }));
  const rows = statusSections({ ...clean, groups: { ...clean.groups, conflicted } })[0]?.rows ?? [];
  expect(rows.map((row) => row.label)).toEqual([
    "Both deleted", "Added by us", "Deleted by them", "Added by them", "Deleted by us", "Added by both", "Both modified",
  ]);
  expect(new Set(rows.map((row) => row.letter))).toEqual(new Set(["U"]));
});

it("omits empty sections and summarises a clean tree as No changes", () => {
  expect(statusSections(clean)).toEqual([]);
  expect(changeSummary(clean)).toBe("No changes");
  const only = { ...clean, groups: { ...clean.groups, untracked: [path("a")] } };
  expect(statusSections(only).map((section) => section.id)).toEqual(["untracked"]);
  expect(changeSummary(only)).toBe("1 changed file");
});

it("counts a file changed in several groups once", () => {
  expect(changeSummary(dto)).toBe("3 changed files");
});

it("shows conflicts first without reordering the rest", () => {
  expect(conflictsFirst(statusSections(dto)).map((section) => section.id))
    .toEqual(["conflicted", "staged", "unstaged", "untracked"]);
  expect(conflictsFirst(statusSections(clean))).toEqual([]);
});

it("windows long lists by count with Show N more paging", () => {
  const rows = Array.from({ length: 1_200 }, (_, index) => index);
  expect(PAGE_SIZE).toBe(500);
  const first = windowRows(rows, PAGE_SIZE);
  expect(first.rows).toHaveLength(500);
  expect(first).toMatchObject({ hidden: 700, nextLimit: 1_000, moreLabel: "Show 500 more", moreDescription: "700 more rows hidden" });
  const last = windowRows(rows, first.nextLimit);
  expect(last.rows).toHaveLength(1_000);
  expect(last).toMatchObject({ hidden: 200, moreLabel: "Show 200 more", nextLimit: 1_500 });
  const done = windowRows(rows, 1_500);
  expect(done.rows).toHaveLength(1_200);
  expect(done.hidden).toBe(0);
  expect(done.moreLabel).toBeUndefined();
  expect(windowRows([1], 500).moreLabel).toBeUndefined();
});
