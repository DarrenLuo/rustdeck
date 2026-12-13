import { useRef, type KeyboardEvent } from "react";
import { Languages } from "lucide-react";
import { useI18n } from "../i18n";

export function LanguageToggle({ className = "" }: { className?: string }) {
  const { locale, setLocale, supportedLocales, t } = useI18n();
  const btnRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const handleKeyDown = (e: KeyboardEvent<HTMLButtonElement>, idx: number) => {
    let nextIdx = -1;
    if (e.key === "ArrowRight" || e.key === "ArrowDown") {
      nextIdx = (idx + 1) % supportedLocales.length;
    } else if (e.key === "ArrowLeft" || e.key === "ArrowUp") {
      nextIdx = (idx - 1 + supportedLocales.length) % supportedLocales.length;
    } else if (e.key === "Home") {
      nextIdx = 0;
    } else if (e.key === "End") {
      nextIdx = supportedLocales.length - 1;
    }
    if (nextIdx >= 0) {
      e.preventDefault();
      setLocale(supportedLocales[nextIdx].code);
      btnRefs.current[nextIdx]?.focus();
    }
  };

  return (
    <div
      role="radiogroup"
      aria-label={t("lang.ariaLabel")}
      className={`inline-flex items-center rounded-lg border border-slate-800 bg-[var(--surface-2)] p-0.5 ${className}`}
    >
      <span
        className="hidden items-center px-1.5 text-slate-500 sm:inline-flex"
        aria-hidden="true"
      >
        <Languages className="h-3.5 w-3.5" />
      </span>
      {supportedLocales.map((opt, idx) => {
        const active = locale === opt.code;
        return (
          <button
            key={opt.code}
            ref={(el) => {
              btnRefs.current[idx] = el;
            }}
            type="button"
            role="radio"
            aria-checked={active}
            tabIndex={active ? 0 : -1}
            aria-label={opt.label}
            title={opt.label}
            onClick={() => setLocale(opt.code)}
            onKeyDown={(e) => handleKeyDown(e, idx)}
            className={`inline-flex min-h-[28px] items-center justify-center rounded-md px-2 py-1 text-[13px] font-medium tracking-tight transition-colors ${
              active
                ? "bg-slate-900 text-slate-100 shadow-xs ring-1 ring-inset ring-slate-700/80"
                : "text-slate-400 hover:text-slate-200"
            }`}
          >
            {opt.shortLabel}
          </button>
        );
      })}
    </div>
  );
}
