import { listNavigation } from "../view/navigation";

// One tab stop per list: the item with tabindex=0; arrows/Home/End move focus (no wrap).
export function rovingList(container: HTMLElement, itemSelector: string, onEnter?: (item: HTMLElement) => void) {
  const items = () => [...container.querySelectorAll<HTMLElement>(itemSelector)];
  function setStop(stop: HTMLElement | undefined) {
    for (const item of items()) item.tabIndex = item === stop ? 0 : -1;
  }
  container.addEventListener("focusin", (event) => {
    const target = event.target;
    if (target instanceof HTMLElement && target.matches(itemSelector)) setStop(target);
  });
  container.addEventListener("keydown", (event) => {
    const target = event.target;
    if (!(target instanceof HTMLElement) || !target.matches(itemSelector)) return;
    if (onEnter && (event.key === "Enter" || event.key === " ")) {
      event.preventDefault();
      onEnter(target);
      return;
    }
    const list = items();
    const next = listNavigation(event.key, list.indexOf(target), list.length);
    if (next === undefined) return;
    event.preventDefault();
    list[next]?.focus();
  });
  return { sync: (preferred?: HTMLElement) => setStop(preferred ?? items()[0]) };
}
