import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  BellRing,
  ChevronLeft,
  ChevronRight,
  ChevronsLeft,
  ChevronsRight,
  Clock,
  Copy,
  Download,
  Eye,
  Loader2,
  Monitor,
  RotateCcw,
  Search,
  X,
} from "lucide-react";
import { exportAuditsCsv, listAudits } from "../api/audits";
import type { AuditLog } from "../api/types";
import { CopyableValue } from "../components/CopyableValue";
import { Modal } from "../components/Modal";
import type { NavNavigate } from "../components/navConfig";
import { AuditTypeBadge, ToneBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { useI18n, type TranslationKey } from "../i18n";
import {
  copyToClipboard,
  downloadBlob,
  formatRustDeskId,
  formatTime,
  formatUtcTime,
  getLocalTimezoneLabel,
} from "../utils/format";
import {
  getUrlParam,
  readStorage,
  replaceUrlParams,
  writeStorage,
} from "../utils/storage";

type AuditFilter =
  | "all"
  | "login"
  | "conn"
  | "file"
  | "alarm"
  | "relay_node"
  | "relay_stream";
type TimeRangeKey = "all" | "1h" | "24h" | "7d" | "30d";

interface AuditsPageProps {
  auditRefreshTick: number;
  navSeq: number;
  onNavigate: NavNavigate;
}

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

const PAGE_SIZE_STORAGE_KEY = "rustdeck_audits_page_size";

function parseAuditFilter(v: string): AuditFilter {
  const valid: AuditFilter[] = [
    "all",
    "login",
    "conn",
    "file",
    "alarm",
    "relay_node",
    "relay_stream",
  ];
  return (valid as string[]).includes(v) ? (v as AuditFilter) : "all";
}

function parseRange(v: string): TimeRangeKey {
  return v === "1h" || v === "24h" || v === "7d" || v === "30d" ? v : "all";
}

function readInitialPageSize(): number {
  const n = Number(readStorage<string>(PAGE_SIZE_STORAGE_KEY, "50"));
  return n === 20 || n === 50 || n === 100 ? n : 50;
}

function computeFromTs(range: TimeRangeKey): number | undefined {
  const opt = RANGE_OPTIONS.find(([k]) => k === range);
  if (!opt || opt[2] <= 0) return undefined;
  return Math.floor(Date.now() / 1000) - opt[2];
}

function buildCsvFilename(typeFilter: AuditFilter): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  const stamp = `${d.getFullYear()}${pad(d.getMonth() + 1)}${pad(d.getDate())}-${pad(d.getHours())}${pad(d.getMinutes())}`;
  return `rustdeck-audits-${typeFilter}-${stamp}.csv`;
}

export function AuditsPage({
  auditRefreshTick,
  navSeq,
  onNavigate,
}: AuditsPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const tRef = useRef(t);
  tRef.current = t;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;

  const [audits, setAudits] = useState<AuditLog[]>([]);
  const [total, setTotal] = useState(0);
  const [page, setPage] = useState(() => {
    const p = Number(getUrlParam("page"));
    return Number.isFinite(p) && p >= 1 ? Math.floor(p) : 1;
  });
  const [pageSize, setPageSize] = useState(readInitialPageSize);
  const [typeFilter, setTypeFilter] = useState<AuditFilter>(() =>
    parseAuditFilter(getUrlParam("type")),
  );
  const [rangeFilter, setRangeFilter] = useState<TimeRangeKey>(() =>
    parseRange(getUrlParam("range")),
  );
  const [deviceIdFilter, setDeviceIdFilter] = useState(() =>
    getUrlParam("device_id"),
  );
  const [keyword, setKeyword] = useState(() => getUrlParam("q"));
  const [debouncedKeyword, setDebouncedKeyword] = useState(() =>
    getUrlParam("q").trim(),
  );
  const [loading, setLoading] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [detailTarget, setDetailTarget] = useState<AuditLog | null>(null);
  const [newLogsCount, setNewLogsCount] = useState(0);

  const reqSeqRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const pendingSilentRefresh = useRef(false);
  const totalRef = useRef(0);
  totalRef.current = total;

  const tzLabel = useMemo(() => getLocalTimezoneLabel(), []);

  // Re-sync URL filters on programmatic navigation (e.g., from Device row -> View Audits)
  const lastNavSeqRef = useRef(navSeq);
  useEffect(() => {
    if (navSeq === lastNavSeqRef.current) return;
    lastNavSeqRef.current = navSeq;
    const urlType = parseAuditFilter(getUrlParam("type"));
    const urlRange = parseRange(getUrlParam("range"));
    const urlDev = getUrlParam("device_id");
    const urlQ = getUrlParam("q");
    const urlPage = Number(getUrlParam("page"));
    setTypeFilter(urlType);
    setRangeFilter(urlRange);
    setDeviceIdFilter(urlDev);
    setKeyword(urlQ);
    setDebouncedKeyword(urlQ.trim());
    setPage(Number.isFinite(urlPage) && urlPage >= 1 ? Math.floor(urlPage) : 1);
    setNewLogsCount(0);
  }, [navSeq]);

  // Debounce keyword & reset to page 1 ONLY when debouncedKeyword actually changes
  useEffect(() => {
    const trimmed = keyword.trim();
    if (trimmed === debouncedKeyword) return;
    const id = window.setTimeout(() => {
      setDebouncedKeyword(trimmed);
      setPage(1);
    }, 300);
    return () => window.clearTimeout(id);
  }, [keyword, debouncedKeyword]);

  // Persist page size
  useEffect(() => {
    writeStorage(PAGE_SIZE_STORAGE_KEY, String(pageSize));
  }, [pageSize]);

  // Sync URL params
  useEffect(() => {
    replaceUrlParams({
      type: typeFilter !== "all" ? typeFilter : null,
      range: rangeFilter !== "all" ? rangeFilter : null,
      device_id: deviceIdFilter || null,
      q: debouncedKeyword || null,
      page: page > 1 ? String(page) : null,
    });
  }, [typeFilter, rangeFilter, deviceIdFilter, debouncedKeyword, page]);

  const loadAudits = useCallback(
    async function loadAudits(silent = false) {
      // Filter and page changes abort in the foreground effect cleanup.
      if (silent && abortRef.current) {
        pendingSilentRefresh.current = true;
        return;
      }
      pendingSilentRefresh.current = false;
      const ctrl = new AbortController();
      abortRef.current = ctrl;
      const seq = ++reqSeqRef.current;
      if (!silent) setLoading(true);
      try {
        const res = await listAudits(
          {
            page,
            page_size: pageSize,
            audit_type: typeFilter === "all" ? undefined : typeFilter,
            device_id: deviceIdFilter || undefined,
            keyword: debouncedKeyword || undefined,
            from_ts: computeFromTs(rangeFilter),
          },
          ctrl.signal,
        );
        if (ctrl.signal.aborted || seq !== reqSeqRef.current) return;
        const lastPage = Math.max(1, Math.ceil(res.total / pageSize));
        if (page > lastPage) setPage(lastPage);
        setAudits(res.data);
        setTotal(res.total);
        setNewLogsCount(0);
      } catch (err) {
        if (ctrl.signal.aborted || seq !== reqSeqRef.current) return;
        if (silent) {
          console.warn("Audit refresh failed", err);
        } else {
          showToastRef.current(
            err instanceof Error
              ? err.message
              : tRef.current("audits.loadFailed"),
            "error",
          );
        }
      } finally {
        if (!ctrl.signal.aborted && seq === reqSeqRef.current) {
          abortRef.current = null;
          setLoading(false);
          if (pendingSilentRefresh.current) void loadAudits(true);
        }
      }
    },
    [page, pageSize, typeFilter, rangeFilter, deviceIdFilter, debouncedKeyword],
  );

  // Foreground load whenever filters or page change
  useEffect(() => {
    setNewLogsCount(0);
    void loadAudits();
    return () => {
      abortRef.current?.abort();
    };
  }, [loadAudits]);

  // Handle background auto-refresh tick without shifting pages > 1
  const lastRefreshTickRef = useRef(auditRefreshTick);
  useEffect(() => {
    if (auditRefreshTick === lastRefreshTickRef.current) return;
    lastRefreshTickRef.current = auditRefreshTick;
    if (page === 1) {
      void loadAudits(true);
      return;
    }
    // On page > 1, only probe total count to notify user of newly arrived entries
    const ctrl = new AbortController();
    const seq = reqSeqRef.current;
    void listAudits({
      page: 1,
      page_size: 1,
      audit_type: typeFilter === "all" ? undefined : typeFilter,
      device_id: deviceIdFilter || undefined,
      keyword: debouncedKeyword || undefined,
      from_ts: computeFromTs(rangeFilter),
    }, ctrl.signal)
      .then((res) => {
        if (ctrl.signal.aborted || seq !== reqSeqRef.current) return;
        setNewLogsCount(Math.max(0, res.total - totalRef.current));
      })
      .catch((err) => {
        if (!ctrl.signal.aborted) console.warn("Audit count probe failed", err);
      });
    return () => ctrl.abort();
  }, [
    auditRefreshTick,
    navSeq,
    page,
    loadAudits,
    typeFilter,
    deviceIdFilter,
    debouncedKeyword,
    rangeFilter,
  ]);

  const totalPages = Math.max(1, Math.ceil(total / pageSize));

  const hasActiveFilters = Boolean(
    typeFilter !== "all" ||
      rangeFilter !== "all" ||
      deviceIdFilter ||
      debouncedKeyword,
  );

  const resetFilters = () => {
    setTypeFilter("all");
    setRangeFilter("all");
    setDeviceIdFilter("");
    setKeyword("");
    setDebouncedKeyword("");
    setPage(1);
    setNewLogsCount(0);
  };

  const handleExportCsv = async () => {
    if (total === 0) return;
    setExporting(true);
    try {
      const filename = buildCsvFilename(typeFilter);
      const blob = await exportAuditsCsv({
        audit_type: typeFilter === "all" ? undefined : typeFilter,
        device_id: deviceIdFilter || undefined,
        keyword: debouncedKeyword || undefined,
        from_ts: computeFromTs(rangeFilter),
      });
      downloadBlob(blob, filename);
      showToast(t("audits.exportedCsvNamed", { filename }), "success");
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

  const formatActionLabel = (action: string): string => {
    switch (action) {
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
        return action;
    }
  };

  const getActionTone = (action: string) => {
    if (
      action === "web_remote_start" ||
      action === "web_share_start" ||
      action === "remote" ||
      action === "file_transfer" ||
      action === "port_forward" ||
      action === "view_camera" ||
      action === "terminal"
    ) {
      return "cyan" as const;
    }
    if (
      action === "web_remote_error" ||
      action.includes("fail") ||
      action.includes("limit") ||
      action.includes("deny") ||
      action.includes("kick")
    ) {
      return "rose" as const;
    }
    if (action.includes("ok") || action === "new" || action === "create") {
      return "emerald" as const;
    }
    return "slate" as const;
  };

  const formatControllerIdentity = (a: AuditLog): string => {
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
    return [
      ctrlUser ? `@${ctrlUser}` : "",
      peerName && peerName.toLowerCase() !== ctrlUser.toLowerCase()
        ? peerName
        : "",
      peerLabel,
    ]
      .filter(Boolean)
      .join(" · ");
  };

  const formatSummary = (a: AuditLog): string => {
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
  };

  return (
    <div className="space-y-4">
      <div className="space-y-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="inline-flex flex-wrap rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
            {FILTER_OPTIONS.map(([key, labelKey]) => (
              <button
                key={key}
                type="button"
                aria-pressed={typeFilter === key}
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

          <div className="flex flex-wrap items-center gap-2">
            <div className="inline-flex items-center rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs">
              <Clock className="mr-1 ml-1.5 h-3.5 w-3.5 text-slate-500" />
              {RANGE_OPTIONS.map(([key, labelKey]) => (
                <button
                  key={key}
                  type="button"
                  aria-pressed={rangeFilter === key}
                  onClick={() => {
                    setRangeFilter(key);
                    setPage(1);
                  }}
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
                onChange={(e) => setKeyword(e.target.value)}
                placeholder={t("audits.searchPlaceholder")}
                aria-label={t("audits.searchPlaceholder")}
                className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-1.5 pr-8 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
              {keyword && (
                <button
                  type="button"
                  onClick={() => {
                    setKeyword("");
                    setDebouncedKeyword("");
                    setPage(1);
                  }}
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
                  onClick={() => {
                    setDeviceIdFilter("");
                    setPage(1);
                  }}
                  aria-label={t("common.clearSearch")}
                  className="rounded p-0.5 text-blue-300 hover:bg-blue-500/20 hover:text-white"
                >
                  <X className="h-3 w-3" />
                </button>
              </span>
            )}

            {hasActiveFilters && (
              <button
                type="button"
                onClick={resetFilters}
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
                onChange={(e) => {
                  setPageSize(Number(e.target.value));
                  setPage(1);
                }}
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
              disabled={exporting || total === 0}
              onClick={() => void handleExportCsv()}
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

      {newLogsCount > 0 && page > 1 && (
        <div
          role="status"
          className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-blue-500/35 bg-blue-500/12 px-4 py-2.5 text-xs text-blue-200"
        >
          <span className="inline-flex items-center gap-2">
            <BellRing className="h-3.5 w-3.5 text-blue-400" />
            <span>
              {t("audits.newLogsBanner", { count: newLogsCount, page })}
            </span>
          </span>
          <button
            type="button"
            onClick={() => {
              setNewLogsCount(0);
              setPage(1);
            }}
            className="rounded-lg bg-blue-600 px-3 py-1 text-xs font-medium text-white hover:bg-blue-500"
          >
            {t("audits.jumpToFirst")}
          </button>
        </div>
      )}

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
                      {hasActiveFilters && (
                        <button
                          type="button"
                          onClick={resetFilters}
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
                  const identity = formatControllerIdentity(a);
                  const summary = formatSummary(a);
                  return (
                    <tr key={a.id} className="hover:bg-slate-800/30">
                      <td className="px-4 py-3 font-mono text-xs tabular-nums whitespace-nowrap text-slate-400">
                        {formatTime(a.created_at)}
                      </td>
                      <td className="px-4 py-3">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <AuditTypeBadge type={a.audit_type} />
                          {a.action && (
                            <ToneBadge
                              tone={getActionTone(a.action)}
                              className="font-mono"
                            >
                              {formatActionLabel(a.action)}
                            </ToneBadge>
                          )}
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
                          onClick={() => setDetailTarget(a)}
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
              const identity = formatControllerIdentity(a);
              const summary = formatSummary(a);
              return (
                <div key={a.id} className="space-y-2 p-4 text-xs">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex flex-wrap items-center gap-1.5">
                      <AuditTypeBadge type={a.audit_type} />
                      {a.action && (
                        <ToneBadge
                          tone={getActionTone(a.action)}
                          className="font-mono"
                        >
                          {formatActionLabel(a.action)}
                        </ToneBadge>
                      )}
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
                      onClick={() => setDetailTarget(a)}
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
              onClick={() => setPage(1)}
              aria-label={t("audits.firstPage")}
              title={t("audits.firstPage")}
              className="inline-flex items-center rounded-lg border border-slate-700 bg-slate-900 p-1.5 text-slate-200 transition hover:bg-slate-800 disabled:opacity-40"
            >
              <ChevronsLeft className="h-3.5 w-3.5" />
            </button>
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
            <button
              type="button"
              disabled={page >= totalPages || loading}
              onClick={() => setPage(totalPages)}
              aria-label={t("audits.lastPage")}
              title={t("audits.lastPage")}
              className="inline-flex items-center rounded-lg border border-slate-700 bg-slate-900 p-1.5 text-slate-200 transition hover:bg-slate-800 disabled:opacity-40"
            >
              <ChevronsRight className="h-3.5 w-3.5" />
            </button>
          </div>
        </div>
      </div>

      {/* Structured Detail Modal */}
      <Modal
        open={Boolean(detailTarget)}
        onClose={() => setDetailTarget(null)}
        title={t("audits.detailTitle", { id: detailTarget?.id ?? "" })}
        subtitle={
          detailTarget
            ? `${formatTime(detailTarget.created_at)} (${tzLabel})`
            : ""
        }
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
          <div className="space-y-4">
            <dl className="grid grid-cols-1 gap-3 rounded-xl border border-slate-800 bg-slate-950/60 p-4 text-xs sm:grid-cols-2">
              <div>
                <dt className="text-slate-500">{t("audits.detail.localTime")}</dt>
                <dd className="mt-1 font-mono tabular-nums text-slate-200">
                  {formatTime(detailTarget.created_at)} ({tzLabel})
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">{t("audits.detail.utcTime")}</dt>
                <dd className="mt-1 font-mono tabular-nums text-slate-300">
                  {formatUtcTime(detailTarget.created_at)}
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">{t("audits.detail.typeAction")}</dt>
                <dd className="mt-1 flex flex-wrap items-center gap-1.5">
                  <AuditTypeBadge type={detailTarget.audit_type} />
                  {detailTarget.action && (
                    <ToneBadge
                      tone={getActionTone(detailTarget.action)}
                      className="font-mono"
                    >
                      {formatActionLabel(detailTarget.action)}
                    </ToneBadge>
                  )}
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">{t("audits.detail.device")}</dt>
                <dd className="mt-1 font-mono text-slate-200">
                  {detailTarget.device_id ? (
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => {
                          const id = detailTarget.device_id;
                          setDetailTarget(null);
                          onNavigate("devices", { q: id });
                        }}
                        className="font-semibold text-blue-300 hover:underline"
                      >
                        {formatRustDeskId(detailTarget.device_id)}
                      </button>
                      <CopyableValue
                        value={detailTarget.device_id}
                        display=""
                        className="text-slate-500 hover:text-slate-200"
                      />
                    </div>
                  ) : (
                    "-"
                  )}
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">{t("audits.detail.controller")}</dt>
                <dd className="mt-1 font-mono text-slate-200">
                  {formatControllerIdentity(detailTarget) ||
                    (typeof detailTarget.info?.username === "string"
                      ? detailTarget.info.username
                      : "-")}
                </dd>
              </div>
              <div>
                <dt className="text-slate-500">{t("audits.detail.sourceIp")}</dt>
                <dd className="mt-1 font-mono text-slate-200">
                  {detailTarget.ip ? (
                    <CopyableValue
                      value={detailTarget.ip}
                      className="font-mono text-xs text-slate-200"
                    />
                  ) : (
                    "-"
                  )}
                </dd>
              </div>
              {(typeof detailTarget.info?.transport === "string" ||
                detailTarget.info?.read_only === true ||
                detailTarget.conn_id > 0) && (
                <div>
                  <dt className="text-slate-500">
                    {t("audits.detail.transport")}
                  </dt>
                  <dd className="mt-1 font-mono text-slate-300">
                    {[
                      typeof detailTarget.info?.transport === "string"
                        ? detailTarget.info.transport
                        : "",
                      detailTarget.info?.read_only === true
                        ? t("dashboard.activeConns.readOnlyBadge")
                        : "",
                      detailTarget.conn_id > 0
                        ? `conn #${detailTarget.conn_id}`
                        : "",
                    ]
                      .filter(Boolean)
                      .join(" · ")}
                  </dd>
                </div>
              )}
              <div className="sm:col-span-2">
                <dt className="text-slate-500">{t("audits.detail.note")}</dt>
                <dd className="mt-1 break-words text-slate-200">
                  {formatSummary(detailTarget)}
                </dd>
              </div>
            </dl>

            <details className="rounded-xl border border-slate-800 bg-slate-950/70">
              <summary className="cursor-pointer px-4 py-2.5 text-xs font-medium text-slate-300 select-none hover:text-slate-100">
                {t("audits.detail.rawJson")}
              </summary>
              <pre className="max-h-[42vh] overflow-auto border-t border-slate-800 p-4 font-mono text-xs leading-5 text-cyan-200">
                {JSON.stringify(detailTarget, null, 2)}
              </pre>
            </details>
          </div>
        )}
      </Modal>
    </div>
  );
}
