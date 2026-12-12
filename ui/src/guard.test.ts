import { describe, expect, it, vi } from "vitest";
import { createCooldown, createConfirmations, createInputGate, DELAY_MS, PROMPT, type GateEvent } from "./guard";

// The guards of design/evolgit-desktop/01-workbench.html (window.writeGuard): the input gate (M1), the action
// cooldown (M2) and the pointer confirmation guard (P2/P3), here with a clock and an environment that tests drive.
describe("the delay is the board's", () => {
  it("is 600 ms and the prompt is the board's sentence", () => {
    expect(DELAY_MS).toBe(600);
    expect(PROMPT).toBe("Press again to confirm.");
  });
});

describe("input gate (M1)", () => {
  const button = { id: "button" };
  const other = { id: "other" };
  const field = { id: "field", form: true };
  const text = { id: "textarea" };
  let focused: unknown = button;
  const gate = createInputGate({
    activation: (target) => target === button || target === other,
    implicitSubmit: (press) => press.key === "Enter" && press.target === field,
    focused: () => focused,
  });
  const press = (over: Partial<GateEvent>): GateEvent => ({ key: "Enter", repeat: false, isComposing: false, target: button, ...over });

  it("lets a fresh Enter on the focused control through, and knows it is fresh", () => {
    focused = button;
    const event = press({});
    expect(gate.keydown(event)).toBe("pass");
    expect(gate.fresh(event)).toBe(true);
  });
  it("a press that is not on the focused element passes but is not fresh", () => {
    focused = other;
    const event = press({});
    expect(gate.keydown(event)).toBe("pass");
    expect(gate.fresh(event)).toBe(false);
  });
  it("stops a repeated Enter or Space on an activatable control", () => {
    focused = button;
    expect(gate.keydown(press({ repeat: true }))).toBe("stop");
    expect(gate.keydown(press({ key: " ", repeat: true }))).toBe("stop");
  });
  it("stops a repeated Enter in a single-line field of a form (implicit submit), not in a textarea", () => {
    expect(gate.keydown(press({ repeat: true, target: field }))).toBe("stop");
    expect(gate.keydown(press({ repeat: true, target: text }))).toBe("pass");
  });
  it("a repeated event is never fresh", () => {
    const event = press({ repeat: true, target: text });
    gate.keydown(event);
    expect(gate.fresh(event)).toBe(false);
  });
  it("ignores other keys and composition", () => {
    expect(gate.keydown(press({ key: "a", repeat: true }))).toBe("pass");
    expect(gate.keydown(press({ repeat: true, isComposing: true }))).toBe("pass");
  });
  it("stops a Space released on another element than the one it went down on, and lets the same one through", () => {
    focused = button;
    gate.keydown(press({ key: " " }));
    expect(gate.keyup({ key: " ", target: other })).toBe("stop");
    gate.keydown(press({ key: " " }));
    expect(gate.keyup({ key: " ", target: button })).toBe("pass");
  });
  it("a Space release with no known press (lost focus, another window) is stopped too, and an Enter release never is", () => {
    gate.reset();
    expect(gate.keyup({ key: " ", target: button })).toBe("stop");
    expect(gate.keyup({ key: "Enter", target: other })).toBe("pass");
  });
  it("a second press without a release counts as fresh: the origin is the latest one", () => {
    focused = button;
    gate.keydown(press({ key: " ", target: other }));
    gate.keydown(press({ key: " ", target: button }));
    expect(gate.keyup({ key: " ", target: button })).toBe("pass");
  });
  it("forgets the press when focus leaves", () => {
    focused = button;
    gate.keydown(press({ key: " " }));
    gate.reset();
    expect(gate.keyup({ key: " ", target: button })).toBe("stop");
  });
  it("a release on something that is not activatable is not its business", () => {
    gate.keydown(press({ key: " " }));
    expect(gate.keyup({ key: " ", target: text })).toBe("pass");
  });
});

describe("action cooldown (M2)", () => {
  const clock = { now: 1000 };
  const cooldown = createCooldown(() => clock.now);
  const target = cooldown.key("repo-1", "feature/x", "commit");

  it("is not blocked until armed, then blocked for 600 ms: 599 ms still blocked, 600 ms free", () => {
    clock.now = 1000;
    expect(cooldown.blocked(target)).toBe(false);
    cooldown.arm(target);
    expect(cooldown.blocked(target)).toBe(true);
    clock.now = 1000 + 599;
    expect(cooldown.blocked(target)).toBe(true);
    clock.now = 1000 + 600;
    expect(cooldown.blocked(target)).toBe(false);
    expect(cooldown.blocked(target)).toBe(false);
  });
  it("keys the cooldown by repository tab, object and action, and nothing else", () => {
    clock.now = 5000;
    cooldown.arm(target);
    expect(cooldown.blocked(cooldown.key("repo-1", "feature/x", "commit"))).toBe(true);
    expect(cooldown.blocked(cooldown.key("repo-2", "feature/x", "commit"))).toBe(false);
    expect(cooldown.blocked(cooldown.key("repo-1", "feature/y", "commit"))).toBe(false);
    expect(cooldown.blocked(cooldown.key("repo-1", "feature/x", "amend"))).toBe(false);
  });
  it("blocks again from a later failure, and a custom length is honoured", () => {
    clock.now = 9000;
    cooldown.arm(target, 100);
    clock.now = 9099;
    expect(cooldown.blocked(target)).toBe(true);
    clock.now = 9100;
    expect(cooldown.blocked(target)).toBe(false);
    cooldown.arm(target);
    expect(cooldown.blocked(target)).toBe(true);
  });
  it("reads the clock at the moment of the question, so a pinned clock gives exact boundaries", () => {
    const now = vi.fn(() => 0);
    const pinned = createCooldown(now);
    const k = pinned.key("t", "o", "a");
    pinned.arm(k);
    now.mockReturnValue(599.9);
    expect(pinned.blocked(k)).toBe(true);
    now.mockReturnValue(600);
    expect(pinned.blocked(k)).toBe(false);
  });
});

describe("pointer confirmation guard (P2/P3)", () => {
  const clock = { now: 0 };
  const confirmations = createConfirmations(() => clock.now);
  const region = { textContent: "" as string | null };
  const scope = { querySelector: (selector: string) => (selector === "[data-confirm-hint]" ? region : null) };
  const target = {};
  const click = (detail: number) => ({ detail, preventDefault: vi.fn() });

  it("lets everything through until armed", () => {
    const event = click(1);
    expect(confirmations.confirm(event, target, scope)).toBe(true);
    expect(event.preventDefault).not.toHaveBeenCalled();
  });
  it("refuses a pointer click within 600 ms of arming, announcing the prompt, and alternates the text so each one is spoken", () => {
    clock.now = 100;
    confirmations.arm(target);
    const first = click(1);
    expect(confirmations.confirm(first, target, scope)).toBe(false);
    expect(first.preventDefault).toHaveBeenCalled();
    expect(region.textContent).toBe(PROMPT);
    expect(confirmations.confirm(click(1), target, scope)).toBe(false);
    expect(region.textContent).toBe(`${PROMPT}​`);
    expect(confirmations.confirm(click(2), target, scope)).toBe(false);
    expect(region.textContent).toBe(PROMPT);
  });
  it("accepts a keyboard activation at once (a click without a pointer has detail 0)", () => {
    clock.now = 100;
    confirmations.arm(target);
    const event = click(0);
    expect(confirmations.confirm(event, target, scope)).toBe(true);
    expect(event.preventDefault).not.toHaveBeenCalled();
  });
  it("accepts a pointer click from 600 ms on, and refuses one at 599 ms", () => {
    clock.now = 1000;
    confirmations.arm(target);
    clock.now = 1599;
    expect(confirmations.confirm(click(1), target, scope)).toBe(false);
    clock.now = 1600;
    expect(confirmations.confirm(click(1), target, scope)).toBe(true);
  });
  it("arming clears the last hint, and guards each target on its own", () => {
    clock.now = 2000;
    confirmations.arm(target);
    confirmations.confirm(click(1), target, scope);
    expect(region.textContent).toBe(PROMPT);
    confirmations.arm(target, scope);
    expect(region.textContent).toBe("");
    expect(confirmations.confirm(click(1), {}, scope)).toBe(true);
  });
  it("still refuses when the scope has no hint region", () => {
    clock.now = 3000;
    const bare = {};
    confirmations.arm(bare);
    expect(confirmations.confirm(click(1), bare, { querySelector: () => null })).toBe(false);
  });
  it("arm accepts a scope to clear its hint right away", () => {
    region.textContent = PROMPT;
    confirmations.arm(target, scope);
    expect(region.textContent).toBe("");
  });
});
