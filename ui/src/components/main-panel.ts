import { fill, h } from "../dom";
import type { WorktreeStatusDto } from "../ipc/types";
import { branchSummary } from "../view/branch";
import { changeSummary, conflictsFirst, statusSections } from "../view/status";
import { createChanges } from "./changes";

export type PanelModel =
  | { kind: "empty" }
  | { kind: "message"; title: string; detail?: string }
  | { kind: "status"; status: WorktreeStatusDto };

export function createMainPanel() {
  const changes = createChanges();
  // A named region inside the workbench's main landmark (app.ts), as the board's workspace holds no second main.
  const element = h("div", {
    class: "main", id: "main", tabindex: "-1", role: "region", "aria-label": "Selected worktree",
  });

  function branchBar(status: WorktreeStatusDto) {
    const branch = branchSummary(status.branch);
    return h("header", { class: "branch-bar" },
      h("h2", { class: "branch-name" }, branch.headLabel),
      branch.upstreamLabel && h("span", { class: "muted" }, branch.upstreamLabel),
      branch.aheadBehindLabel && h("span", { class: "ahead-behind", title: branch.aheadBehindAccessibleLabel },
        h("span", { "aria-hidden": "true" }, branch.aheadBehindLabel),
        h("span", { class: "sr-only" }, branch.aheadBehindAccessibleLabel)),
      h("span", { class: "muted summary" }, changeSummary(status)),
      h("span", { class: "path mono muted" }, status.worktree.path.display));
  }

  function render(model: PanelModel) {
    if (model.kind === "empty") {
      fill(element, h("div", { class: "empty" },
        h("h2", {}, "Open a repository to see its worktrees"),
        h("p", { class: "muted" }, "Use Open (Ctrl+O) to choose a repository.")));
    } else if (model.kind === "message") {
      fill(element, h("div", { class: "empty" },
        h("h2", {}, model.title), model.detail && h("p", { class: "muted" }, model.detail)));
    } else {
      const sections = conflictsFirst(statusSections(model.status));
      const conflicts = model.status.groups.conflicted.length;
      changes.render(sections);
      fill(element, 
        branchBar(model.status),
        conflicts > 0 && h("p", { class: "callout" },
          h("strong", {}, "Merge conflicts: "),
          `${conflicts} ${conflicts === 1 ? "file needs" : "files need"} resolving. EvolGit is read-only; resolve them with your editor or Git.`),
        sections.length === 0 ? h("p", { class: "empty-note muted" }, "No changes in the working tree") : changes.element);
    }
  }
  return { element, render };
}
