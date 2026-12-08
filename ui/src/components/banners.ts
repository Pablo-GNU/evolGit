import { h } from "../dom";
import type { ErrorMessage, LocationBanner } from "../view/messages";

// A note may offer "Enable <distro>" (D8 2): it opens the same confirmation as the environments view, from this button.
export function renderLocationBanners(
  container: HTMLElement,
  banners: LocationBanner[],
  onEnable: (distro: string, opener: HTMLElement) => void,
) {
  container.replaceChildren(...banners.map((banner) => {
    const { enable } = banner;
    const action = enable !== undefined && h("button", {
      type: "button", class: "control outline note-action", "data-enable": enable,
      onclick: (event: Event) => { if (event.currentTarget instanceof HTMLElement) onEnable(enable, event.currentTarget); },
    }, `Enable ${enable}`);
    return h("p", { class: "banner warning", "data-banner": banner.id }, h("strong", {}, "Note: "), banner.message, action && " ", action);
  }));
}

// The alert is created once per error, never re-rendered, so it is announced exactly once.
export function renderError(container: HTMLElement, message: ErrorMessage | undefined, onDismiss: () => void) {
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
    h("button", { type: "button", class: "control outline", onclick: onDismiss }, "Dismiss ", h("kbd", {}, "Esc"))));
}
