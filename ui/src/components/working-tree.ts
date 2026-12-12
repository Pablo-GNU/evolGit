import { alertIcon, checkIcon, fill, h, icon, infoIcon, type Child, type Props } from "../dom";
import type { DiffSideDto } from "../ipc/types";
import { errorMessage } from "../view/messages";
import { bulkAction, hunkAction, patchParts, untrackedRows, type StageAction, type WorkingFile, type WorkingTree } from "../view/working-tree";
import type { Staging } from "../view/staging";
import { diffKey, diffRows } from "./changes";

const stashReason = "Stash changes will be available in a later slice.";
const discardReason = "Discard is unavailable until Undo is verified on Windows and WSL.";
const button = (id: string, label: string, props: Props = {}, symbol?: Child) =>
  h("button", { type: "button", class: "control outline", id, ...props }, symbol, label);
// Keep these in the tab order so the reason is discoverable, but attach no action under D7.
const discardButton = (id: string, label: string, name?: string, focus?: string) => button(id, label, {
  "aria-disabled": "true", "aria-describedby": "discard-all-reason", "aria-label": name, "data-tree-focus": focus,
}, icon("M2.5 4.5h11m-9.5 0 1 9h6l1-9m-6-2h4M7 7v4m2-4v4"));
const layoutBox = { x: "2", y: "3", width: "12", height: "10", rx: "1" };
function delta(tree: WorkingTree, file: WorkingFile) {
  if (!file.sides.length) return;
  let added = 0;
  let removed = 0;
  for (const side of file.sides) {
    const diff = tree.diff(file.key, side);
    if (!diff?.ok || diff.value.content.kind === "unavailable") return;
    const content = diff.value.content;
    if (content.kind === "untracked") added += untrackedRows(content.text).length;
    else for (const hunk of content.hunks) for (const [mark] of hunk.text.matchAll(/^[+-]/gm)) {
      if (mark === "+") added++;
      else removed++;
    }
  }
  return h("span", { class: "delta", title: `${added} added, ${removed} removed` },
    h("span", { class: "plus" }, `+${added}`), h("span", { class: "minus" }, `−${removed}`));
}

const unavailable = {
  binary: "Binary file", nonUtf8: "Diff is not UTF-8", tooLarge: "Diff is too large to display",
  noPatch: "No text patch", unsupported: "This change has no supported text patch", unreadable: "File could not be read",
};

export interface TreeModel { tree: WorkingTree; staging: Staging; canStage: boolean }

export function createWorkingTreePanel() {
  let model: TreeModel | undefined;
  let postponed: { key: string; anchor: HTMLElement } | undefined;
  const positions = new WeakMap<WorkingTree, number>();
  const scroll = h("div", { class: "inspector-scroll" });
  const expand = button("expand-all", "Expand all", { onclick: () => void model?.tree.expandAll(true) },
    icon("M3 5.5V3h2.5m5 0H13v2.5m0 5V13h-2.5m-5 0H3v-2.5M3 3l3 3m7-3-3 3m3 7-3-3m-7 3 3-3"));
  const collapse = button("collapse-all", "Collapse all", { onclick: () => void model?.tree.expandAll(false) },
    icon("M3 3l3 3m7-3-3 3m3 7-3-3m-7 3 3-3M3.5 6H6V3.5m4 0V6h2.5m0 4H10v2.5m-4 0V10H3.5"));
  const unified = button("unified-view", "Unified", { onclick: () => model?.tree.setLayout("unified") }, icon("M5 6h6M5 10h6", layoutBox));
  const split = button("split-view", "Split", { onclick: () => model?.tree.setLayout("split") }, icon("M8 3v10", layoutBox));
  const stageLabel = h("span");
  const all = h("button", { type: "button", class: "control outline", id: "stage-all", onclick: () => {
    const action = model && bulkAction(model.tree.files());
    if (action) stage(action);
  } }, checkIcon(), stageLabel);
  const discard = discardButton("discard-all", "Discard all…");
  const stash = button("stash-open", "Stash changes…", { "aria-disabled": "true", "aria-describedby": "stash-open-reason" },
    icon("M2 3h12v3H2zM3 6v7h10V6M6 9h4"));
  const toolbar = h("div", { class: "tree-toolbar", id: "working-tree-actions", role: "toolbar", "aria-label": "Working tree actions" },
    h("div", { class: "tree-group" }, expand, collapse), h("div", { class: "segmented", role: "group", "aria-label": "Diff layout" }, unified, split),
    h("div", { class: "tree-group" }, all, discard), h("div", { class: "tree-group" }, stash));
  const message = h("span", { class: "status-note", id: "write-message" });
  const retry = button("retry-write", "Retry", { onclick: () => {
    if (!model?.canStage) return;
    const scope = model.staging.retryAction()?.scope;
    const rowIndex = scope && scope.kind !== "all" ? model.tree.files().findIndex((file) => file.key === scope.pathRaw) : -1;
    const focused = document.activeElement === retry;
    void model.staging.retry();
    if (focused && retry.hidden && rowIndex !== -1) {
      files.children[rowIndex]?.querySelector<HTMLElement>("[data-action=stage-file]")?.focus();
    }
  } });
  const lockPath = h("code");
  const details = h("p", { id: "lock-details", hidden: true }, lockPath,
    " · EvolGit never deletes this file. If no Git process is running, remove it yourself and retry.");
  const detailsButton = button("show-lock-details", "Details", { "aria-expanded": "false", "aria-controls": details.id,
    onclick: () => { details.hidden = !details.hidden; detailsButton.setAttribute("aria-expanded", String(!details.hidden)); } });
  const write = h("div", { id: "write-status", class: "tree-write-status", hidden: true }, message, retry, detailsButton, details);
  const files = h("ul", { id: "files", class: "file-list", "aria-label": "Changed files" });
  const empty = h("p", { id: "diff-empty", class: "empty-note meta" }, "No changes in the working tree");
  fill(scroll, toolbar, h("p", { id: "discard-all-reason", class: "tree-action-reason meta" }, discardReason), write,
    h("p", { id: "stash-open-reason", class: "tree-action-reason meta" }, stashReason), files, empty);

  function stage(action: StageAction, hunk?: string) {
    if (!model?.canStage || model.staging.running()) return;
    if (action.scope.kind !== "all") model.tree.select(action.scope.pathRaw, hunk);
    void model.staging.run(action);
  }
  const stageDisabled = () => !model?.canStage || model.staging.running();
  const verb = (action: StageAction) => action.direction === "stage" ? "Stage" : "Unstage";
  const focusKey = (file: WorkingFile, action: string) => `${file.key}:${action}`;
  const sideLabel = (side: DiffSideDto) => ({ staged: "Staged", unstaged: "Unstaged", untracked: "Untracked" })[side];

  function fileDiff(tree: WorkingTree, file: WorkingFile, fileIndex: number, suffix: string): Child[] {
    const discardHunk = (ordinal: number, key: string) => discardButton(`discard-hunk-${fileIndex}-${ordinal}`, "Discard hunk…",
      `Discard hunk ${ordinal + 1} of ${file.name}`, focusKey(file, `discard:${key}`));
    const layout = tree.layout();
    const parts: Child[] = file.sides.length ? [diffKey(layout)] : [h("p", { class: "tree-action-reason meta" }, file.label)];
    if (model?.staging.notice()?.changedPath === file.key) {
      parts.unshift(h("span", { class: "update-badge" }, alertIcon(), "Changed"));
    }
    let ordinal = 0;
    for (const side of file.sides) {
      const diff = tree.diff(file.key, side);
      if (file.sides.length > 1) parts.push(h("p", { class: "tree-action-reason meta" }, sideLabel(side)));
      if (!diff) { parts.push(h("p", { class: "tree-action-reason meta", "data-diff-loading": true }, "Reading diff…")); continue; }
      if (!diff.ok) { parts.push(h("p", { class: "tree-action-reason meta" }, errorMessage(diff.error).detail)); continue; }
      const value = diff.value;
      if (value.content.kind === "unavailable") {
        parts.push(h("p", { class: "tree-action-reason meta" }, unavailable[value.content.reason]));
      } else if (value.content.kind === "untracked") {
        const rows = untrackedRows(value.content.text);
        // The board shows this entry point for the whole-file addition. The contents are not a reviewed patch.
        if (rows.length) parts.push(h("div", { class: "hunk-bar" }, h("span", { class: "meta" }, sideLabel(side)),
          h("span", { class: "hunk-actions" }, discardHunk(ordinal++, side))));
        parts.push(diffRows(layout, rows));
      } else {
        if (!value.content.hunks.length) parts.push(h("pre", { class: "patch-metadata mono" }, value.content.header));
        for (const [index, hunk] of value.content.hunks.entries()) {
          const { range, rows } = patchParts(hunk);
          const id = `${side}:${hunk.oldStart}:${hunk.newStart}`;
          const current = tree.selectedHunk(file.key, id, ordinal === 0);
          const action = hunkAction(value, index, file.name);
          const pick = h("button", { type: "button", class: "hunk-pick", id: `hunk-${ordinal}${suffix}`,
            "data-tree-focus": focusKey(file, `pick:${id}`), title: range,
            "aria-label": `${range}, ${sideLabel(side).toLowerCase()} hunk ${index + 1} of ${file.path}`,
            "aria-pressed": String(current), onclick: () => tree.select(file.key, id) }, h("code", {}, range));
          const control = action && button(`stage-${ordinal}${suffix}`, `${verb(action)} hunk`, {
            "aria-label": `${verb(action)} hunk ${index + 1} of ${file.path}`,
            "aria-disabled": String(stageDisabled()), "data-tree-focus": focusKey(file, `stage:${id}`),
            "data-action": "stage-hunk", onclick: () => stage(action, id),
          });
          parts.push(h("section", { class: current ? "hunk active" : "hunk", "aria-labelledby": pick.id },
            h("header", { class: "hunk-bar" }, pick, h("span", { class: "hunk-actions" },
              side === "staged" && h("span", { class: "meta" }, "Staged"), control, discardHunk(ordinal, id))), diffRows(layout, rows)));
          ordinal++;
        }
      }
    }
    return parts;
  }

  function fileRow(tree: WorkingTree, file: WorkingFile, index: number) {
    const current = tree.selected(file.key);
    const open = tree.expanded(file.key);
    const suffix = current ? "" : `-file-${index}`;
    const diffId = current ? "diff" : `file-diff-${index}`;
    const toggle = h("button", { type: "button", class: "file", id: `file-${index}`, title: file.text,
      "aria-expanded": String(open), "aria-controls": diffId, "aria-current": current ? "true" : undefined,
      "data-tree-focus": focusKey(file, "file"), onclick: () => void tree.toggle(file.key) }, icon("m6 3 5 5-5 5"),
    h("span", { class: "file-kind", "aria-hidden": "true" }, file.letter),
    h("span", { class: "file-path" }, h("strong", {}, file.name), h("code", { class: "muted" }, file.directory),
      file.originalPath && h("code", { class: "muted" }, `← ${file.originalPath}`)),
    h("span", { class: "file-stats" }, h("span", { class: "meta" }, file.state), delta(tree, file)),
    file.label !== file.state && h("span", { class: "sr-only" }, file.label));
    const action = file.action;
    const control = button(current ? "stage-file" : `stage-file-${index}`, `${verb(action)} file`, {
      "aria-disabled": String(stageDisabled()), "aria-label": `${verb(action)} file ${file.path}`,
      "data-tree-focus": focusKey(file, "stage-file"), "data-action": "stage-file", onclick: () => stage(action),
    }, checkIcon());
    const discardFile = discardButton(`discard-file-${index}`, "Discard…", `Discard changes to ${file.name}…`, focusKey(file, "discard-file"));
    const diff = h("div", { id: diffId, class: "diff-scroll", role: "region", tabindex: "0", hidden: !open,
      "data-tree-focus": focusKey(file, "diff"), "aria-label": `${tree.layout() === "unified" ? "Unified" : "Split"} diff for ${file.path}` },
    ...(open ? fileDiff(tree, file, index, suffix) : []));
    return h("li", { "data-file-path": file.key }, h("section", { "aria-labelledby": toggle.id },
      h("header", { class: "file-head" }, toggle, h("div", { class: "file-actions" }, control, discardFile)), diff));
  }

  function render(next: TreeModel, changedPath?: string) {
    const switched = model?.tree !== next.tree;
    if (switched && model) positions.set(model.tree, scroll.scrollTop);
    const top = switched ? positions.get(next.tree) ?? 0 : scroll.scrollTop;
    model = next;
    const { tree, staging } = model;
    const entries = tree.files();
    const active = document.activeElement instanceof HTMLElement ? document.activeElement : undefined;
    const key = !switched && (postponed?.anchor === active ? postponed?.key : active?.dataset.treeFocus);
    const fileKey = key ? key.split(":")[0] : undefined;
    if (changedPath !== undefined && !switched) {
      // A lazy diff arrived; leave every unrelated row, control and focus target in place.
      const index = entries.findIndex(({ key }) => key === changedPath);
      const entry = entries[index];
      if (entry) files.children[index]?.replaceWith(fileRow(tree, entry, index));
    } else {
      const action = bulkAction(entries);
      empty.hidden = entries.length > 0;
      expand.disabled = collapse.disabled = !entries.length;
      all.disabled = !action;
      all.setAttribute("aria-disabled", String(!action || stageDisabled()));
      stageLabel.textContent = action ? `${verb(action)} all` : "Stage all";
      all.title = action?.direction === "unstage" ? "git restore --staged -- ." : "git add -A";
      unified.setAttribute("aria-pressed", String(tree.layout() === "unified"));
      split.setAttribute("aria-pressed", String(tree.layout() === "split"));
      const notice = staging.notice();
      write.hidden = !notice;
      retry.hidden = !notice?.retry;
      retry.setAttribute("aria-disabled", String(stageDisabled()));
      detailsButton.hidden = !notice?.lockPath;
      if (switched || !notice?.lockPath || lockPath.textContent !== notice.lockPath) {
        details.hidden = true;
        detailsButton.setAttribute("aria-expanded", "false");
      }
      lockPath.textContent = notice?.lockPath ?? "";
      if (notice) fill(message, staging.running() && !notice.lockPath ? infoIcon() : alertIcon(), notice.text);
      const rows = document.createDocumentFragment();
      for (const [index, file] of entries.entries()) rows.append(fileRow(tree, file, index));
      fill(files, rows);
      if (!switched && ((active === retry && retry.hidden) || (active === detailsButton && detailsButton.hidden))) {
        (all.disabled ? unified : all).focus({ preventScroll: true });
      }
    }
    if (key && active && (!active.isConnected || active === postponed?.anchor)) {
      const find = (name: string) => [...files.querySelectorAll<HTMLElement>("[data-tree-focus]")]
        .find((el) => el.dataset.treeFocus === name && !el.closest("[hidden]"));
      const replacement = find(key);
      const anchor = replacement ?? find(`${fileKey}:stage-file`) ?? (all.disabled ? unified : all);
      anchor.focus({ preventScroll: true });
      postponed = !replacement && anchor.closest("li")?.querySelector("[data-diff-loading]") ? { key, anchor } : undefined;
    } else if (active !== postponed?.anchor) postponed = undefined;
    scroll.scrollTop = top;
  }

  return { element: scroll, render };
}
