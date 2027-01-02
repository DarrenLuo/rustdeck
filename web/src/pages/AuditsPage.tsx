import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { BellRing } from "lucide-react";
import { exportAuditsCsv, listAudits } from "../api/audits";
import type { AuditLog } from "../api/types";
import { AuditDetail } from "../components/audits/AuditDetail";
import {
  AuditFilters, computeFromTs, parseAuditFilter, parseRange, type AuditFilter, type TimeRangeKey,
} from "../components/audits/AuditFilters";
import { AuditTable } from "../components/audits/AuditTable";
import type { NavNavigate } from "../components/navConfig";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { downloadBlob, getLocalTimezoneLabel } from "../utils/format";
import {
  getUrlParam,
  readStorage,
  replaceUrlParams,
  writeStorage,
} from "../utils/storage";

interface AuditsPageProps {
  auditRefreshTick: number;
  navSeq: number;
  onNavigate: NavNavigate;
}

const PAGE_SIZE_STORAGE_KEY = "rustdeck_audits_page_size";

function readInitialPageSize(): number {
  const n = Number(readStorage<string>(PAGE_SIZE_STORAGE_KEY, "50"));
  return n === 20 || n === 50 || n === 100 ? n : 50;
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

  return (
    <div className="space-y-4">
      <AuditFilters
        typeFilter={typeFilter}
        rangeFilter={rangeFilter}
        keyword={keyword}
        deviceIdFilter={deviceIdFilter}
        pageSize={pageSize}
        hasActiveFilters={hasActiveFilters}
        exporting={exporting}
        canExport={total > 0}
        onTypeChange={(type) => { setTypeFilter(type); setPage(1); }}
        onRangeChange={(range) => { setRangeFilter(range); setPage(1); }}
        onKeywordChange={setKeyword}
        onClearKeyword={() => { setKeyword(""); setDebouncedKeyword(""); setPage(1); }}
        onClearDevice={() => { setDeviceIdFilter(""); setPage(1); }}
        onPageSizeChange={(size) => { setPageSize(size); setPage(1); }}
        onReset={resetFilters}
        onExport={handleExportCsv}
      />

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

      <AuditTable
        audits={audits}
        loading={loading}
        tzLabel={tzLabel}
        page={page}
        total={total}
        totalPages={totalPages}
        onReset={hasActiveFilters ? resetFilters : undefined}
        onPageChange={setPage}
        onDetail={setDetailTarget}
        onNavigate={onNavigate}
      />
      <AuditDetail
        audit={detailTarget}
        tzLabel={tzLabel}
        onClose={() => setDetailTarget(null)}
        onNavigate={onNavigate}
      />
    </div>
  );
}
