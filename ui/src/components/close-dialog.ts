import { closeIcon, h } from "../dom";
import type { WriteGuard } from "../guard";
import type { IpcClient } from "../ipc/client";
import type { IpcError } from "../ipc/types";
import type { CloseLineId, CloseView } from "../view/close-dialog";

type Api = Pick<IpcClient, "closeRepository">;

export interface CloseDialogDeps {
  api: Api;
  // M2 (a refused close keeps that tab on a 600 ms cooldown, across reopening and every route) and P2/P3 (a pointer
  // click on Close repository in the first 600 ms needs a second press).
  guard: Pick<WriteGuard, "cooldown" | "confirmations">;
  // The repository's handle was closed: the app removes that tab, drops its draft and moves on (S4, D18).
  onClosed: (tabId: string) => void;
  // close_repository refused: the tab stays and the app reports why (S13).
  onFailed: (tabId: string, error: IpcError) => void;
}

// The close confirmation of design/evolgit-desktop/01-workbench.html (#close-repository-dialog): the board's copy
// (#close-repository-copy), Cancel focused on open and Escape returning focus to the control that asked. Only the
// confirmation's submit calls close_repository, and it closes that one repository's handle: nothing is deleted from
// disk and no worktree is pruned (D3, S4).
export function createCloseDialog(deps: CloseDialogDeps) {
  // One key per tab and action, so a refused close is on cooldown however the confirmation is reopened (M2).
  const guardKey = (tabId: string) => deps.guard.cooldown.key("close", tabId, "close-tab");
  const title = h("h2", { id: "close-repository-title" }, "Close repository?");
  const disk = h("p", { id: "close-repository-disk" }, "Nothing is deleted from disk.");
  const files = h("p", { id: "close-repository-files", hidden: true });
  const merge = h("p", { id: "close-repository-merge", hidden: true });
  const draft = h("p", { id: "close-repository-draft", hidden: true });
  const lineOf: Record<CloseLineId, HTMLParagraphElement> = {
    "close-repository-disk": disk, "close-repository-files": files,
    "close-repository-merge": merge, "close-repository-draft": draft,
  };
  // The P2/P3 prompt of the pointer guard: "Press again to confirm." is announced politely by this region.
  const hint = h("p", { class: "meta", role: "status", "data-confirm-hint": "" });
  const copy = h("div", { class: "close-repository-copy", id: "close-repository-copy" }, disk, files, merge, draft, hint);
  const cancel = h("button", {
    type: "button", class: "control outline", id: "close-repository-cancel", onclick: () => cancelClose(),
  }, "Cancel");
  const confirm = h("button", {
    type: "submit", class: "control primary", id: "close-repository-confirm",
  }, "Close repository");
  const form = h("form", { id: "close-repository-form" },
    h("header", { class: "dialog-head" }, h("div", {}, closeIcon(), title)),
    h("div", { class: "acquire-body" }, copy),
    h("footer", { class: "dialog-foot" }, cancel, confirm));
  const element = h("dialog", {
    class: "acquire", id: "close-repository-dialog", "aria-labelledby": "close-repository-title",
    "aria-describedby": "close-repository-copy",
  }, form);

  let tabId: string | undefined;
  let opener: HTMLElement | undefined;
  let busy = false;

  function render(view: CloseView) {
    title.textContent = view.title;
    for (const line of Object.values(lineOf)) {
      line.hidden = true;
      line.textContent = "";
    }
    for (const line of view.lines) {
      lineOf[line.id].textContent = line.text;
      lineOf[line.id].hidden = false;
    }
  }

  function hide() {
    tabId = undefined;
    opener = undefined;
    if (element.open) element.close();
  }

  function cancelClose() {
    // Escape and Cancel are never guarded, and a refusal already in flight is not unwound.
    if (busy) return;
    const from = opener;
    hide();
    if (from?.isConnected) from.focus({ preventScroll: true });
  }

  async function closeTab() {
    if (busy || !element.open || tabId === undefined) return;
    const id = tabId;
    const from = opener;
    if (deps.guard.cooldown.blocked(guardKey(id))) return;
    busy = true;
    cancel.disabled = true;
    confirm.disabled = true;
    const closed = await deps.api.closeRepository(id);
    busy = false;
    cancel.disabled = false;
    confirm.disabled = false;
    if (!closed.ok) {
      // M2: the same tab's close waits 600 ms on every route, even reopening the confirmation (S13).
      deps.guard.cooldown.arm(guardKey(id));
      hide();
      deps.onFailed(id, closed.error);
      if (from?.isConnected) from.focus({ preventScroll: true });
      return;
    }
    // The tab, its draft and its strip entry go; the app selects the neighbour and moves focus on (S4).
    hide();
    deps.onClosed(id);
  }

  // A pointer click on Close repository is guarded for its first 600 ms (P2/P3); Enter and Space pass (detail 0).
  confirm.addEventListener("click", (event) => {
    if (!deps.guard.confirmations.confirm(event as MouseEvent, confirm, element)) event.preventDefault();
  });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void closeTab();
  });
  element.addEventListener("cancel", (event) => {
    event.preventDefault();
    cancelClose();
  });

  function open(id: string, view: CloseView, from: HTMLElement): boolean {
    if (element.open) return false;
    // M2: a close this tab just refused does nothing for 600 ms, whichever control asked.
    if (deps.guard.cooldown.blocked(guardKey(id))) return false;
    tabId = id;
    opener = from;
    busy = false;
    cancel.disabled = false;
    confirm.disabled = false;
    hint.textContent = "";
    render(view);
    // The pointer guard starts with the screen: a click in its first 600 ms asks for a second press.
    deps.guard.confirmations.arm(confirm, element);
    element.showModal();
    cancel.focus({ preventScroll: true });
    return true;
  }

  return { element, open, get isOpen() { return element.open; } };
}
