import { h } from "../dom";
import { planView, type EnablePlan } from "../view/environments";

// The enable confirmation (D5) as a native modal <dialog>: the browser traps focus, Escape cancels and the
// rest of the page is inert. It resolves true only when the user presses Enable; the caller sends the token.
export function createEnableDialog() {
  const title = h("h2", { id: "enable-title", class: "section-heading" });
  const body = h("div", { id: "enable-body", class: "dialog-lines" });
  const cancel = h("button", { type: "button", class: "control outline" }, "Cancel");
  const accept = h("button", { type: "button", class: "control primary" });
  const element = h("dialog", { id: "enable-confirm", "aria-labelledby": "enable-title", "aria-describedby": "enable-body" },
    title, body, h("div", { class: "row-controls dialog-actions" }, cancel, accept));
  let settle: ((enable: boolean) => void) | undefined;
  let accepted = false;
  let opener: HTMLElement | undefined;

  cancel.addEventListener("click", () => element.close());
  accept.addEventListener("click", () => { accepted = true; element.close(); });
  element.addEventListener("close", () => {
    const done = settle;
    settle = undefined;
    if (opener?.isConnected) opener.focus();
    done?.(accepted);
  });

  function ask(plan: EnablePlan, from: HTMLElement): Promise<boolean> {
    const view = planView(plan);
    title.textContent = view.title;
    body.replaceChildren(...view.lines.map((line) => h("p", { class: "help" }, line)));
    accept.textContent = view.actionLabel;
    accepted = false;
    opener = from;
    return new Promise((resolve) => {
      settle = resolve;
      element.showModal();
    });
  }
  return { element, ask };
}
