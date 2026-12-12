import { expect, it } from "vitest";
import { listNavigation } from "./navigation";

it("moves with ArrowUp/ArrowDown and clamps at the ends (no wrap)", () => {
  expect(listNavigation("ArrowDown", 1, 4)).toBe(2);
  expect(listNavigation("ArrowUp", 1, 4)).toBe(0);
  expect(listNavigation("ArrowDown", 3, 4)).toBe(3);
  expect(listNavigation("ArrowUp", 0, 4)).toBe(0);
});

it("jumps with Home and End", () => {
  expect(listNavigation("Home", 2, 4)).toBe(0);
  expect(listNavigation("End", 0, 4)).toBe(3);
});

it("enters the list from no current item and ignores other keys and empty lists", () => {
  expect(listNavigation("ArrowDown", -1, 3)).toBe(0);
  expect(listNavigation("ArrowUp", -1, 3)).toBe(0);
  expect(listNavigation("a", 0, 3)).toBeUndefined();
  expect(listNavigation("Enter", 0, 3)).toBeUndefined();
  expect(listNavigation("ArrowDown", -1, 0)).toBeUndefined();
});
