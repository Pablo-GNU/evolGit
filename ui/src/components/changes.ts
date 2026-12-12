import { h } from "../dom";
import { PAGE_SIZE, windowRows, type SectionId, type StatusRow, type StatusSection } from "../view/status";
import { rovingList } from "./roving";

const row = (item: StatusRow) =>
  h("li", { class: "row", tabindex: "-1", "data-key": item.key, title: item.text },
    h("span", { class: `letter letter-${item.letter === "?" ? "untracked" : item.letter}`, "aria-hidden": "true" }, item.letter),
    h("span", { class: "change-label" }, item.label),
    h("span", { class: "path mono" }, item.text));

// Changed-file lists for the selected worktree: one tab stop across all sections, windowed by count.
export function createChanges() {
  const element = h("div", { class: "changes" });
  const roving = rovingList(element, ".row");
  const limits = new Map<SectionId, number>();

  function renderSection(section: StatusSection): HTMLElement {
    const limit = limits.get(section.id) ?? PAGE_SIZE;
    const page = windowRows(section.rows, limit);
    const heading = `heading-${section.id}`;
    const more = page.moreLabel && h("button", {
      type: "button", class: "control outline more", title: page.moreDescription,
      "aria-label": `${page.moreLabel} ${section.title.toLowerCase()}`,
      onclick: () => {
        limits.set(section.id, page.nextLimit);
        const next = renderSection(section);
        document.getElementById(`section-${section.id}`)?.replaceWith(next);
        const focus = next.querySelectorAll<HTMLElement>(".row")[limit];
        roving.sync(focus);
        focus?.focus();
      },
    }, page.moreLabel);
    return h("section", { class: `section section-${section.id}`, id: `section-${section.id}`, "aria-labelledby": heading },
      h("h3", { id: heading }, section.title, " ", h("span", { class: "count" }, String(section.count))),
      h("ul", { class: "rows" }, ...page.rows.map(row)),
      more);
  }

  function render(sections: StatusSection[]) {
    limits.clear();
    element.replaceChildren(...sections.map(renderSection));
    roving.sync();
  }
  return { element, render };
}
