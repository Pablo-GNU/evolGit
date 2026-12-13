import { h } from "../dom";
import { splitRows, type Layout, type PatchRow } from "../view/working-tree";

const gutter = (value?: number) => h("span", { class: "gutter", "aria-hidden": "true" }, value?.toString());
const cells = ({ kind, text }: PatchRow) => [
  h("span", { class: "mark-sign" },
    h("span", { "aria-hidden": "true" }, kind === "-" ? "−" : kind === "+" ? "+" : ""),
    (kind === "+" || kind === "-") && h("span", { class: "sr-only" }, kind === "+" ? "Added: " : "Removed: ")),
  h("code", { class: "line-code" }, text),
];
const columns = (...names: string[]) => names.map((name) => h("span", {}, name));

// The board's Unified/Split keys and patch rows. Wrap lines in the shared inspector, not a nested scroller.
export function diffKey(layout: Layout) {
  return layout === "unified" ? h("div", { class: "diff-key unified" }, ...columns("Old", "New", "", "Patch")) :
    h("div", { class: "diff-key split-row" }, h("span", { class: "side" }, ...columns("Old", "", "Before")),
      h("span", { class: "side" }, ...columns("New", "", "After")));
}

export function diffRows(layout: Layout, rows: PatchRow[]) {
  const list = h("div", { class: "diff-rows" });
  if (layout === "unified") {
    for (const row of rows) list.append(h("div", { class: "patch-row unified", "data-kind": row.kind }, gutter(row.old), gutter(row.next), ...cells(row)));
  } else {
    const side = (row: PatchRow | undefined, column: "old" | "next") => row
      ? h("div", { class: "side", "data-kind": row.kind }, gutter(row[column]), ...cells(row))
      : h("div", { class: "side missing", "aria-hidden": "true" });
    for (const [before, after] of splitRows(rows)) list.append(h("div", { class: "patch-row split-row" }, side(before, "old"), side(after, "next")));
  }
  return list;
}
