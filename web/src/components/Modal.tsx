import {
  useEffect,
  useId,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react";
import { createPortal } from "react-dom";
import { AlertCircle, X } from "lucide-react";
import { useI18n } from "../i18n";
import { popOverlay, pushOverlay } from "./overlayManager";

export type ModalSize = "sm" | "md" | "lg" | "xl";

interface ModalProps {
  open: boolean;
  onClose: () => void;
  title: string;
  subtitle?: string;
  size?: ModalSize;
  footer?: ReactNode;
  error?: string;
  children: ReactNode;
  closeOnBackdrop?: boolean;
  closeOnEscape?: boolean;
  zIndexClass?: string;
  role?: "dialog" | "alertdialog";
  descriptionId?: string;
  initialFocusRef?: RefObject<HTMLElement | null>;
}

const SIZE_CLASSES: Record<ModalSize, string> = {
  sm: "max-w-md",
  md: "max-w-lg",
  lg: "max-w-2xl",
  xl: "max-w-4xl",
};

let cachedDisplayTransitionSupport: boolean | undefined;

function canTransitionDisplay(): boolean {
  if (cachedDisplayTransitionSupport !== undefined) {
    return cachedDisplayTransitionSupport;
  }
  if (
    typeof window === "undefined" ||
    !window.CSS?.supports?.("transition-behavior", "allow-discrete") ||
    !document.body
  ) {
    return false;
  }
  const probe = document.createElement("div");
  probe.style.cssText =
    "transition: display 1s allow-discrete !important; display: block;";
  document.body.appendChild(probe);
  window.getComputedStyle(probe).display;
  probe.style.display = "none";
  cachedDisplayTransitionSupport =
    window.getComputedStyle(probe).display === "block";
  probe.remove();
  return cachedDisplayTransitionSupport;
}

function supportsTopLayerExit(): boolean {
  return (
    typeof window !== "undefined" &&
    Boolean(window.CSS?.supports?.("overlay", "auto")) &&
    canTransitionDisplay()
  );
}

function isOutsideRect(
  e: PointerEvent,
  el: HTMLElement,
): boolean {
  const r = el.getBoundingClientRect();
  return (
    e.clientX < r.left ||
    e.clientX > r.right ||
    e.clientY < r.top ||
    e.clientY > r.bottom
  );
}

export function Modal({
  open,
  onClose,
  title,
  subtitle,
  size = "md",
  footer,
  error,
  children,
  closeOnBackdrop = true,
  closeOnEscape = true,
  role = "dialog",
  descriptionId,
  initialFocusRef,
}: ModalProps) {
  const { t } = useI18n();
  const titleId = useId();
  const subtitleId = useId();
  const [rendered, setRendered] = useState(open);
  const dialogRef = useRef<HTMLDialogElement>(null);
  const onCloseRef = useRef(onClose);
  const closeOnEscapeRef = useRef(closeOnEscape);
  const closeOnBackdropRef = useRef(closeOnBackdrop);
  onCloseRef.current = onClose;
  closeOnEscapeRef.current = closeOnEscape;
  closeOnBackdropRef.current = closeOnBackdrop;

  useEffect(() => {
    if (open) setRendered(true);
  }, [open]);

  // Synchronize native top-layer <dialog> lifecycle with smooth entry & exit transitions
  useEffect(() => {
    if (!rendered) return;
    const dialog = dialogRef.current;
    if (!dialog) return;

    let cancelled = false;

    if (open) {
      const token = Symbol("modal");
      pushOverlay(token, dialog);
      dialog.removeAttribute("data-closing");
      if (!dialog.open) {
        dialog.showModal();
      }

      const focusTimer = window.requestAnimationFrame(() => {
        if (cancelled) return;
        if (
          initialFocusRef?.current &&
          dialog.contains(initialFocusRef.current)
        ) {
          initialFocusRef.current.focus();
        }
      });

      const onCancel = (e: Event) => {
        e.preventDefault();
        if (closeOnEscapeRef.current) {
          onCloseRef.current();
        }
      };

      const nativeClosedBy = "closedBy" in HTMLDialogElement.prototype;
      let pressedOutside = false;
      const onPointerDown = (e: PointerEvent) => {
        if (nativeClosedBy || !closeOnBackdropRef.current) {
          pressedOutside = false;
          return;
        }
        pressedOutside = isOutsideRect(e, dialog);
      };
      const onPointerUp = (e: PointerEvent) => {
        if (
          !nativeClosedBy &&
          closeOnBackdropRef.current &&
          pressedOutside &&
          isOutsideRect(e, dialog)
        ) {
          onCloseRef.current();
        }
        pressedOutside = false;
      };

      dialog.addEventListener("cancel", onCancel);
      dialog.addEventListener("pointerdown", onPointerDown);
      dialog.addEventListener("pointerup", onPointerUp);

      return () => {
        cancelled = true;
        window.cancelAnimationFrame(focusTimer);
        dialog.removeEventListener("cancel", onCancel);
        dialog.removeEventListener("pointerdown", onPointerDown);
        dialog.removeEventListener("pointerup", onPointerUp);
        popOverlay(token);
      };
    }

    // Play exit animation smoothly before closing & unmounting
    const finishExit = async () => {
      if (!dialog.open) {
        if (!cancelled) setRendered(false);
        return;
      }

      const waitAnims = async () => {
        const anims =
          typeof dialog.getAnimations === "function"
            ? dialog.getAnimations({ subtree: true })
            : [];
        if (anims.length > 0) {
          await Promise.race([
            Promise.allSettled(anims.map((a) => a.finished)),
            new Promise((r) => window.setTimeout(r, 260)),
          ]);
        }
      };

      if (supportsTopLayerExit()) {
        dialog.close();
        await waitAnims();
      } else {
        dialog.setAttribute("data-closing", "");
        await waitAnims();
        if (cancelled) return;
        dialog.removeAttribute("data-closing");
        if (dialog.open) dialog.close();
      }

      if (!cancelled) {
        setRendered(false);
      }
    };

    void finishExit();

    return () => {
      cancelled = true;
    };
  }, [open, rendered, initialFocusRef]);

  if (!rendered) return null;

  const describedBy = descriptionId ?? (subtitle ? subtitleId : undefined);
  const closedByValue = closeOnBackdrop
    ? "any"
    : closeOnEscape
      ? "closerequest"
      : "none";

  const dialogNode = (
    <dialog
      ref={dialogRef}
      {...({ closedby: closedByValue } as Record<string, string>)}
      role={role === "alertdialog" ? "alertdialog" : undefined}
      aria-labelledby={titleId}
      aria-describedby={describedBy}
      className={`rd-dialog w-full outline-none ${SIZE_CLASSES[size]}`}
    >
      <div className="surface-elevated flex max-h-[90dvh] w-full flex-col overflow-hidden rounded-xl border border-[var(--border-strong)] bg-[var(--surface-1)]">
        <div className="flex items-start justify-between gap-4 border-b border-[var(--border-subtle)] px-5 py-4">
          <div className="min-w-0">
            <h2 id={titleId} className="truncate text-[17px] font-semibold tracking-[-0.02em] text-slate-100">
              {title}
            </h2>
            {subtitle && (
              <p id={subtitleId} className="mt-0.5 text-[13px] text-slate-400">
                {subtitle}
              </p>
            )}
          </div>
          <button
            type="button"
            onClick={onClose}
            className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg text-slate-400 transition-colors hover:bg-slate-800 hover:text-slate-100"
            aria-label={t("common.closeModal")}
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        </div>

        <div data-rd-notifications="" className="max-h-[25dvh] overflow-y-auto empty:hidden" />
        {error && (
          <div
            role="alert"
            className="flex max-h-32 items-start gap-2.5 overflow-auto border-b border-rose-500/30 bg-rose-500/10 px-5 py-3 text-[13px] leading-5 break-words text-rose-200"
          >
            <AlertCircle className="mt-0.5 h-4 w-4 shrink-0 text-rose-400" aria-hidden="true" />
            <span className="min-w-0 flex-1">{error}</span>
          </div>
        )}
        <div className="flex-1 overflow-y-auto px-5 py-4">{children}</div>

        {footer && (
          <div className="flex flex-wrap items-center justify-end gap-2.5 border-t border-slate-800 bg-slate-900/95 px-5 py-3.5">
            {footer}
          </div>
        )}
      </div>
    </dialog>
  );

  return typeof document !== "undefined"
    ? createPortal(dialogNode, document.body)
    : dialogNode;
}
