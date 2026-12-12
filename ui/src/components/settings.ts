import { closeIcon, gitIcon, h, settingsIcon, terminalIcon } from "../dom";

// The Settings overlay of design/evolgit-desktop/02-settings.html: a modal <dialog> with the fixed header and
// category rail, and a content column that owns its scroll. Two categories exist so far: "Git", which holds only the
// Commits group, and "SSH & Environments"; the other categories and groups are not built.
export function createSettings(deps: { section: HTMLElement; git: HTMLElement; onOpen: () => void }) {
  const close = h("button", {
    type: "button", class: "close", id: "close-settings", "aria-label": "Close Settings", "aria-keyshortcuts": "Escape",
    title: "Close (Esc)", onclick: () => hide(),
  }, closeIcon());
  const gitSection = h("section", { id: "git", class: "settings-section", "aria-labelledby": "git-title", hidden: true },
    h("h2", { class: "section-heading", id: "git-title" }, "Git"), deps.git);
  const gitCategory = h("button", { type: "button", "aria-controls": "git" }, gitIcon(), "Git");
  const sshCategory = h("button", { type: "button", "aria-controls": "ssh-environments", "aria-current": "true" }, terminalIcon(), "SSH & Environments");
  const categories = [[gitCategory, gitSection], [sshCategory, deps.section]] as const;
  const content = h("div", { class: "settings-content", tabindex: "0" }, gitSection, deps.section);
  // One category shows at a time, as the board's selectCategory; the content scrolls back to its top.
  function select(chosen: HTMLElement) {
    for (const [button, section] of categories) {
      const active = button === chosen;
      if (active) button.setAttribute("aria-current", "true"); else button.removeAttribute("aria-current");
      section.hidden = !active;
    }
    content.scrollTop = 0;
  }
  for (const [button] of categories) button.addEventListener("click", () => select(button));
  select(sshCategory);
  const current = () => categories.find(([button]) => button.hasAttribute("aria-current"))?.[0] ?? sshCategory;
  const element = h("dialog", { id: "settings", "aria-labelledby": "settings-title" },
    h("div", { class: "settings-frame" },
      h("header", { class: "settings-header" },
        h("h2", { class: "settings-title", id: "settings-title" }, settingsIcon(), "Settings"), close),
      h("div", { class: "settings-body" },
        h("nav", { class: "category-rail", "aria-label": "Settings sections" }, gitCategory, sshCategory), content)));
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
    // The note that offers to enable a distribution lands on SSH & Environments; otherwise the last category stays.
    if (focusHeading) select(sshCategory);
    current().focus({ preventScroll: true });
    deps.onOpen();
    if (focusHeading) deps.section.querySelector<HTMLElement>("#wsl-distributions")?.focus({ preventScroll: true });
  }
  return {
    element,
    open: show,
    toggle(from: HTMLElement) { if (element.open) hide(); else show(from); },
  };
}
