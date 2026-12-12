import { h } from "../dom";
import { planView, type ConfirmPurpose, type EnablePlan } from "../view/environments";

// The confirmation (D5) as the board's modal <dialog> with a method=dialog form (#fixture-confirm): the browser
// traps focus, Escape cancels and the rest of the page is inert. It resolves true only when the user presses
// Confirm; the caller then sends the plan's token.
export function createEnableDialog() {
  const title = h("h2", { id: "enable-title", class: "section-heading" });
  const description = h("p", { id: "enable-description", class: "help" });
  const accept = h("button", { class: "action", id: "enable-accept", value: "confirm" });
  const element = h("dialog", { id: "enable-confirm", "aria-labelledby": "enable-title", "aria-describedby": "enable-description" },
    h("form", { method: "dialog" }, title, description,
      h("div", { class: "row-controls" }, h("button", { class: "action", value: "cancel" }, "Cancel"), accept)));
  let settle: ((confirmed: boolean) => void) | undefined;
  let opener: HTMLElement | undefined;

  element.addEventListener("close", () => {
    const done = settle;
    settle = undefined;
    if (opener?.isConnected) opener.focus();
    done?.(element.returnValue === "confirm");
  });

  function ask(plan: EnablePlan, purpose: ConfirmPurpose, from: HTMLElement): Promise<boolean> {
    const view = planView(plan, purpose);
    title.textContent = view.title;
    description.textContent = view.description;
    accept.textContent = view.actionLabel;
    element.returnValue = "cancel";
    opener = from;
    return new Promise((resolve) => {
      settle = resolve;
      element.showModal();
    });
  }
  return { element, ask };
}
