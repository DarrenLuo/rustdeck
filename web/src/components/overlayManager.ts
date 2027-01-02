// Minimal top-layer overlay registry used by native <dialog> modals,
// CommandPalette, and mobile navigation drawers so ToastProvider renders
// inside the active top-layer dialog and Ctrl+K yields when a modal is open.

const dialogs = new Map<symbol, HTMLDialogElement>();
const listeners = new Set<() => void>();

export function activeDialog(): HTMLDialogElement | null {
  return Array.from(dialogs.values()).at(-1) ?? null;
}

export function subscribeDialogs(listener: () => void): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function pushOverlay(token: symbol, dialog: HTMLDialogElement): void {
  dialogs.set(token, dialog);
  listeners.forEach((listener) => listener());
}

export function popOverlay(token: symbol): void {
  if (dialogs.delete(token)) {
    listeners.forEach((listener) => listener());
  }
}

export function hasOpenOverlay(): boolean {
  return dialogs.size > 0;
}

export function isOutsideRect(e: PointerEvent, el: HTMLElement): boolean {
  const r = el.getBoundingClientRect();
  return (
    e.clientX < r.left ||
    e.clientX > r.right ||
    e.clientY < r.top ||
    e.clientY > r.bottom
  );
}
