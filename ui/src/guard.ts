// The production write guards of the plan ("Production UI write guards") as design/evolgit-desktop/01-workbench.html
// implements them in window.writeGuard: the input gate (M1), the action cooldown (M2) and the pointer confirmation
// guard (P2/P3). The pieces take their clock and their view of the page as parameters so tests can drive them; the DOM
// glue is installInputGate. Menus and the command palette (and their shield) belong to later rows and are not here.
export const DELAY_MS = 600;
export const PROMPT = "Press again to confirm.";

// ---- M1: block repeated keydown on activatable elements and Space released on a different element ------------------
export interface GateEvent { key: string; repeat: boolean; isComposing: boolean; target: unknown }
export interface GateRelease { key: string; target: unknown }
export interface GateEnvironment {
  // The target is, or is inside, a control that Enter or Space activates.
  activation: (target: unknown) => boolean;
  // Enter in a single-line field of a form, which activates the form's submit button.
  implicitSubmit: (event: GateEvent) => boolean;
  // The element that has focus now.
  focused: () => unknown;
}
type Verdict = "pass" | "stop";

export function createInputGate(env: GateEnvironment) {
  const fresh = new WeakSet<WeakKey>();
  let spaceDownTarget: unknown;
  return {
    keydown(event: GateEvent): Verdict {
      // A second non-repeat keydown without a keyup cannot occur on a physical keyboard: treat it as fresh, so that
      // synthetic input never makes a lost keyup swallow a real press.
      if (!event.repeat) spaceDownTarget = undefined;
      if (!["Enter", " "].includes(event.key) || event.isComposing) return "pass";
      if (event.repeat) return env.activation(event.target) || env.implicitSubmit(event) ? "stop" : "pass";
      if (event.key === " ") spaceDownTarget = event.target;
      if (event.target === env.focused()) fresh.add(event);
      return "pass";
    },
    // Unlike Enter, Space activates on release: it must be released on the element it went down on.
    keyup(event: GateRelease): Verdict {
      const origin = spaceDownTarget;
      spaceDownTarget = undefined;
      return event.key === " " && env.activation(event.target) && origin !== event.target ? "stop" : "pass";
    },
    // Focus left a control, the window lost focus or the page was hidden.
    reset(): void { spaceDownTarget = undefined; },
    // A fresh keydown: not a repeat, and on the focused element.
    fresh: (event: WeakKey): boolean => fresh.has(event),
  };
}

const activatable = 'button, [role="button"], [role^="menuitem"], summary, input:is([type="button"], [type="submit"], [type="checkbox"], [type="radio"]), a';

// The gate on the document, in the capture phase so that nothing below it sees a stopped event.
export function installInputGate(doc: Document, win: Window): ReturnType<typeof createInputGate> {
  const gate = createInputGate({
    activation: (target) => target instanceof Element && target.closest(activatable) !== null,
    implicitSubmit: (event) => event.key === "Enter" && event.target instanceof HTMLInputElement && event.target.form !== null,
    focused: () => doc.activeElement,
  });
  const stop = (event: Event) => { event.preventDefault(); event.stopImmediatePropagation(); };
  doc.addEventListener("keydown", (event) => { if (gate.keydown(event) === "stop") stop(event); }, true);
  doc.addEventListener("keyup", (event) => { if (gate.keyup(event) === "stop") stop(event); }, true);
  // Capture focus leaving a control, including moves into a dialog or another document.
  doc.addEventListener("blur", () => gate.reset(), true);
  win.addEventListener("blur", () => gate.reset());
  doc.addEventListener("visibilitychange", () => gate.reset());
  return gate;
}

// ---- M2: after a failure, conflict or refusal the same repository tab + object + action waits 600 ms -----------------
export type CooldownKey = readonly [tab: string, id: string];

export function createCooldown(now: () => number = () => performance.now()) {
  const expiry = new Map<string, Map<string, number>>();
  return {
    key: (tab: string, object: unknown, action: string): CooldownKey => [tab, JSON.stringify([object, action])],
    arm([tab, id]: CooldownKey, ms: number = DELAY_MS): void {
      let entries = expiry.get(tab);
      if (!entries) expiry.set(tab, (entries = new Map()));
      entries.set(id, now() + ms);
    },
    blocked([tab, id]: CooldownKey): boolean {
      const entries = expiry.get(tab);
      const until = entries?.get(id);
      if (until === undefined) return false;
      if (now() >= until) {
        entries?.delete(id);
        return false;
      }
      return true;
    },
  };
}

// ---- P2/P3: pointer confirmation of a destructive or overwriting action is guarded for 600 ms -----------------------
export interface ClickLike { detail: number; preventDefault(): void }
export interface HintScope { querySelector(selector: string): { textContent: string | null } | null }

export function createConfirmations(now: () => number = () => performance.now()) {
  const armed = new WeakMap<WeakKey, number>();
  const region = (scope: HintScope | undefined) => scope?.querySelector("[data-confirm-hint]") ?? null;
  return {
    // Start the guard; the hint left by an earlier attempt is cleared.
    arm(target: WeakKey, scope?: HintScope): void {
      armed.set(target, now() + DELAY_MS);
      const hint = region(scope);
      if (hint) hint.textContent = "";
    },
    // A pointer click (detail > 0) before the guard ends does not confirm. The prompt goes to the target's own polite region
    // on every attempt, with a zero-width mark that alternates so that consecutive attempts are spoken again.
    confirm(event: ClickLike, target: WeakKey, scope: HintScope): boolean {
      const until = armed.get(target);
      if (!(event.detail > 0 && until !== undefined && now() < until)) return true;
      const hint = region(scope);
      if (hint) hint.textContent = hint.textContent === PROMPT ? `${PROMPT}​` : PROMPT;
      event.preventDefault();
      return false;
    },
  };
}

export function createWriteGuard() {
  return { cooldown: createCooldown(), confirmations: createConfirmations() };
}
export type WriteGuard = ReturnType<typeof createWriteGuard> & { fresh: (event: WeakKey) => boolean };
