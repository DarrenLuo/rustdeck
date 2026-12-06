import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import { AlertTriangle, CheckCircle2, Info, X, XCircle } from "lucide-react";
import { useI18n } from "../i18n";

export type ToastType = "success" | "error" | "warning" | "info";

interface ToastItem {
  id: number;
  message: string;
  type: ToastType;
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
  const [toasts, setToasts] = useState<ToastItem[]>([]);

  const removeToast = useCallback((id: number) => {
    setToasts((prev) => prev.filter((item) => item.id !== id));
  }, []);

  const showToast = useCallback(
    (message: string, type: ToastType = "info") => {
      const id = toastSeq++;
      setToasts((prev) => [...prev.slice(-4), { id, message, type }]);
      window.setTimeout(() => removeToast(id), type === "error" ? 4500 : 3200);
    },
    [removeToast],
  );

  const value = useMemo(() => ({ showToast }), [showToast]);

  return (
    <ToastContext.Provider value={value}>
      {children}
      <div
        className="pointer-events-none fixed right-4 bottom-4 z-[90] flex w-full max-w-sm flex-col gap-2.5 sm:right-5 sm:bottom-5"
        aria-live="polite"
      >
        {toasts.map((toast) => {
          const { border, iconColor, Icon } = TOAST_STYLES[toast.type];
          return (
            <div
              key={toast.id}
              role="status"
              className={`animate-toast-in pointer-events-auto flex items-start gap-2.5 rounded-xl border px-3.5 py-3 shadow-2xl shadow-black/50 backdrop-blur-md ${border}`}
            >
              <Icon className={`mt-0.5 h-4 w-4 shrink-0 ${iconColor}`} />
              <p className="min-w-0 flex-1 text-sm leading-5 text-slate-100">
                {toast.message}
              </p>
              <button
                type="button"
                onClick={() => removeToast(toast.id)}
                className="rounded-md p-0.5 text-slate-400 transition hover:bg-slate-800 hover:text-slate-200"
                aria-label={t("common.closeNotification")}
              >
                <X className="h-3.5 w-3.5" />
              </button>
            </div>
          );
        })}
      </div>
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
