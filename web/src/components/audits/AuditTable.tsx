import { ChevronLeft, ChevronRight, ChevronsLeft, ChevronsRight, Eye, Loader2, RotateCcw } from "lucide-react";
import type { AuditLog } from "../../api/types";
import { useI18n } from "../../i18n";
import { formatRustDeskId, formatTime } from "../../utils/format";
import { CopyableValue } from "../CopyableValue";
import type { NavNavigate } from "../navConfig";
import { AuditBadges, formatControllerIdentity, formatSummary } from "./AuditEntry";

interface AuditTableProps {
  audits: AuditLog[];
  loading: boolean;
  tzLabel: string;
  page: number;
  total: number;
  totalPages: number;
  onReset?: () => void;
  onPageChange: (page: number) => void;
  onDetail: (audit: AuditLog) => void;
  onNavigate: NavNavigate;
}

export function AuditTable({
  audits, loading, tzLabel, page, total, totalPages, onReset, onPageChange, onDetail, onNavigate,
}: AuditTableProps) {
  const { t } = useI18n();
  return (
    <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
      {/* Desktop Table */}
      <div className="hidden overflow-x-auto md:block">
        <table className="w-full border-collapse text-left text-sm">
          <thead>
            <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
              <th className="px-4 py-3 whitespace-nowrap">
                <span>{t("audits.colTime")}</span>
                <span className="ml-1.5 font-mono text-[10px] font-normal text-slate-500">
                  ({tzLabel})
                </span>
              </th>
              <th className="px-4 py-3">{t("audits.colTypeAction")}</th>
              <th className="px-4 py-3">{t("audits.colDevicePeer")}</th>
              <th className="px-4 py-3">{t("audits.colSourceIp")}</th>
              <th className="px-4 py-3">{t("audits.colSummary")}</th>
              <th className="px-4 py-3 text-right">{t("audits.colDetail")}</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-800/70">
            {loading && audits.length === 0 ? (
              <tr>
                <td
                  colSpan={6}
                  className="px-4 py-10 text-center text-sm text-slate-500"
                >
                  {t("audits.loading")}
                </td>
              </tr>
            ) : audits.length === 0 ? (
              <tr>
                <td
                  colSpan={6}
                  className="px-4 py-10 text-center text-sm text-slate-500"
                >
                  <div className="flex flex-col items-center gap-2.5">
                    <span>{t("audits.empty")}</span>
                    {onReset && (
                      <button
                        type="button"
                        onClick={onReset}
                        className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
                      >
                        <RotateCcw className="h-3.5 w-3.5" />
                        <span>{t("audits.resetFilters")}</span>
                      </button>
                    )}
                  </div>
                </td>
              </tr>
            ) : (
              audits.map((a) => {
                const identity = formatControllerIdentity(a, t);
                const summary = formatSummary(a, t);
                return (
                  <tr key={a.id} className="hover:bg-slate-800/30">
                    <td className="px-4 py-3 font-mono text-xs tabular-nums whitespace-nowrap text-slate-400">
                      {formatTime(a.created_at)}
                    </td>
                    <td className="px-4 py-3">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <AuditBadges audit={a} />
                      </div>
                    </td>
                    <td className="px-4 py-3 font-mono text-xs">
                      {a.device_id ? (
                        <div className="flex items-center gap-1.5">
                          <button
                            type="button"
                            onClick={() =>
                              onNavigate("devices", { q: a.device_id })
                            }
                            title={t("audits.viewDeviceTitle")}
                            className="font-semibold text-blue-300 hover:underline"
                          >
                            {formatRustDeskId(a.device_id)}
                          </button>
                          <CopyableValue
                            value={a.device_id}
                            display=""
                            label={`${t("cmd.copyDeviceIdTitle")} ${formatRustDeskId(a.device_id)}`}
                            copiedToast={t("cmd.copiedDeviceId", {
                              id: formatRustDeskId(a.device_id),
                            })}
                            className="text-slate-500 hover:text-slate-200"
                          />
                        </div>
                      ) : (
                        <span className="text-slate-500">-</span>
                      )}
                      {identity && (
                        <div className="mt-0.5 text-slate-400">
                          {t("audits.peerPrefix", { id: identity })}
                        </div>
                      )}
                    </td>
                    <td className="px-4 py-3 font-mono text-xs text-slate-300">
                      {a.ip ? (
                        <CopyableValue
                          value={a.ip}
                          className="font-mono text-xs text-slate-300 hover:text-blue-300"
                        />
                      ) : (
                        "-"
                      )}
                    </td>
                    <td
                      className="max-w-xs truncate px-4 py-3 text-xs text-slate-400"
                      title={summary !== "-" ? summary : undefined}
                    >
                      {summary}
                    </td>
                    <td className="px-4 py-3 text-right">
                      <button
                        type="button"
                        onClick={() => onDetail(a)}
                        className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1 text-xs text-slate-200 hover:bg-slate-700"
                      >
                        <Eye className="h-3.5 w-3.5" />
                        <span>{t("audits.colDetail")}</span>
                      </button>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>

      {/* Mobile Cards */}
      <div className="divide-y divide-slate-800/70 md:hidden">
        {loading && audits.length === 0 ? (
          <div className="px-4 py-10 text-center text-sm text-slate-500">
            {t("audits.loading")}
          </div>
        ) : audits.length === 0 ? (
          <div className="px-4 py-10 text-center text-sm text-slate-500">
            {t("audits.empty")}
          </div>
        ) : (
          audits.map((a) => {
            const identity = formatControllerIdentity(a, t);
            const summary = formatSummary(a, t);
            return (
              <div key={a.id} className="space-y-2 p-4 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <AuditBadges audit={a} />
                  </div>
                  <span className="font-mono text-[11px] tabular-nums text-slate-500">
                    {formatTime(a.created_at)}
                  </span>
                </div>

                <div className="flex flex-wrap items-center gap-x-3 gap-y-1 font-mono">
                  {a.device_id && (
                    <button
                      type="button"
                      onClick={() => onNavigate("devices", { q: a.device_id })}
                      className="font-semibold text-blue-300"
                    >
                      {formatRustDeskId(a.device_id)}
                    </button>
                  )}
                  {a.ip && <span className="text-slate-400">{a.ip}</span>}
                </div>

                {identity && (
                  <div className="text-slate-400">
                    {t("audits.peerPrefix", { id: identity })}
                  </div>
                )}

                <div className="flex items-center justify-between gap-2 pt-1">
                  <span className="truncate text-slate-400">{summary}</span>
                  <button
                    type="button"
                    onClick={() => onDetail(a)}
                    className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1 text-xs text-slate-200"
                  >
                    <Eye className="h-3.5 w-3.5" />
                    <span>{t("audits.colDetail")}</span>
                  </button>
                </div>
              </div>
            );
          })
        )}
      </div>

      {/* Pagination Footer */}
      <div className="flex flex-wrap items-center justify-between gap-3 border-t border-slate-800/80 bg-slate-950/40 px-4 py-3 text-xs text-slate-400">
        <div className="flex items-center gap-2">
          <span className="tabular-nums text-slate-300">
            {t("audits.totalRecords", { total })}
          </span>
          <span className="text-slate-600">·</span>
          <span className="tabular-nums text-slate-300">
            {t("audits.pageIndicator", { page, totalPages })}
          </span>
          {loading && (
            <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-400" />
          )}
        </div>

        <div className="flex items-center gap-1.5">
          <button
            type="button"
            disabled={page <= 1 || loading}
            onClick={() => onPageChange(1)}
            aria-label={t("audits.firstPage")}
            title={t("audits.firstPage")}
            className="inline-flex items-center rounded-lg border border-slate-700 bg-slate-900 p-1.5 text-slate-200 transition hover:bg-slate-800 disabled:opacity-40"
          >
            <ChevronsLeft className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            disabled={page <= 1 || loading}
            onClick={() => onPageChange(page - 1)}
            className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-900 px-2.5 py-1.5 text-xs font-medium text-slate-200 transition hover:bg-slate-800 disabled:opacity-40"
          >
            <ChevronLeft className="h-3.5 w-3.5" />
            <span>{t("audits.prevPage")}</span>
          </button>
          <button
            type="button"
            disabled={page >= totalPages || loading}
            onClick={() => onPageChange(page + 1)}
            className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-900 px-2.5 py-1.5 text-xs font-medium text-slate-200 transition hover:bg-slate-800 disabled:opacity-40"
          >
            <span>{t("audits.nextPage")}</span>
            <ChevronRight className="h-3.5 w-3.5" />
          </button>
          <button
            type="button"
            disabled={page >= totalPages || loading}
            onClick={() => onPageChange(totalPages)}
            aria-label={t("audits.lastPage")}
            title={t("audits.lastPage")}
            className="inline-flex items-center rounded-lg border border-slate-700 bg-slate-900 p-1.5 text-slate-200 transition hover:bg-slate-800 disabled:opacity-40"
          >
            <ChevronsRight className="h-3.5 w-3.5" />
          </button>
        </div>
      </div>
    </div>
  );
}
