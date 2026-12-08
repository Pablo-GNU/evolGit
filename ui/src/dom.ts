// Tiny element builder: text only via text nodes, never markup strings (strict CSP, untrusted paths).
export type Child = Node | string | false | null | undefined;
export type Props = Record<string, string | boolean | undefined | ((event: Event) => void)>;

export function h<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  props: Props = {},
  ...children: Child[]
): HTMLElementTagNameMap[K] {
  const element = document.createElement(tag);
  for (const [name, value] of Object.entries(props)) {
    if (typeof value === "function") element.addEventListener(name.slice(2), value);
    else if (value === true) element.setAttribute(name, "");
    else if (typeof value === "string") element.setAttribute(name, value);
  }
  for (const child of children) {
    if (child) element.append(typeof child === "string" ? document.createTextNode(child) : child);
  }
  return element;
}

export function fill(parent: Element, ...children: Child[]): void {
  parent.replaceChildren(...children.filter((child): child is Node | string => Boolean(child)));
}

// The board's terminal glyph (design/evolgit-desktop/01-workbench.html, #i-terminal); createElementNS, never markup strings.
export function terminalIcon(): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  const rect = document.createElementNS(ns, "rect");
  for (const [name, value] of [["x", "1.5"], ["y", "2.5"], ["width", "13"], ["height", "11"], ["rx", "1"]]) rect.setAttribute(name ?? "", value ?? "");
  const path = document.createElementNS(ns, "path");
  path.setAttribute("d", "m4 6 2 2-2 2m4 0h3");
  svg.append(rect, path);
  return svg;
}
