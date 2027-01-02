import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import { AlertTriangle, ShieldAlert } from "lucide-react";
import { onSessionChange } from "../api/client";
import { useI18n } from "../i18n";
import { Modal } from "./Modal";

export interface ConfirmOptions {
  title: string;
  message: string;
  confirmText?: string;
  cancelText?: string;
  danger?: boolean;
}

interface ConfirmContextValue {
  confirm: (options: ConfirmOptions) => Promise<boolean>;
}

const ConfirmContext = createContext<ConfirmContextValue | null>(null);

export function ConfirmProvider({ children }: { children: ReactNode }) {
  const { t } = useI18n();
  const descId = useId();
  const [options, setOptions] = useState<ConfirmOptions | null>(null);
  const resolverRef = useRef<((accepted: boolean) => void) | null>(null);
  const cancelBtnRef = useRef<HTMLButtonElement>(null);
  const confirmBtnRef = useRef<HTMLButtonElement>(null);

  useEffect(() => () => {
    resolverRef.current?.(false);
    resolverRef.current = null;
  }, []);

  const settle = useCallback((accepted: boolean) => {
    const resolve = resolverRef.current;
    resolverRef.current = null;
    setOptions(null);
    resolve?.(accepted);
  }, []);

  useEffect(() => onSessionChange(() => settle(false)), [settle]);

  const confirm = useCallback((nextOptions: ConfirmOptions): Promise<boolean> => {
    if (resolverRef.current) {
      resolverRef.current(false);
    }
    setOptions(nextOptions);
    const { promise, resolve } = Promise.withResolvers<boolean>();
    resolverRef.current = resolve;
    return promise;
  }, []);

  const value = useMemo(() => ({ confirm }), [confirm]);

  return (
    <ConfirmContext.Provider value={value}>
      {children}
      <Modal
        open={Boolean(options)}
        onClose={() => settle(false)}
        title={options?.title ?? t("common.confirmAction")}
        size="sm"
        zIndexClass="z-[80]"
        role="alertdialog"
        descriptionId={descId}
        closeOnBackdrop={false}
        initialFocusRef={options?.danger ? cancelBtnRef : confirmBtnRef}
        footer={
          <>
            <button
              ref={cancelBtnRef}
              type="button"
              onClick={() => settle(false)}
              className="rounded-lg border border-slate-700 bg-slate-800/80 px-3.5 py-2 text-sm font-medium text-slate-200 transition hover:bg-slate-700"
            >
              {options?.cancelText ?? t("common.cancel")}
            </button>
            <button
              ref={confirmBtnRef}
              type="button"
              onClick={() => settle(true)}
              className={`rounded-lg px-4 py-2 text-sm font-medium text-white transition ${
                options?.danger
                  ? "bg-rose-600 hover:bg-rose-700"
                  : "bg-blue-600 hover:bg-blue-700"
              }`}
            >
              {options?.confirmText ?? t("common.confirm")}
            </button>
          </>
        }
      >
        <div className="flex items-start gap-3">
          <div
            className={`flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border ${
              options?.danger
                ? "border-rose-500/30 bg-rose-500/10 text-rose-400"
                : "border-amber-500/30 bg-amber-500/10 text-amber-400"
            }`}
          >
            {options?.danger ? (
              <ShieldAlert className="h-5 w-5" aria-hidden="true" />
            ) : (
              <AlertTriangle className="h-5 w-5" aria-hidden="true" />
            )}
          </div>
          <p
            id={descId}
            className="pt-0.5 text-sm leading-6 whitespace-pre-line text-slate-300"
          >
            {options?.message}
          </p>
        </div>
      </Modal>
    </ConfirmContext.Provider>
  );
}

export function useConfirm(): (options: ConfirmOptions) => Promise<boolean> {
  const ctx = useContext(ConfirmContext);
  if (!ctx) {
    throw new Error("useConfirm must be used within ConfirmProvider");
  }
  return ctx.confirm;
}
