import { Clock, Download, Loader2, Monitor, RotateCcw, Search, X } from "lucide-react";
import { useI18n, type TranslationKey } from "../../i18n";
import { formatRustDeskId } from "../../utils/format";

export type AuditFilter =
  | "all"
  | "login"
  | "conn"
  | "file"
  | "alarm"
  | "relay_node"
  | "relay_stream";
export type TimeRangeKey = "all" | "1h" | "24h" | "7d" | "30d";

const FILTER_OPTIONS: Array<[AuditFilter, TranslationKey]> = [
  ["all", "common.all"],
  ["login", "badge.auditLogin"],
  ["conn", "badge.auditConn"],
  ["file", "badge.auditFile"],
  ["alarm", "badge.auditAlarm"],
  ["relay_node", "badge.auditRelayNode"],
  ["relay_stream", "badge.auditRelayStream"],
];

const RANGE_OPTIONS: Array<[TimeRangeKey, TranslationKey, number]> = [
  ["all", "audits.range.all", 0],
  ["1h", "audits.range.1h", 3600],
  ["24h", "audits.range.24h", 86400],
  ["7d", "audits.range.7d", 7 * 86400],
  ["30d", "audits.range.30d", 30 * 86400],
];

export function parseAuditFilter(value: string): AuditFilter {
  return FILTER_OPTIONS.find(([key]) => key === value)?.[0] ?? "all";
}

export function parseRange(value: string): TimeRangeKey {
  return RANGE_OPTIONS.find(([key]) => key === value)?.[0] ?? "all";
}

export function computeFromTs(range: TimeRangeKey): number | undefined {
  const opt = RANGE_OPTIONS.find(([k]) => k === range);
  if (!opt || opt[2] <= 0) return undefined;
  return Math.floor(Date.now() / 1000) - opt[2];
}

interface AuditFiltersProps {
  typeFilter: AuditFilter;
  rangeFilter: TimeRangeKey;
  keyword: string;
  deviceIdFilter: string;
  pageSize: number;
  hasActiveFilters: boolean;
  exporting: boolean;
  canExport: boolean;
  onTypeChange: (type: AuditFilter) => void;
  onRangeChange: (range: TimeRangeKey) => void;
  onKeywordChange: (value: string) => void;
  onClearKeyword: () => void;
  onClearDevice: () => void;
  onPageSizeChange: (size: number) => void;
  onReset: () => void;
  onExport: () => void;
}

export function AuditFilters({
  typeFilter, rangeFilter, keyword, deviceIdFilter, pageSize, hasActiveFilters, exporting, canExport,
  onTypeChange, onRangeChange, onKeywordChange, onClearKeyword, onClearDevice, onPageSizeChange,
  onReset, onExport,
}: AuditFiltersProps) {
  const { t } = useI18n();
  return (
    <div className="space-y-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="inline-flex flex-wrap rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
          {FILTER_OPTIONS.map(([key, labelKey]) => (
            <button
              key={key}
              type="button"
              aria-pressed={typeFilter === key}
              onClick={() => onTypeChange(key)}
              className={`rounded-lg px-2.5 py-1.5 font-medium transition ${
                typeFilter === key
                  ? "bg-blue-600 text-white"
                  : "text-slate-400 hover:text-slate-200"
              }`}
            >
              {t(labelKey)}
            </button>
          ))}
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex items-center rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
            <Clock className="mr-1 ml-1.5 h-3.5 w-3.5 text-slate-500" />
            {RANGE_OPTIONS.map(([key, labelKey]) => (
              <button
                key={key}
                type="button"
                aria-pressed={rangeFilter === key}
                onClick={() => onRangeChange(key)}
                className={`rounded-lg px-2 py-1 font-medium transition ${
                  rangeFilter === key
                    ? "bg-slate-800 text-blue-300"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                {t(labelKey)}
              </button>
            ))}
          </div>
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-1 flex-wrap items-center gap-2.5">
          <div className="relative min-w-[200px] flex-1 sm:max-w-sm">
            <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
            <input
              type="text"
              value={keyword}
              onChange={(e) => onKeywordChange(e.target.value)}
              placeholder={t("audits.searchPlaceholder")}
              aria-label={t("audits.searchPlaceholder")}
              className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-1.5 pr-8 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
            {keyword && (
              <button
                type="button"
                onClick={onClearKeyword}
                aria-label={t("common.clearSearch")}
                className="absolute top-1/2 right-2 -translate-y-1/2 rounded p-0.5 text-slate-400 hover:text-slate-200"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>

          {deviceIdFilter && (
            <span className="inline-flex items-center gap-1.5 rounded-xl border border-blue-500/35 bg-blue-500/12 px-2.5 py-1 text-xs font-medium text-blue-200">
              <Monitor className="h-3.5 w-3.5 text-blue-400" />
              <span className="font-mono">
                {t("audits.deviceChip", {
                  id: formatRustDeskId(deviceIdFilter),
                })}
              </span>
              <button
                type="button"
                onClick={onClearDevice}
                aria-label={t("common.clearSearch")}
                className="rounded p-0.5 text-blue-300 hover:bg-blue-500/20 hover:text-blue-100"
              >
                <X className="h-3 w-3" />
              </button>
            </span>
          )}

          {hasActiveFilters && (
            <button
              type="button"
              onClick={onReset}
              className="inline-flex items-center gap-1 rounded-xl border border-slate-700/80 bg-slate-950 px-2.5 py-1.5 text-xs text-slate-300 hover:bg-slate-800"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              <span>{t("audits.resetFilters")}</span>
            </button>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          <label className="flex items-center gap-2 text-xs text-slate-400">
            <span>{t("audits.perPage")}</span>
            <select
              value={pageSize}
              onChange={(e) => onPageSizeChange(Number(e.target.value))}
              className="rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-1.5 font-mono text-xs text-slate-200 outline-none focus:border-blue-500"
            >
              <option value={20}>{t("audits.pageSizeOption", { n: 20 })}</option>
              <option value={50}>{t("audits.pageSizeOption", { n: 50 })}</option>
              <option value={100}>
                {t("audits.pageSizeOption", { n: 100 })}
              </option>
            </select>
          </label>

          <button
            type="button"
            disabled={exporting || !canExport}
            onClick={onExport}
            className="inline-flex items-center gap-1.5 rounded-xl border border-emerald-500/35 bg-emerald-500/12 px-3 py-1.5 text-xs font-medium text-emerald-300 transition hover:bg-emerald-500/20 disabled:opacity-40"
          >
            {exporting ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Download className="h-3.5 w-3.5" />
            )}
            <span>
              {exporting ? t("audits.exporting") : t("audits.exportCsv")}
            </span>
          </button>
        </div>
      </div>
    </div>
  );
}
