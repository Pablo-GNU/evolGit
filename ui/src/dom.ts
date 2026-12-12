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

// The board's 16x16 line icons (design/evolgit-desktop/*.html); createElementNS, never markup strings.
export function icon(path: string, rect?: Record<string, string>, tag: "rect" | "circle" = "rect"): SVGSVGElement {
  const ns = "http://www.w3.org/2000/svg";
  const svg = document.createElementNS(ns, "svg");
  svg.setAttribute("class", "icon");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  if (rect) {
    const shape = document.createElementNS(ns, tag);
    for (const [name, value] of Object.entries(rect)) shape.setAttribute(name, value);
    svg.append(shape);
  }
  const line = document.createElementNS(ns, "path");
  line.setAttribute("d", path);
  svg.append(line);
  return svg;
}

const box = { x: "1.5", y: "2.5", width: "13", height: "11", rx: "1" };
export const terminalIcon = () => icon("m4 6 2 2-2 2m4 0h3", box);
export const settingsIcon = () => icon("M2 4h12M2 8h12M2 12h12M5 2.5v3m6 1v3m-5 1v3");
export const checkIcon = () => icon("m3 8 3 3 7-7");
export const infoIcon = () => icon("M8 7.5v3.5M8 5h.01", { cx: "8", cy: "8", r: "6" }, "circle");
export const alertIcon = () => icon("m8 2 6 11H2Zm0 4v3m0 2h.01");
export const closeIcon = () => icon("m4 4 8 8m0-8-8 8");
// The board's #i-folder and #i-repo: the Open control and a Recent repository's row.
export const folderIcon = () => icon("M2 4h5l1.5 1.5H14v7H2z");
// The board's #i-download: the Clone control and the Clone dialog's title.
export const downloadIcon = () => icon("M8 2v8m-3-3 3 3 3-3M2 10v4h12v-4");
export const repoIcon = () => icon("M4 2h10v10H4a1.5 1.5 0 1 0 0 3h10M4 2a1.5 1.5 0 0 0-1.5 1.5v10M6 5h5m-5 3h3");

// The board's Git category icon: three nodes and the branch line between them.
export function gitIcon(): SVGSVGElement {
  const svg = icon("M4 4.5v7m0-3.5h4a4 4 0 0 0 3.8-2.5");
  const ns = "http://www.w3.org/2000/svg";
  for (const [cx, cy] of [["4", "3"], ["4", "13"], ["12", "4"]] as const) {
    const node = document.createElementNS(ns, "circle");
    node.setAttribute("cx", cx);
    node.setAttribute("cy", cy);
    node.setAttribute("r", "1.5");
    svg.insertBefore(node, svg.lastChild);
  }
  return svg;
}
