import { Languages } from "lucide-react";
import { useI18n } from "../i18n";

export function LanguageToggle({ className = "" }: { className?: string }) {
  const { locale, setLocale, supportedLocales, t } = useI18n();

  return (
    <div
      role="radiogroup"
      aria-label={t("lang.ariaLabel")}
      className={`inline-flex items-center rounded-lg border border-slate-800 bg-slate-900/90 p-0.5 ${className}`}
    >
      <span className="hidden items-center px-1.5 text-slate-500 sm:inline-flex">
        <Languages className="h-3.5 w-3.5" />
      </span>
      {supportedLocales.map((opt) => {
        const active = locale === opt.code;
        return (
          <button
            key={opt.code}
            type="button"
            role="radio"
            aria-checked={active}
            aria-label={opt.label}
            title={opt.label}
            onClick={() => setLocale(opt.code)}
            className={`inline-flex items-center justify-center rounded-md px-2 py-1 text-[11px] font-semibold tracking-tight transition ${
              active
                ? "bg-blue-500/15 text-blue-300 ring-1 ring-inset ring-blue-500/35"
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
