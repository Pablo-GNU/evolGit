import { afterEach, expect, it, vi } from "vitest";
import statusFixture from "../../../src-tauri/tests/fixtures/ipc/status.json";
import { createWorkingTreePanel } from "../components/working-tree";
import { createCooldown } from "../guard";
import type { IpcClient } from "../ipc/client";
import { parseWorktreeStatusDto } from "../ipc/guards";
import { createStaging } from "./staging";
import { bulkAction, createWorkingTree } from "./working-tree";

// Keep the panel's real DOM builder and event listeners; Vitest runs without a browser DOM.
class NodeStub extends EventTarget {
  readonly attrs = new Map<string, string>();
  children: NodeStub[] = [];
  constructor(readonly tag: string, private text = "") { super(); }
  get id() { return this.attrs.get("id"); }
  get textContent(): string { return this.text + this.children.map((child) => child.textContent).join(""); }
  set textContent(text: string) { this.text = text; this.children = []; }
  setAttribute(name: string, value: string) { this.attrs.set(name, value); }
  append(...children: NodeStub[]) { this.children.push(...children); }
  replaceChildren(...children: NodeStub[]) { this.children = children; }
  descendants(): NodeStub[] { return this.children.flatMap((child) => [child, ...child.descendants()]); }
}

afterEach(() => vi.unstubAllGlobals());

it("keeps the Slice 5 Discard controls visible, described and inert without a review, Undo or announcement", async () => {
  vi.stubGlobal("HTMLElement", NodeStub);
  vi.stubGlobal("document", {
    activeElement: null,
    createElement: (tag: string) => new NodeStub(tag),
    createElementNS: (_ns: string, tag: string) => new NodeStub(tag),
    createTextNode: (text: string) => new NodeStub("#text", text),
    createDocumentFragment: () => new NodeStub("#fragment"),
  });
  const status = parseWorktreeStatusDto(statusFixture);
  const working = { ...status, groups: { ...status.groups, conflicted: [] } };
  const target = { repositoryId: "tab", worktreePathRaw: status.worktree.path.raw };
  const read = vi.fn<IpcClient["worktreeDiff"]>().mockImplementation(async ({ pathRaw, side }) => ({
    ok: true, value: side === "untracked"
      ? { path: { raw: pathRaw, display: "new file.txt" }, side, content: { kind: "untracked", text: "new\n" } }
      : { path: { raw: pathRaw, display: "renamed file.txt" }, side, hunkReview: side,
        content: { kind: "patch", header: "", hunks: [
          { oldStart: 1, oldLines: 1, newStart: 1, newLines: 1, text: "@@ -1 +1 @@\n-old\n+new\n" },
        ] } },
  }));
  const write = vi.fn<IpcClient["worktreeStage"]>().mockResolvedValue({ ok: true, value: working });
  const changed = vi.fn();
  const treeChanged = vi.fn();
  const tree = createWorkingTree(target, read, treeChanged);
  const staging = createStaging({ target, write, changed, refresh: vi.fn(async () => {}), cooldown: createCooldown(),
    snapshot: () => "snapshot", bulk: () => bulkAction(tree.files()) });
  await tree.update(working);
  await tree.expandAll(true);
  const panel = createWorkingTreePanel();
  panel.render({ tree, staging, canStage: true });
  const root = panel.element as unknown as NodeStub;
  const find = (id: string) => root.descendants().find((node) => node.id === id);
  const buttons = root.descendants().filter((node) => node.tag === "button" && node.textContent.startsWith("Discard"));
  expect(buttons.map((node) => [node.textContent, node.attrs.get("aria-label")])).toEqual([
    ["Discard all…", undefined],
    ["Discard…", "Discard changes to renamed file.txt…"],
    ["Discard hunk…", "Discard hunk 1 of renamed file.txt"],
    ["Discard hunk…", "Discard hunk 2 of renamed file.txt"],
    ["Discard…", "Discard changes to new file.txt…"],
    ["Discard hunk…", "Discard hunk 1 of new file.txt"],
  ]);
  expect(find("discard-all-reason")?.textContent).toBe("Discard is unavailable until Undo is verified on Windows and WSL.");
  const actionRows = root.descendants()
    .filter((node) => ["file-actions", "hunk-actions"].includes(node.attrs.get("class") ?? ""));
  expect(actionRows.map((row) => row.children.filter((node) => node.tag === "button").map((node) => node.textContent))).toEqual([
    ["Stage file", "Discard…"], ["Unstage hunk", "Discard hunk…"], ["Stage hunk", "Discard hunk…"],
    ["Stage file", "Discard…"], ["Discard hunk…"],
  ]);
  const before = root.descendants().map((node) => [node.tag, node.textContent, [...node.attrs]]);
  read.mockClear();
  treeChanged.mockClear();
  for (const control of buttons) {
    expect(control.attrs.get("type")).toBe("button");
    expect(control.attrs.get("aria-disabled")).toBe("true");
    expect(control.attrs.get("aria-describedby")).toBe("discard-all-reason");
    expect(control.attrs.has("disabled")).toBe(false);
    expect(control.attrs.has("tabindex")).toBe(false);
    for (const detail of [1, 0]) {
      // Pointer click and the synthesized click that a native button receives from keyboard activation.
      control.dispatchEvent(Object.assign(new Event("click", { bubbles: true }), { detail }));
    }
  }
  expect(root.descendants().map((node) => [node.tag, node.textContent, [...node.attrs]])).toEqual(before);
  expect(root.descendants().filter((node) => ["Undo", "Cancel", "Delete file"].includes(node.textContent))).toEqual([]);
  expect(find("write-status")?.attrs.has("hidden")).toBe(true);
  expect(read).not.toHaveBeenCalled();
  expect(write).not.toHaveBeenCalled();
  expect(changed).not.toHaveBeenCalled();
  expect(treeChanged).not.toHaveBeenCalled();

  const all = find("stage-all")!;
  expect(all.textContent).toBe("Stage all");
  expect(all.attrs.get("aria-disabled")).toBe("false");
  all.dispatchEvent(new Event("click"));
  expect(write.mock.calls.map(([request]) => request)).toEqual([
    { ...target, scope: { kind: "all" }, snapshotToken: "snapshot", direction: "stage" },
  ]);
});
