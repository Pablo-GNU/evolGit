import { alertIcon, fill, h, infoIcon, terminalIcon } from "../dom";
import type { WriteGuard } from "../guard";
import type { IpcClient } from "../ipc/client";
import type { HostKeyReportDto, IpcError } from "../ipc/types";
import type { CloneItem } from "../view/clone-dialog";
import { hostKeyRequest, hostKeyView } from "../view/host-key-dialog";

type Api = Pick<IpcClient, "acceptHostKey">;

export interface HostKeyDialogDeps {
  api: Api;
  // M2 (after a refused acceptance) and P2/P3 (a pointer click on Accept before 600 ms needs a second press).
  guard: Pick<WriteGuard, "cooldown" | "confirmations">;
  // The key was written (or was already trusted): the Clone dialog continues its clone (T11).
  onAccepted: (report: HostKeyReportDto) => void;
  // Reject or Escape: nothing was written and the failed clone keeps its inputs and its Try again.
  onRejected: (report: HostKeyReportDto) => void;
  // known_hosts could not be written: the Clone dialog says so in its own result line and keeps the clone retryable.
  onWriteFailed: (report: HostKeyReportDto, error: IpcError) => void;
}

// The host-key confirmation of design/evolgit-desktop/01-workbench.html (#clone-host-key-dialog): the key the server
// presents, the destination environment and what accepting writes. An unknown key can be accepted by hand and a
// changed key cannot be accepted at all (D11); Reject is focused on open and Escape rejects. The whole screen is the
// report the IPC sent, so the acceptance carries exactly the key the user saw.
export function createHostKeyDialog(deps: HostKeyDialogDeps) {
  const title = h("h2", { id: "clone-host-key-title" }, "Confirm host key");
  const facts = h("dl", { class: "source-facts", id: "clone-host-key-facts" });
  const copy = h("p", { id: "clone-host-key-copy" });
  const write = h("p", { class: "meta", id: "clone-host-key-write" });
  const status = h("div", { class: "acquire-status", id: "clone-host-key-status", role: "status", "aria-atomic": "true" });
  const announcement = h("span", { class: "acquire-live", id: "clone-host-key-announcement", role: "status" });
  // The P2/P3 prompt of the pointer guard: "Press again to confirm." is announced politely by this region.
  const hint = h("span", { class: "meta", role: "status", "data-confirm-hint": "" });
  const reject = h("button", {
    type: "button", class: "control outline", id: "clone-host-key-reject", onclick: () => rejectKey(),
  }, "Reject");
  const accept = h("button", { type: "submit", class: "control primary", id: "clone-host-key-accept" }, "Accept and retry");
  const writeTitle = h("h3", { id: "clone-host-key-write-title" });
  const writeSection = h("section", {}, writeTitle, copy, write, status, announcement);
  const form = h("form", { id: "clone-host-key-form" },
    h("header", { class: "dialog-head" },
      h("div", {}, terminalIcon(), title)),
    h("div", { class: "acquire-body" },
      h("section", { "aria-labelledby": "clone-host-key-facts-title" },
        h("h3", { id: "clone-host-key-facts-title" }, "Key the server presents"),
        facts),
      writeSection),
    h("footer", { class: "dialog-foot" }, hint, reject, accept));
  const element = h("dialog", {
    class: "acquire", id: "clone-host-key-dialog", "aria-labelledby": "clone-host-key-title",
    "aria-describedby": "clone-host-key-copy",
  }, form);

  let report: HostKeyReportDto | undefined;
  let opener: HTMLElement | undefined;
  let busy = false;

  const iconOf = (symbol: CloneItem["symbol"]) => symbol === "info" ? infoIcon() : alertIcon();

  function renderItems(items: CloneItem[]) {
    fill(status, ...items.map((item) => h("span", { class: "acquire-status-item" }, iconOf(item.symbol), h("span", {}, item.message))));
  }

  function render(shown: HostKeyReportDto, label?: string) {
    const view = hostKeyView(shown, label);
    title.textContent = view.title;
    copy.textContent = view.copy;
    writeTitle.textContent = view.writeTitle;
    writeTitle.hidden = view.writeTitle === null;
    if (writeTitle.hidden) writeSection.removeAttribute("aria-labelledby");
    else writeSection.setAttribute("aria-labelledby", writeTitle.id);
    write.textContent = view.write;
    fill(facts, ...view.facts.map((row) => h("div", {},
      h("dt", {}, row.label),
      h("dd", {}, row.mono ? h("code", { class: "mono" }, row.value) : row.value))));
    renderItems([view.status]);
    accept.hidden = !view.canAccept;
    accept.textContent = view.acceptLabel;
  }

  function close() {
    opener = undefined;
    // The report goes with the screen: a closed confirmation can no longer carry the key it showed.
    report = undefined;
    if (element.open) element.close();
  }

  function rejectKey() {
    if (busy || !report) return;
    const shown = report;
    const target = opener;
    close();
    deps.onRejected(shown);
    if (target?.isConnected) target.focus({ preventScroll: true });
  }

  async function acceptKey() {
    // A closed confirmation (or one whose report is gone) accepts nothing, so a stale or synthetic submit cannot write.
    if (busy || !report || !element.open) return;
    const shown = report;
    const request = hostKeyRequest(shown);
    if (request === undefined) return;
    // M2: the same acceptance (host, port, key type and fingerprint) after a refusal waits 600 ms, even reopened.
    const key = deps.guard.cooldown.key("clone", `${request.host}:${request.port}`,
      `accept-host-key:${request.keyType}:${request.fingerprintSha256}`);
    if (deps.guard.cooldown.blocked(key)) return;
    busy = true;
    accept.disabled = true;
    reject.disabled = true;
    const answered = await deps.api.acceptHostKey(request);
    busy = false;
    accept.disabled = false;
    reject.disabled = false;
    if (!answered.ok) {
      deps.guard.cooldown.arm(key);
      close();
      deps.onWriteFailed(shown, answered.error);
      return;
    }
    if (answered.value.outcome !== "written" && answered.value.outcome !== "alreadyKnown") {
      // A refused acceptance wrote nothing: the key is not trusted and the clone stays retryable.
      deps.guard.cooldown.arm(key);
      close();
      deps.onWriteFailed(shown, { code: answered.value.code, message: answered.value.message });
      return;
    }
    close();
    deps.onAccepted(shown);
  }

  // A pointer click on Accept is guarded for 600 ms (P2/P3); Enter and Space activate it with detail 0 and pass.
  accept.addEventListener("click", (event) => {
    if (!deps.guard.confirmations.confirm(event as MouseEvent, accept, element)) event.preventDefault();
  });
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void acceptKey();
  });
  element.addEventListener("cancel", (event) => {
    event.preventDefault();
    // Escape while the key is being written cannot unwrite it: the write finishes and the screen says so (D11).
    if (busy) {
      announcement.textContent = "Saving the host key · The confirmation closes when the write finishes.";
      return;
    }
    rejectKey();
  });

  function open(shown: HostKeyReportDto, from: HTMLElement, label?: string) {
    if (element.open) return;
    report = shown;
    opener = from;
    busy = false;
    accept.disabled = false;
    reject.disabled = false;
    hint.textContent = "";
    render(shown, label);
    // The pointer guard starts with the screen: a click in its first 600 ms asks for a second press.
    deps.guard.confirmations.arm(accept, element);
    element.showModal();
    reject.focus({ preventScroll: true });
    announcement.textContent = hostKeyView(shown, label).announcement;
  }

  return { element, open, get isOpen() { return element.open; } };
}
