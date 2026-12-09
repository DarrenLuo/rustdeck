import { useMemo, useState } from "react";
import {
  ArrowUpDown,
  Eye,
  FolderKanban,
  Loader2,
  Monitor,
  Pencil,
  Plus,
  RotateCcw,
  Search,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import { deleteStrategy } from "../api/strategies";
import type { Strategy, User } from "../api/types";
import { useConfirm } from "../components/ConfirmDialog";
import { ToneBadge } from "../components/StatusBadge";
import {
  StrategyDetailModal,
  StrategyFormModal,
} from "../components/strategies/StrategyModals";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { formatTime } from "../utils/format";
import { describeStrategyOptions } from "../utils/strategyCatalog";

interface StrategiesPageProps {
  currentUser: User;
  strategies: Strategy[];
  onlineTimeoutSecs?: number;
  onRefresh: () => Promise<void>;
}

type StrategySortKey = "name" | "devices" | "updatedAt";

export function StrategiesPage({
  currentUser,
  strategies,
  onlineTimeoutSecs,
  onRefresh,
}: StrategiesPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [search, setSearch] = useState("");
  const [sortBy, setSortBy] = useState<StrategySortKey>("name");
  const [viewTarget, setViewTarget] = useState<Strategy | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [editing, setEditing] = useState<Strategy | null>(null);
  const [deletingId, setDeletingId] = useState<number | null>(null);

  const filtered = useMemo(() => {
    const kw = search.trim().toLowerCase();
    const list = !kw
      ? strategies
      : strategies.filter((s) => {
          const ruleText = describeStrategyOptions(s.config_options, t)
            .map((r) => `${r.key} ${r.label} ${r.text}`)
            .join(" ");
          return `${s.name} ${s.note} ${ruleText}`.toLowerCase().includes(kw);
        });
    return list.toSorted((a, b) => {
      if (sortBy === "devices") {
        const diff = b.device_count - a.device_count;
        if (diff !== 0) return diff;
      } else if (sortBy === "updatedAt") {
        const diff = (b.updated_at || 0) - (a.updated_at || 0);
        if (diff !== 0) return diff;
      }
      const nameCmp = a.name.localeCompare(b.name, undefined, {
        sensitivity: "base",
      });
      if (nameCmp !== 0) return nameCmp;
      return a.id - b.id;
    });
  }, [strategies, search, sortBy, t]);

  const handleDelete = async (strategy: Strategy) => {
    const ok = await confirm({
      title: t("strategies.deleteTitle"),
      message: t("strategies.deleteConfirm", {
        name: strategy.name,
        devices: strategy.device_count,
        groups: strategy.group_count,
      }),
      confirmText: t("common.delete"),
      danger: true,
    });
    if (!ok) return;
    setDeletingId(strategy.id);
    try {
      await deleteStrategy(strategy.id);
      showToast(t("strategies.deletedToast"), "success");
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("strategies.deleteFailed"),
        "error",
      );
    } finally {
      setDeletingId(null);
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div className="flex flex-1 flex-wrap items-center gap-2.5">
          <div className="relative min-w-[220px] flex-1 sm:max-w-sm">
            <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
            <input
              type="text"
              value={search}
              onChange={(e) => setSearch(e.target.value)}
              placeholder={t("strategies.searchPlaceholder")}
              aria-label={t("strategies.searchPlaceholder")}
              className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-2 pr-8 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
            {search && (
              <button
                type="button"
                onClick={() => setSearch("")}
                aria-label={t("common.clearSearch")}
                className="absolute top-1/2 right-2.5 -translate-y-1/2 rounded p-0.5 text-slate-400 hover:text-slate-200"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>

          <label className="inline-flex items-center gap-1.5 text-xs text-slate-400">
            <ArrowUpDown className="h-3.5 w-3.5" />
            <span className="sr-only">{t("strategies.sort.label")}</span>
            <select
              value={sortBy}
              onChange={(e) => setSortBy(e.target.value as StrategySortKey)}
              aria-label={t("strategies.sort.label")}
              className="rounded-xl border border-slate-700/80 bg-slate-950 px-2.5 py-2 text-xs text-slate-200 outline-none focus:border-blue-500"
            >
              <option value="name">{t("strategies.sort.name")}</option>
              <option value="devices">{t("strategies.sort.devices")}</option>
              <option value="updatedAt">{t("strategies.sort.updatedAt")}</option>
            </select>
          </label>
        </div>

        {currentUser.is_admin && (
          <button
            type="button"
            onClick={() => {
              setEditing(null);
              setFormOpen(true);
            }}
            className="btn-brand-primary inline-flex items-center gap-1.5 rounded-xl px-3.5 py-2 text-sm font-semibold text-white transition"
          >
            <Plus className="h-4 w-4" />
            <span>{t("strategies.createBtn")}</span>
          </button>
        )}
      </div>

      {filtered.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-12 text-center text-sm text-slate-500">
          <span>{t("strategies.empty")}</span>
          {search && (
            <button
              type="button"
              onClick={() => setSearch("")}
              className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
            >
              <RotateCcw className="h-3.5 w-3.5" />
              <span>{t("common.clearSearch")}</span>
            </button>
          )}
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
          {filtered.map((s) => {
            const rules = describeStrategyOptions(s.config_options, t);
            return (
              <article
                key={s.id}
                className="flex flex-col justify-between rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5 transition hover:border-slate-700"
              >
                <div className="space-y-3">
                  <div className="flex items-start justify-between gap-2">
                    <div className="flex items-center gap-2.5">
                      <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-violet-500/30 bg-violet-500/12 text-violet-400">
                        <SlidersHorizontal className="h-4 w-4" />
                      </div>
                      <div>
                        <h2 className="font-semibold text-slate-100">
                          {s.name}
                        </h2>
                        <p className="text-[11px] tabular-nums text-slate-500">
                          {t("strategies.updatedAt", {
                            time: formatTime(s.updated_at),
                          })}
                        </p>
                      </div>
                    </div>

                    <div className="flex items-center gap-1.5">
                      <ToneBadge tone="blue" className="font-mono tabular-nums">
                        <Monitor className="h-3 w-3" />
                        <span>{s.device_count}</span>
                      </ToneBadge>
                      <ToneBadge tone="cyan" className="font-mono tabular-nums">
                        <FolderKanban className="h-3 w-3" />
                        <span>{s.group_count}</span>
                      </ToneBadge>
                    </div>
                  </div>

                  {s.note && (
                    <p className="text-xs leading-5 text-slate-400">{s.note}</p>
                  )}

                  <div className="flex flex-wrap gap-1.5">
                    {rules.length === 0 ? (
                      <ToneBadge tone="slate">
                        {t("strategies.noOverrides")}
                      </ToneBadge>
                    ) : (
                      <>
                        {rules.slice(0, 8).map((r) => (
                          <ToneBadge key={r.key} tone={r.tone}>
                            {r.text}
                          </ToneBadge>
                        ))}
                        {rules.length > 8 && (
                          <ToneBadge tone="slate">
                            {t("strategies.moreRules", {
                              count: rules.length - 8,
                            })}
                          </ToneBadge>
                        )}
                      </>
                    )}
                  </div>
                </div>

                <div className="mt-4 flex items-center justify-end gap-2 border-t border-slate-800/80 pt-3">
                  <button
                    type="button"
                    onClick={() => setViewTarget(s)}
                    className="inline-flex items-center gap-1 rounded-lg border border-slate-800 bg-slate-950/70 px-2.5 py-1.5 text-xs text-slate-300 hover:bg-slate-800"
                  >
                    <Eye className="h-3.5 w-3.5" />
                    <span>{t("strategies.viewRules")}</span>
                  </button>
                  {currentUser.is_admin && (
                    <>
                      <button
                        type="button"
                        onClick={() => {
                          setEditing(s);
                          setFormOpen(true);
                        }}
                        className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
                      >
                        <Pencil className="h-3.5 w-3.5" />
                        <span>{t("common.edit")}</span>
                      </button>
                      <button
                        type="button"
                        disabled={deletingId === s.id}
                        onClick={() => void handleDelete(s)}
                        className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                      >
                        {deletingId === s.id ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" />
                        ) : (
                          <Trash2 className="h-3.5 w-3.5" />
                        )}
                        <span>{t("common.delete")}</span>
                      </button>
                    </>
                  )}
                </div>
              </article>
            );
          })}
        </div>
      )}

      <StrategyDetailModal
        strategy={viewTarget}
        onClose={() => setViewTarget(null)}
      />

      <StrategyFormModal
        open={formOpen}
        editing={editing}
        onlineTimeoutSecs={onlineTimeoutSecs}
        onClose={() => setFormOpen(false)}
        onSuccess={onRefresh}
      />
    </div>
  );
}
