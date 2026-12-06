import { useMemo, useState } from "react";
import {
  Eye,
  FolderKanban,
  Monitor,
  Pencil,
  Plus,
  Search,
  SlidersHorizontal,
  Trash2,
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
  onRefresh: () => Promise<void>;
}

export function StrategiesPage({
  currentUser,
  strategies,
  onRefresh,
}: StrategiesPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [search, setSearch] = useState("");
  const [viewTarget, setViewTarget] = useState<Strategy | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [editing, setEditing] = useState<Strategy | null>(null);

  const filtered = useMemo(() => {
    const kw = search.trim().toLowerCase();
    if (!kw) return strategies;
    return strategies.filter((s) => {
      const ruleText = describeStrategyOptions(s.config_options, t)
        .map((r) => `${r.key} ${r.label} ${r.text}`)
        .join(" ");
      return `${s.name} ${s.note} ${ruleText}`.toLowerCase().includes(kw);
    });
  }, [strategies, search, t]);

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
    try {
      await deleteStrategy(strategy.id);
      showToast(t("strategies.deletedToast"), "success");
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("strategies.deleteFailed"),
        "error",
      );
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div className="relative min-w-[220px] flex-1 sm:max-w-sm">
          <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
          <input
            type="text"
            value={search}
            onChange={(e) => setSearch(e.target.value)}
            placeholder={t("strategies.searchPlaceholder")}
            className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-2 pr-3 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </div>

        {currentUser.is_admin && (
          <button
            type="button"
            onClick={() => {
              setEditing(null);
              setFormOpen(true);
            }}
            className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-sm font-medium text-white hover:bg-blue-500"
          >
            <Plus className="h-4 w-4" />
            <span>{t("strategies.createBtn")}</span>
          </button>
        )}
      </div>

      {filtered.length === 0 ? (
        <div className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-12 text-center text-sm text-slate-500">
          {t("strategies.empty")}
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
                        <h3 className="font-semibold text-slate-100">{s.name}</h3>
                        <p className="text-[11px] text-slate-500">
                          {t("strategies.updatedAt", {
                            time: formatTime(s.updated_at),
                          })}
                        </p>
                      </div>
                    </div>

                    <div className="flex items-center gap-1.5">
                      <ToneBadge tone="blue" className="font-mono">
                        <Monitor className="h-3 w-3" />
                        <span>{s.device_count}</span>
                      </ToneBadge>
                      <ToneBadge tone="cyan" className="font-mono">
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
                        onClick={() => handleDelete(s)}
                        className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 hover:bg-rose-500/20"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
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
        onClose={() => setFormOpen(false)}
        onSuccess={onRefresh}
      />
    </div>
  );
}
