import { fill, h } from "../dom";
import type { WorktreeStatusDto } from "../ipc/types";
import { branchSummary } from "../view/branch";
import { workingTreeSummary } from "../view/commits";
import { createWorkingTreePanel, type TreeModel } from "./working-tree";

export type PanelModel =
  | { kind: "empty" }
  | { kind: "message"; title: string; detail?: string }
  | { kind: "status"; status: WorktreeStatusDto };

export function createMainPanel() {
  const tree = createWorkingTreePanel();
  const element = h("div", { class: "main", id: "main", tabindex: "-1", role: "region", "aria-label": "Selected worktree" });
  const header = h("header", { class: "selection-heading" });
  const conflicts = h("p", { class: "callout", hidden: true });
  const inspector = h("section", { id: "repository-inspector", "aria-labelledby": "detail-heading" }, header, conflicts, tree.element);
  let shown: WorktreeStatusDto | undefined;

  function render(model: PanelModel, view?: TreeModel, changedPath?: string) {
    if (model.kind === "empty") {
      fill(element, h("div", { class: "empty" },
        h("h2", {}, "Open a repository to see its worktrees"),
        h("p", { class: "muted" }, "Use Open (Ctrl+O) to choose a repository.")));
    } else if (model.kind === "message") {
      fill(element, h("div", { class: "empty" },
        h("h2", {}, model.title), model.detail && h("p", { class: "muted" }, model.detail)));
    } else if (view) {
      const status = model.status;
      if (shown !== status) {
        shown = status;
        const branch = branchSummary(status.branch);
        fill(header,
          h("div", {}, h("h2", { id: "detail-heading" }, "Working tree"), h("p", { class: "meta", id: "detail-meta" }, "Local changes · Not committed")),
          h("span", { class: "meta summary", id: "file-summary" }, workingTreeSummary(status)),
          h("div", { class: "tree-branch meta" }, h("span", { class: "branch-name" }, branch.headLabel),
            branch.upstreamLabel && h("span", {}, branch.upstreamLabel),
            branch.aheadBehindLabel && h("span", { class: "ahead-behind", title: branch.aheadBehindAccessibleLabel },
              h("span", { "aria-hidden": "true" }, branch.aheadBehindLabel), h("span", { class: "sr-only" }, branch.aheadBehindAccessibleLabel)),
            h("span", { class: "path mono" }, status.worktree.path.display)));
        const count = status.groups.conflicted.length;
        conflicts.hidden = !count;
        if (count) fill(conflicts, h("strong", {}, "Merge conflicts: "),
          `${count} ${count === 1 ? "file needs" : "files need"} resolving. Resolve them with your editor or Git before staging.`);
      }
      if (inspector.parentElement !== element) fill(element, inspector);
      tree.render(view, changedPath);
    }
  }
  return { element, render };
}
