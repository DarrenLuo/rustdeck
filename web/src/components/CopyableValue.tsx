import { useEffect, useRef, useState } from "react";
import { Check, Copy } from "lucide-react";
import { useI18n } from "../i18n";
import { copyToClipboard } from "../utils/format";
import { useToast } from "./ToastProvider";

interface CopyableValueProps {
  /** Exact raw value copied to clipboard */
  value: string;
  /** Optional formatted display text (defaults to `value`) */
  display?: string;
  /** Optional toast message on successful copy */
  copiedToast?: string;
  /** Accessible label / tooltip describing what will be copied */
  label?: string;
  /** Extra styling for the outer button */
  className?: string;
  /** Render monospace tabular text (default true) */
  mono?: boolean;
  /** Stop click event propagation (helpful inside clickable cards/rows) */
  stopPropagation?: boolean;
}

export function CopyableValue({
  value,
  display,
  copiedToast,
  label,
  className = "",
  mono = true,
  stopPropagation = false,
}: CopyableValueProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const [copied, setCopied] = useState(false);
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current);
      }
    };
  }, []);

  const text = (display ?? value).trim();
  if (!value.trim()) {
    return <span className="text-slate-500">-</span>;
  }

  const handleCopy = async (e: React.MouseEvent) => {
    if (stopPropagation) e.stopPropagation();
    const ok = await copyToClipboard(value);
    if (!ok) {
      showToast(t("common.copyFailed"), "error");
      return;
    }
    setCopied(true);
    if (timerRef.current !== null) window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => setCopied(false), 1500);
    showToast(copiedToast ?? `${t("common.copied")}: ${text}`, "success");
  };

  const accessibleTitle = label || `${t("common.copy")}: ${text}`;

  return (
    <button
      type="button"
      onClick={handleCopy}
      title={accessibleTitle}
      aria-label={accessibleTitle}
      className={`group/copy inline-flex max-w-full items-center gap-1 rounded px-1 py-0.5 text-left transition hover:bg-slate-800/80 ${
        mono ? "font-mono tabular-nums" : ""
      } ${className}`}
    >
      {text && <span className="truncate">{text}</span>}
      {copied ? (
        <Check className="h-3 w-3 shrink-0 text-emerald-400" aria-hidden="true" />
      ) : (
        <Copy
          className="h-3 w-3 shrink-0 text-slate-500 opacity-50 transition group-hover/copy:text-blue-400 group-hover/copy:opacity-100"
          aria-hidden="true"
        />
      )}
    </button>
  );
}
