// Shared overlay stack, ref-counted body scroll lock, and keyboard focus trap helpers
// used by Modal, ConfirmDialog, CommandPalette, and mobile navigation drawers so
// stacked layers never fight over Escape or corrupt document.body.style.overflow.

const overlayStack: symbol[] = [];
const dialogs = new Map<symbol, HTMLDialogElement>();
const listeners = new Set<() => void>();

export function activeDialog() {
  return Array.from(dialogs.values()).at(-1) ?? null;
}

export function subscribeDialogs(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}
let bodyLockCount = 0;
let savedBodyOverflow = "";

const FOCUSABLE_SELECTOR = [
  "a[href]",
  "button:not([disabled])",
  "input:not([disabled]):not([type='hidden'])",
  "select:not([disabled])",
  "textarea:not([disabled])",
  "[tabindex]:not([tabindex='-1'])",
].join(",");

export function pushOverlay(token: symbol, dialog?: HTMLDialogElement): void {
  overlayStack.push(token);
  if (dialog) {
    dialogs.set(token, dialog);
    listeners.forEach((listener) => listener());
  }
}

export function popOverlay(token: symbol): void {
  const idx = overlayStack.lastIndexOf(token);
  if (idx !== -1) {
    overlayStack.splice(idx, 1);
    if (dialogs.delete(token)) listeners.forEach((listener) => listener());
  }
}

export function isTopOverlay(token: symbol): boolean {
  return overlayStack.length > 0 && overlayStack[overlayStack.length - 1] === token;
}

export function hasOpenOverlay(): boolean {
  return overlayStack.length > 0;
}

export function lockBodyScroll(): void {
  if (bodyLockCount === 0) {
    savedBodyOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
  }
  bodyLockCount += 1;
}

export function unlockBodyScroll(): void {
  bodyLockCount = Math.max(0, bodyLockCount - 1);
  if (bodyLockCount === 0) {
    document.body.style.overflow = savedBodyOverflow;
  }
}

export function getFocusableElements(container: HTMLElement | null): HTMLElement[] {
  if (!container) return [];
  const nodes = Array.from(container.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR));
  return nodes.filter((el) => {
    if (el.hasAttribute("disabled") || el.getAttribute("aria-hidden") === "true") {
      return false;
    }
    const style = window.getComputedStyle(el);
    return style.display !== "none" && style.visibility !== "hidden";
  });
}

export function trapFocusKeyDown(
  e: KeyboardEvent,
  container: HTMLElement | null,
): void {
  if (e.key !== "Tab" || !container) return;
  const focusables = getFocusableElements(container);
  if (focusables.length === 0) {
    e.preventDefault();
    container.focus();
    return;
  }
  const first = focusables[0];
  const last = focusables[focusables.length - 1];
  const active = document.activeElement as HTMLElement | null;
  if (!active || !container.contains(active)) {
    e.preventDefault();
    (e.shiftKey ? last : first).focus();
    return;
  }
  if (e.shiftKey && active === first) {
    e.preventDefault();
    last.focus();
  } else if (!e.shiftKey && active === last) {
    e.preventDefault();
    first.focus();
  }
}
