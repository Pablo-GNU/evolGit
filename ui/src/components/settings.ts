import { closeIcon, h, settingsIcon, terminalIcon } from "../dom";

// The Settings overlay of design/evolgit-desktop/02-settings.html: a modal <dialog> with the fixed header and
// category rail, and a content column that owns its scroll. Only the "SSH & Environments" category exists in
// this slice, so the rail has that one entry; the other categories are not built.
export function createSettings(deps: { section: HTMLElement; onOpen: () => void }) {
  const close = h("button", {
    type: "button", class: "close", id: "close-settings", "aria-label": "Close Settings", "aria-keyshortcuts": "Escape",
    title: "Close (Esc)", onclick: () => hide(),
  }, closeIcon());
  const category = h("button", { type: "button", "aria-controls": "ssh-environments", "aria-current": "true" },
    terminalIcon(), "SSH & Environments");
  const content = h("div", { class: "settings-content", tabindex: "0" }, deps.section);
  const element = h("dialog", { id: "settings", "aria-labelledby": "settings-title" },
    h("div", { class: "settings-frame" },
      h("header", { class: "settings-header" },
        h("h2", { class: "settings-title", id: "settings-title" }, settingsIcon(), "Settings"), close),
      h("div", { class: "settings-body" },
        h("nav", { class: "category-rail", "aria-label": "Settings sections" }, category), content)));
  let opener: HTMLElement | undefined;

  function hide() { element.close(); }
  element.addEventListener("close", () => {
    if (opener?.isConnected) opener.focus({ preventScroll: true });
    opener = undefined;
  });
  // Esc (native), the close button and a click on the backdrop all close it.
  element.addEventListener("click", (event) => {
    if (event.target !== element) return;
    const { left, right, top, bottom } = element.getBoundingClientRect();
    if (event.clientX < left || event.clientX >= right || event.clientY < top || event.clientY >= bottom) hide();
  });

  function show(from: HTMLElement, focusHeading = false) {
    if (element.open) return;
    opener = from;
    element.showModal();
    category.focus({ preventScroll: true });
    deps.onOpen();
    if (focusHeading) deps.section.querySelector<HTMLElement>("#wsl-distributions")?.focus({ preventScroll: true });
  }
  return {
    element,
    open: show,
    toggle(from: HTMLElement) { if (element.open) hide(); else show(from); },
  };
}
