import { h } from "../dom";
import type { ErrorMessage, LocationBanner } from "../view/messages";

export function renderLocationBanners(container: HTMLElement, banners: LocationBanner[]) {
  container.replaceChildren(...banners.map((banner) =>
    h("p", { class: "banner warning", "data-banner": banner.id }, h("strong", {}, "Note: "), banner.message)));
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
