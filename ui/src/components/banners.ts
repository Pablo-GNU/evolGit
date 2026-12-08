import { h } from "../dom";
import type { ErrorMessage, LocationBanner } from "../view/messages";

// A note may offer to enable its distribution (D8 2), as the board's "Enable in Settings" link does: it opens
// Settings at the WSL distributions, where the switch and the confirmation are. Nothing is enabled from the note.
export function renderLocationBanners(
  container: HTMLElement,
  banners: LocationBanner[],
  onEnable: (opener: HTMLElement) => void,
) {
  container.replaceChildren(...banners.map((banner) => {
    const { enable } = banner;
    const action = enable !== undefined && h("button", {
      type: "button", class: "control outline note-action", "data-enable": enable, "aria-haspopup": "dialog",
      onclick: (event: Event) => { if (event.currentTarget instanceof HTMLElement) onEnable(event.currentTarget); },
    }, "Enable in Settings");
    return h("p", { class: "banner warning", "data-banner": banner.id }, h("strong", {}, "Note: "), banner.message, action && " ", action);
  }));
}

// The alert is created once per error, never re-rendered, so it is announced exactly once.
// `escapeKey` is false where Escape does something else (inside Settings it closes the overlay).
export function renderError(container: HTMLElement, message: ErrorMessage | undefined, onDismiss: () => void, escapeKey = true) {
  if (!message) {
    container.replaceChildren();
    return;
  }
  container.replaceChildren(h("div", { class: "banner error", role: "alert" },
    h("div", { class: "banner-text" },
      h("strong", {}, message.title),
      h("p", {}, message.detail),
      message.hint && h("p", { class: "muted" }, message.hint),
      message.command && h("code", { class: "command" }, message.command)),
    h("button", { type: "button", class: "control outline", onclick: onDismiss }, "Dismiss", escapeKey && " ", escapeKey && h("kbd", {}, "Esc"))));
}
