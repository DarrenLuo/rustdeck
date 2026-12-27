import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { activeDialog, subscribeDialogs } from "./overlayManager";
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";
import { useI18n } from "../i18n";

export type ToastType = "success" | "error" | "warning" | "info";

interface ToastItem {
  id: number;
  message: string;
  type: ToastType;
  durationMs: number;
}

interface ToastContextValue {
  showToast: (message: string, type?: ToastType) => void;
}

const ToastContext = createContext<ToastContextValue | null>(null);

let toastSeq = 1;

const TOAST_STYLES: Record<
  ToastType,
  { border: string; iconColor: string; Icon: typeof CheckCircle2 }
> = {
  success: {
    border: "border-emerald-500/35 bg-slate-900/95 text-slate-100",
    iconColor: "text-emerald-400",
    Icon: CheckCircle2,
  },
  error: {
    border: "border-rose-500/40 bg-slate-900/95 text-slate-100",
    iconColor: "text-rose-400",
    Icon: XCircle,
  },
  warning: {
    border: "border-amber-500/40 bg-slate-900/95 text-slate-100",
    iconColor: "text-amber-400",
    Icon: AlertTriangle,
  },
  info: {
    border: "border-blue-500/35 bg-slate-900/95 text-slate-100",
    iconColor: "text-blue-400",
    Icon: Info,
  },
};

export function ToastProvider({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const dialog = useSyncExternalStore(subscribeDialogs, activeDialog, () => null);
  const [toasts, setToasts] = useState<ToastItem[]>([]);
  const timersRef = useRef<Map<number, { timerId: number; startedAt: number; remaining: number }>>(
    new Map(),
  );

  const removeToast = useCallback((id: number) => {
    const rec = timersRef.current.get(id);
    if (rec) {
      window.clearTimeout(rec.timerId);
      timersRef.current.delete(id);
    }
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const scheduleTimer = useCallback(
    (id: number, delayMs: number) => {
      const existing = timersRef.current.get(id);
      if (existing) {
        window.clearTimeout(existing.timerId);
      }
      const timerId = window.setTimeout(() => removeToast(id), delayMs);
      timersRef.current.set(id, {
        timerId,
        startedAt: Date.now(),
        remaining: delayMs,
      });
    },
    [removeToast],
  );

  const pauseTimer = useCallback((id: number) => {
    const rec = timersRef.current.get(id);
    if (!rec) return;
    window.clearTimeout(rec.timerId);
    const elapsed = Date.now() - rec.startedAt;
    rec.remaining = Math.max(800, rec.remaining - elapsed);
  }, []);

  const resumeTimer = useCallback(
    (id: number) => {
      const rec = timersRef.current.get(id);
      if (!rec) return;
      scheduleTimer(id, rec.remaining);
    },
    [scheduleTimer],
  );

  useEffect(() => {
    const timers = timersRef.current;
    return () => {
      for (const rec of timers.values()) {
        window.clearTimeout(rec.timerId);
      }
      timers.clear();
    };
  }, []);

  const showToast = useCallback(
    (message: string, type: ToastType = "info") => {
      const id = toastSeq++;
      const durationMs = type === "error" ? 5000 : message.length > 60 ? 4500 : 3400;
      setToasts((prev) => {
        const next = [...prev.slice(-4), { id, message, type, durationMs }];
        const keepIds = new Set(next.map((item) => item.id));
        for (const [tid, rec] of timersRef.current.entries()) {
          if (!keepIds.has(tid)) {
            window.clearTimeout(rec.timerId);
            timersRef.current.delete(tid);
          }
        }
        return next;
      });
      scheduleTimer(id, durationMs);
    },
    [scheduleTimer],
  );

  const value = useMemo(() => ({ showToast }), [showToast]);

  // Reserve space inside the active dialog so alerts never cover its actions.
  const slot = dialog?.querySelector("[data-rd-notifications]");
  const notifications = (
    <div
      className={slot
        ? "flex flex-col gap-2 px-5 py-2"
        : "pointer-events-none fixed inset-x-4 bottom-4 z-[90] flex flex-col gap-2.5 sm:left-auto sm:right-5 sm:bottom-5 sm:w-full sm:max-w-sm"}
    >
      {toasts.map((toast) => {
        const { border, iconColor, Icon } = TOAST_STYLES[toast.type];
        const isAlert = toast.type === "error";
        return (
          <div
            key={toast.id}
            role={isAlert ? "alert" : "status"}
            aria-live={isAlert ? "assertive" : "polite"}
            onMouseEnter={() => pauseTimer(toast.id)}
            onMouseLeave={() => resumeTimer(toast.id)}
            onFocus={() => pauseTimer(toast.id)}
            onBlur={() => resumeTimer(toast.id)}
            className={`animate-toast-in surface-elevated pointer-events-auto flex items-start gap-2.5 rounded-xl border px-3.5 py-3 backdrop-blur-md ${border}`}
          >
            <Icon className={`mt-0.5 h-4 w-4 shrink-0 ${iconColor}`} aria-hidden="true" />
            <p className="min-w-0 flex-1 text-sm leading-5 text-slate-100">
              {toast.message}
            </p>
            <button
              type="button"
              onClick={() => removeToast(toast.id)}
              className="-my-1 -mr-1 flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-slate-400 transition hover:bg-slate-800 hover:text-slate-100"
              aria-label={t("common.closeNotification")}
            >
              <X className="h-3.5 w-3.5" aria-hidden="true" />
            </button>
          </div>
        );
      })}
    </div>
  );

  return (
    <ToastContext.Provider value={value}>
      {children}
      {toasts.length > 0 && (slot ? createPortal(notifications, slot) : notifications)}
    </ToastContext.Provider>
  );
}

export function useToast(): ToastContextValue {
  const ctx = useContext(ToastContext);
  if (!ctx) {
    throw new Error("useToast must be used within ToastProvider");
  }
  return ctx;
}
