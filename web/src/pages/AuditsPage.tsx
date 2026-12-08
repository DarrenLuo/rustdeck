import { useCallback, useEffect, useRef, useState } from "react";
import {
  ChevronLeft,
  ChevronRight,
  Copy,
  Download,
  Eye,
  Loader2,
  Search,
} from "lucide-react";
import { exportAuditsCsv, listAudits } from "../api/audits";
import type { AuditLog } from "../api/types";
import { Modal } from "../components/Modal";
import { AuditTypeBadge, ToneBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { useI18n, type TranslationKey } from "../i18n";
import {
  copyToClipboard,
  downloadBlob,
  formatRustDeskId,
  formatTime,
} from "../utils/format";

type AuditFilter = "all" | "login" | "conn" | "file" | "alarm";

interface AuditsPageProps {
  refreshTick: number;
}

const FILTER_OPTIONS: Array<[AuditFilter, TranslationKey]> = [
  ["all", "common.all"],
  ["login", "badge.auditLogin"],
  ["conn", "badge.auditConn"],
  ["file", "badge.auditFile"],
  ["alarm", "badge.auditAlarm"],
];

export function AuditsPage({ refreshTick }: AuditsPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const tRef = useRef(t);
  tRef.current = t;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;
  const [audits, setAudits] = useState<AuditLog[]>([]);
  const [total, setTotal] = useState(0);
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);
  const [typeFilter, setTypeFilter] = useState<AuditFilter>("all");
  const [keyword, setKeyword] = useState("");
  const [debouncedKeyword, setDebouncedKeyword] = useState("");
  const [loading, setLoading] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [detailTarget, setDetailTarget] = useState<AuditLog | null>(null);

  useEffect(() => {
    const id = window.setTimeout(() => {
      setDebouncedKeyword(keyword.trim());
    }, 300);
    return () => window.clearTimeout(id);
  }, [keyword]);

  const loadAudits = useCallback(async () => {
    setLoading(true);
    try {
      const res = await listAudits({
        page,
        page_size: pageSize,
        audit_type: typeFilter === "all" ? undefined : typeFilter,
        keyword: debouncedKeyword || undefined,
      });
      setAudits(res.data);
      setTotal(res.total);
    } catch (err) {
      showToastRef.current(
        err instanceof Error ? err.message : tRef.current("audits.loadFailed"),
        "error",
      );
    } finally {
      setLoading(false);
    }
  }, [page, pageSize, typeFilter, debouncedKeyword]);

  useEffect(() => {
    void loadAudits();
  }, [loadAudits, refreshTick]);

  const totalPages = Math.max(1, Math.ceil(total / pageSize));

  useEffect(() => {
    if (page > totalPages) {
      setPage(totalPages);
    }
  }, [page, totalPages]);

  const handleExportCsv = async () => {
    setExporting(true);
    try {
      const blob = await exportAuditsCsv({
        audit_type: typeFilter === "all" ? undefined : typeFilter,
        keyword: keyword.trim() || undefined,
      });
      downloadBlob(blob, "rustdeck-audits.csv");
      showToast(t("audits.exportedCsv"), "success");
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("audits.exportCsvFailed"),
        "error",
      );
    } finally {
      setExporting(false);
    }
  };

  const handleCopyJson = async (audit: AuditLog) => {
    const ok = await copyToClipboard(JSON.stringify(audit, null, 2));
    showToast(
      ok ? t("audits.copiedJson") : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div className="flex flex-wrap items-center gap-2.5">
          <div className="inline-flex flex-wrap rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
            {FILTER_OPTIONS.map(([key, labelKey]) => (
              <button
                key={key}
                type="button"
                onClick={() => {
                  setTypeFilter(key);
                  setPage(1);
                }}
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

          <div className="relative min-w-[200px]">
            <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
            <input
              type="text"
              value={keyword}
              onChange={(e) => {
                setKeyword(e.target.value);
                setPage(1);
              }}
              placeholder={t("audits.searchPlaceholder")}
              className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-1.5 pr-3 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2.5">
          <label className="flex items-center gap-2 text-xs text-slate-400">
            <span>{t("audits.perPage")}</span>
            <select
              value={pageSize}
              onChange={(e) => {
                setPageSize(Number(e.target.value));
                setPage(1);
              }}
              className="rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-1.5 font-mono text-xs text-slate-200 outline-none focus:border-blue-500"
            >
              <option value={20}>{t("audits.pageSizeOption", { n: 20 })}</option>
              <option value={50}>{t("audits.pageSizeOption", { n: 50 })}</option>
              <option value={100}>{t("audits.pageSizeOption", { n: 100 })}</option>
            </select>
          </label>

          <button
            type="button"
            disabled={exporting}
            onClick={() => void handleExportCsv()}
            className="inline-flex items-center gap-1.5 rounded-xl border border-emerald-500/35 bg-emerald-500/12 px-3 py-1.5 text-xs font-medium text-emerald-300 transition hover:bg-emerald-500/20 disabled:opacity-50"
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

      <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead>
              <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
                <th className="px-4 py-3">{t("audits.colTime")}</th>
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
                  <td colSpan={6} className="px-4 py-10 text-center text-sm text-slate-500">
                    {t("audits.loading")}
                  </td>
                </tr>
              ) : audits.length === 0 ? (
                <tr>
                  <td colSpan={6} className="px-4 py-10 text-center text-sm text-slate-500">
                    {t("audits.empty")}
                  </td>
                </tr>
              ) : (
                audits.map((a) => (
                  <tr key={a.id} className="hover:bg-slate-800/30">
                    <td className="px-4 py-3 font-mono text-xs whitespace-nowrap text-slate-400">
                      {formatTime(a.created_at)}
                    </td>
                    <td className="px-4 py-3">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <AuditTypeBadge type={a.audit_type} />
                        {a.action && (
                          <ToneBadge
                            tone={
                              a.action === "web_remote_start" ||
                              a.action === "web_share_start" ||
                              a.action === "remote" ||
                              a.action === "file_transfer" ||
                              a.action === "port_forward" ||
                              a.action === "view_camera" ||
                              a.action === "terminal"
                                ? "cyan"
                                : a.action === "web_remote_error" ||
                                    a.action.includes("fail") ||
                                    a.action.includes("limit")
                                  ? "rose"
                                  : a.action.includes("ok") || a.action === "new"
                                    ? "emerald"
                                    : "slate"
                            }
                            className="font-mono"
                          >
                            {(() => {
                              switch (a.action) {
                                case "web_remote_start":
                                  return t("audits.action.webRemoteStart");
                                case "web_remote_close":
                                  return t("audits.action.webRemoteClose");
                                case "web_remote_error":
                                  return t("audits.action.webRemoteError");
                                case "web_share_start":
                                  return t("audits.action.webShareStart");
                                case "web_share_close":
                                  return t("audits.action.webShareClose");
                                case "new":
                                  return t("audits.action.new");
                                case "close":
                                  return t("audits.action.close");
                                case "remote":
                                  return t("audits.action.remote");
                                case "file_transfer":
                                  return t("audits.action.fileTransfer");
                                case "port_forward":
                                  return t("audits.action.portForward");
                                case "view_camera":
                                  return t("audits.action.viewCamera");
                                case "terminal":
                                  return t("audits.action.terminal");
                                default:
                                  return a.action;
                              }
                            })()}
                          </ToneBadge>
                        )}
                      </div>
                    </td>
                    <td className="px-4 py-3 font-mono text-xs">
                      <div className="text-slate-200">
                        {a.device_id ? formatRustDeskId(a.device_id) : "-"}
                      </div>
                      {(() => {
                        const peerName =
                          typeof a.info?.peer_name === "string" ? a.info.peer_name.trim() : "";
                        const ctrlUser =
                          typeof a.info?.controller_user === "string"
                            ? a.info.controller_user.trim()
                            : "";
                        const peerLabel =
                          a.peer_id === "web-console"
                            ? t("audits.peerWebConsole")
                            : a.peer_id === "guest-share"
                              ? t("audits.peerGuestShare")
                              : a.peer_id
                                ? formatRustDeskId(a.peer_id)
                                : "";
                        const identity = [
                          ctrlUser ? `@${ctrlUser}` : "",
                          peerName && peerName.toLowerCase() !== ctrlUser.toLowerCase()
                            ? peerName
                            : "",
                          peerLabel,
                        ]
                          .filter(Boolean)
                          .join(" · ");
                        return identity ? (
                          <div className="mt-0.5 text-slate-400">
                            {t("audits.peerPrefix", { id: identity })}
                          </div>
                        ) : null;
                      })()}
                    </td>
                    <td className="px-4 py-3 font-mono text-xs text-slate-300">
                      {a.ip || "-"}
                    </td>
                    <td className="max-w-xs truncate px-4 py-3 text-xs text-slate-400">
                      {(() => {
                        if (a.note) return a.note;
                        const parts: string[] = [];
                        if (typeof a.info?.username === "string" && a.info.username) {
                          parts.push(t("audits.userPrefix", { name: a.info.username }));
                        } else if (
                          typeof a.info?.controller_user === "string" &&
                          a.info.controller_user
                        ) {
                          parts.push(t("audits.userPrefix", { name: a.info.controller_user }));
                        }
                        if (typeof a.info?.transport === "string" && a.info.transport) {
                          parts.push(a.info.transport);
                        }
                        if (a.info?.read_only === true) {
                          parts.push(t("dashboard.activeConns.readOnlyBadge"));
                        }
                        if (typeof a.info?.reason === "string" && a.info.reason) {
                          parts.push(a.info.reason);
                        } else if (typeof a.info?.error === "string" && a.info.error) {
                          parts.push(a.info.error);
                        }
                        if (parts.length > 0) return parts.join(" · ");
                        return a.conn_id > 0 ? `conn #${a.conn_id}` : "-";
                      })()}
                    </td>
                    <td className="px-4 py-3 text-right">
                      <button
                        type="button"
                        onClick={() => setDetailTarget(a)}
                        className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1 text-xs text-slate-200 hover:bg-slate-700"
                      >
                        <Eye className="h-3.5 w-3.5" />
                        <span>JSON</span>
                      </button>
                    </td>
                  </tr>
                ))
              )}
            </tbody>
          </table>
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

          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={page <= 1 || loading}
              onClick={() => setPage((p) => Math.max(1, p - 1))}
              className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-900 px-2.5 py-1.5 text-xs font-medium text-slate-200 transition hover:bg-slate-800 disabled:opacity-40"
            >
              <ChevronLeft className="h-3.5 w-3.5" />
              <span>{t("audits.prevPage")}</span>
            </button>
            <button
              type="button"
              disabled={page >= totalPages || loading}
              onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
              className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-900 px-2.5 py-1.5 text-xs font-medium text-slate-200 transition hover:bg-slate-800 disabled:opacity-40"
            >
              <span>{t("audits.nextPage")}</span>
              <ChevronRight className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </div>

      <Modal
        open={Boolean(detailTarget)}
        onClose={() => setDetailTarget(null)}
        title={t("audits.detailTitle", { id: detailTarget?.id ?? "" })}
        subtitle={detailTarget ? `${formatTime(detailTarget.created_at)} · ${detailTarget.guid}` : ""}
        size="lg"
        footer={
          detailTarget && (
            <>
              <button
                type="button"
                onClick={() => void handleCopyJson(detailTarget)}
                className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
              >
                <Copy className="h-3.5 w-3.5" />
                <span>{t("audits.copyJson")}</span>
              </button>
              <button
                type="button"
                onClick={() => setDetailTarget(null)}
                className="rounded-lg bg-blue-600 px-4 py-2 text-xs font-medium text-white hover:bg-blue-500"
              >
                {t("common.close")}
              </button>
            </>
          )
        }
      >
        {detailTarget && (
          <pre className="max-h-[58vh] overflow-auto rounded-xl border border-slate-800 bg-slate-950 p-4 font-mono text-xs leading-5 text-cyan-200">
            {JSON.stringify(detailTarget, null, 2)}
          </pre>
        )}
      </Modal>
    </div>
  );
}
