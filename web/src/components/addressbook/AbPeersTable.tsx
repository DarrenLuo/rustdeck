import { useEffect, useRef } from "react";
import {
  ExternalLink,
  Monitor,
  MonitorPlay,
  Pencil,
  Plus,
  RotateCcw,
  Trash2,
} from "lucide-react";
import { openWebRemoteTab } from "../../api/remote";
import type { AbPeer, Device } from "../../api/types";
import { useI18n } from "../../i18n";
import { connectUrl, formatRustDeskId } from "../../utils/format";
import { CopyableValue } from "../CopyableValue";
import { SortHeader, type SortState } from "../SortHeader";
import { OnlineDot, PlatformBadge, ToneBadge } from "../StatusBadge";

export type AbSortKey = "alias" | "id" | "platform";

interface AbPeersTableProps {
  peers: AbPeer[];
  totalPeers: number;
  loading: boolean;
  canWrite: boolean;
  webRemoteEnabled?: boolean;
  tagColorMap: Map<string, string>;
  deviceById: Map<string, Device>;
  sort: SortState<AbSortKey>;
  onSort: (key: AbSortKey) => void;
  selectedIds: Set<string>;
  onToggleSelect: (id: string) => void;
  onToggleSelectAll: () => void;
  hasActiveFilters: boolean;
  onResetFilters: () => void;
  onAddPeer: () => void;
  onOpenDevice: (deviceId: string) => void;
  onEditPeer: (peer: AbPeer) => void;
  onDeletePeer: (peer: AbPeer) => void;
}

export function AbPeersTable({
  peers,
  totalPeers,
  loading,
  canWrite,
  webRemoteEnabled = true,
  tagColorMap,
  deviceById,
  sort,
  onSort,
  selectedIds,
  onToggleSelect,
  onToggleSelectAll,
  hasActiveFilters,
  onResetFilters,
  onAddPeer,
  onOpenDevice,
  onEditPeer,
  onDeletePeer,
}: AbPeersTableProps) {
  const { t } = useI18n();
  const selectAllRef = useRef<HTMLInputElement>(null);

  const visibleSelectedCount = peers.reduce(
    (acc, p) => (selectedIds.has(p.id) ? acc + 1 : acc),
    0,
  );
  const allSelected = peers.length > 0 && visibleSelectedCount === peers.length;
  const someSelected =
    visibleSelectedCount > 0 && visibleSelectedCount < peers.length;

  useEffect(() => {
    if (selectAllRef.current) {
      selectAllRef.current.indeterminate = someSelected;
    }
  }, [someSelected]);

  const emptyBlock = (
    <div className="flex flex-col items-center justify-center gap-3 px-4 py-12 text-center">
      <p className="max-w-md text-sm text-slate-400">
        {totalPeers === 0 ? t("ab.table.emptyNoPeers") : t("ab.table.empty")}
      </p>
      <div className="flex flex-wrap items-center justify-center gap-2">
        {hasActiveFilters && (
          <button
            type="button"
            onClick={onResetFilters}
            className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            <span>{t("ab.table.resetFilters")}</span>
          </button>
        )}
        {canWrite && totalPeers === 0 && (
          <button
            type="button"
            onClick={onAddPeer}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-blue-500"
          >
            <Plus className="h-3.5 w-3.5" />
            <span>{t("ab.addPeerBtn")}</span>
          </button>
        )}
      </div>
    </div>
  );

  return (
    <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
      {/* Desktop Table */}
      <div className="hidden overflow-x-auto md:block">
        <table className="w-full border-collapse text-left text-sm">
          <thead>
            <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
              {canWrite && (
                <th className="w-10 px-4 py-3">
                  <input
                    ref={selectAllRef}
                    type="checkbox"
                    checked={allSelected}
                    disabled={peers.length === 0}
                    onChange={onToggleSelectAll}
                    aria-label={t("ab.table.selectAll")}
                    className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                  />
                </th>
              )}
              <SortHeader
                label={t("ab.field.deviceId")}
                sortKey="id"
                current={sort}
                onSort={onSort}
              />
              <SortHeader
                label={t("ab.table.colAliasHost")}
                sortKey="alias"
                current={sort}
                onSort={onSort}
              />
              <th className="px-4 py-3">{t("ab.field.tags")}</th>
              <th className="px-4 py-3">{t("ab.field.note")}</th>
              <th className="px-4 py-3 text-right">
                {t("ab.table.colActions")}
              </th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-800/70">
            {loading ? (
              <tr>
                <td
                  colSpan={canWrite ? 6 : 5}
                  className="px-4 py-10 text-center text-sm text-slate-500"
                >
                  {t("common.loading")}
                </td>
              </tr>
            ) : peers.length === 0 ? (
              <tr>
                <td colSpan={canWrite ? 6 : 5}>{emptyBlock}</td>
              </tr>
            ) : (
              peers.map((peer) => {
                const managed = deviceById.get(peer.id);
                const checked = selectedIds.has(peer.id);
                return (
                  <tr
                    key={peer.id}
                    className={`transition hover:bg-slate-800/30 ${
                      checked ? "bg-blue-500/8" : ""
                    }`}
                  >
                    {canWrite && (
                      <td className="px-4 py-3 align-top">
                        <input
                          type="checkbox"
                          checked={checked}
                          onChange={() => onToggleSelect(peer.id)}
                          aria-label={t("ab.table.selectRow", {
                            id: formatRustDeskId(peer.id),
                          })}
                          className="mt-0.5 h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                        />
                      </td>
                    )}
                    <td className="px-4 py-3 align-top">
                      <CopyableValue
                        value={peer.id}
                        display={formatRustDeskId(peer.id)}
                        copiedToast={t("cmd.copiedDeviceId", {
                          id: formatRustDeskId(peer.id),
                        })}
                        label={`${t("cmd.copyDeviceIdTitle")} ${formatRustDeskId(peer.id)}`}
                        className="font-mono text-sm font-semibold text-blue-300 hover:text-blue-200"
                      />
                      {peer.forceAlwaysRelay === "true" && (
                        <div className="mt-1">
                          <ToneBadge tone="amber">
                            {t("ab.table.forceRelayBadge")}
                          </ToneBadge>
                        </div>
                      )}
                    </td>
                    <td className="px-4 py-3 align-top">
                      <div className="flex flex-wrap items-center gap-2">
                        {managed && <OnlineDot online={managed.online} />}
                        <span className="font-medium text-slate-100">
                          {peer.alias || peer.hostname || t("ab.table.unnamed")}
                        </span>
                        <PlatformBadge platform={peer.platform} />
                      </div>
                      {(peer.hostname || peer.username) && (
                        <div className="mt-0.5 text-xs text-slate-400">
                          {[peer.hostname, peer.username]
                            .filter(Boolean)
                            .join(" · ")}
                        </div>
                      )}
                    </td>
                    <td className="px-4 py-3 align-top">
                      <div className="flex flex-wrap gap-1.5">
                        {(peer.tags ?? []).length === 0 ? (
                          <span className="text-xs text-slate-600">-</span>
                        ) : (
                          peer.tags.map((tag) => (
                            <span
                              key={tag}
                              className="inline-flex items-center gap-1 rounded-md border border-slate-700 bg-slate-950 px-2 py-0.5 text-xs text-slate-200"
                            >
                              <span
                                className="h-2 w-2 rounded-full"
                                style={{
                                  backgroundColor:
                                    tagColorMap.get(tag) ?? "#3b82f6",
                                }}
                              />
                              {tag}
                            </span>
                          ))
                        )}
                      </div>
                    </td>
                    <td className="max-w-xs px-4 py-3 align-top text-xs text-slate-400">
                      <div className="line-clamp-2" title={peer.note || undefined}>
                        {peer.note || "-"}
                      </div>
                    </td>
                    <td className="px-4 py-3 align-top">
                      <div className="flex items-center justify-end gap-1.5">
                        {webRemoteEnabled && (
                          <button
                            type="button"
                            onClick={() => openWebRemoteTab(peer.id)}
                            className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/40 bg-cyan-500/15 px-2.5 py-1.5 text-xs font-medium text-cyan-200 transition hover:bg-cyan-500/25"
                            title={t("remote.action.webControlTitle")}
                          >
                            <MonitorPlay className="h-3.5 w-3.5" />
                            <span>{t("remote.action.webControl")}</span>
                          </button>
                        )}
                        <a
                          href={connectUrl(peer.id)}
                          className="inline-flex items-center gap-1 rounded-lg bg-blue-600/90 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-blue-500"
                        >
                          <ExternalLink className="h-3.5 w-3.5" />
                          <span>{t("ab.table.connect")}</span>
                        </a>
                        {managed && (
                          <button
                            type="button"
                            onClick={() => onOpenDevice(peer.id)}
                            className="inline-flex h-7 w-7 items-center justify-center rounded-lg border border-slate-700 bg-slate-800 text-slate-300 hover:bg-slate-700"
                            title={t("ab.table.viewDevice")}
                            aria-label={`${t("ab.table.viewDevice")} ${formatRustDeskId(peer.id)}`}
                          >
                            <Monitor className="h-3.5 w-3.5" />
                          </button>
                        )}
                        {canWrite && (
                          <>
                            <button
                              type="button"
                              onClick={() => onEditPeer(peer)}
                              className="inline-flex h-7 w-7 items-center justify-center rounded-lg border border-slate-700 bg-slate-800 text-slate-300 hover:bg-slate-700"
                              title={t("ab.table.editPeerTitle")}
                              aria-label={`${t("ab.table.editPeerTitle")} ${formatRustDeskId(peer.id)}`}
                            >
                              <Pencil className="h-3.5 w-3.5" />
                            </button>
                            <button
                              type="button"
                              onClick={() => onDeletePeer(peer)}
                              className="inline-flex h-7 w-7 items-center justify-center rounded-lg border border-rose-500/30 bg-rose-500/10 text-rose-300 hover:bg-rose-500/20"
                              title={t("ab.table.removePeerTitle")}
                              aria-label={`${t("ab.table.removePeerTitle")} ${formatRustDeskId(peer.id)}`}
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
      </div>

      {/* Mobile Card Layout */}
      <div className="divide-y divide-slate-800/70 md:hidden">
        {loading ? (
          <div className="px-4 py-10 text-center text-sm text-slate-500">
            {t("common.loading")}
          </div>
        ) : peers.length === 0 ? (
          emptyBlock
        ) : (
          peers.map((peer) => {
            const managed = deviceById.get(peer.id);
            const checked = selectedIds.has(peer.id);
            return (
              <div
                key={peer.id}
                className={`space-y-2.5 p-4 ${checked ? "bg-blue-500/8" : ""}`}
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="flex min-w-0 items-start gap-2.5">
                    {canWrite && (
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => onToggleSelect(peer.id)}
                        aria-label={t("ab.table.selectRow", {
                          id: formatRustDeskId(peer.id),
                        })}
                        className="mt-1 h-4 w-4 shrink-0 rounded border-slate-700 bg-slate-950 text-blue-600"
                      />
                    )}
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-1.5">
                        {managed && <OnlineDot online={managed.online} />}
                        <span className="truncate font-medium text-slate-100">
                          {peer.alias || peer.hostname || t("ab.table.unnamed")}
                        </span>
                      </div>
                      <div className="mt-1 flex flex-wrap items-center gap-2">
                        <CopyableValue
                          value={peer.id}
                          display={formatRustDeskId(peer.id)}
                          copiedToast={t("cmd.copiedDeviceId", {
                            id: formatRustDeskId(peer.id),
                          })}
                          className="font-mono text-xs font-semibold text-blue-300"
                        />
                        <PlatformBadge platform={peer.platform} />
                        {peer.forceAlwaysRelay === "true" && (
                          <ToneBadge tone="amber">
                            {t("ab.table.forceRelayBadge")}
                          </ToneBadge>
                        )}
                      </div>
                    </div>
                  </div>
                </div>

                {(peer.hostname || peer.username) && (
                  <div className="text-xs text-slate-400">
                    {[peer.hostname, peer.username].filter(Boolean).join(" · ")}
                  </div>
                )}

                {(peer.tags ?? []).length > 0 && (
                  <div className="flex flex-wrap gap-1.5">
                    {peer.tags.map((tag) => (
                      <span
                        key={tag}
                        className="inline-flex items-center gap-1 rounded-md border border-slate-700 bg-slate-950 px-2 py-0.5 text-xs text-slate-200"
                      >
                        <span
                          className="h-2 w-2 rounded-full"
                          style={{
                            backgroundColor: tagColorMap.get(tag) ?? "#3b82f6",
                          }}
                        />
                        {tag}
                      </span>
                    ))}
                  </div>
                )}

                {peer.note && (
                  <p className="line-clamp-2 text-xs text-slate-400">
                    {peer.note}
                  </p>
                )}

                <div className="flex flex-wrap items-center gap-2 pt-1">
                  {webRemoteEnabled && (
                    <button
                      type="button"
                      onClick={() => openWebRemoteTab(peer.id)}
                      className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/40 bg-cyan-500/15 px-2.5 py-1.5 text-xs font-medium text-cyan-200"
                    >
                      <MonitorPlay className="h-3.5 w-3.5" />
                      <span>{t("remote.action.webControl")}</span>
                    </button>
                  )}
                  <a
                    href={connectUrl(peer.id)}
                    className="inline-flex items-center gap-1 rounded-lg bg-blue-600/90 px-2.5 py-1.5 text-xs font-medium text-white"
                  >
                    <ExternalLink className="h-3.5 w-3.5" />
                    <span>{t("ab.table.connect")}</span>
                  </a>
                  {managed && (
                    <button
                      type="button"
                      onClick={() => onOpenDevice(peer.id)}
                      className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-slate-700 bg-slate-800 text-slate-300"
                      aria-label={t("ab.table.viewDevice")}
                    >
                      <Monitor className="h-3.5 w-3.5" />
                    </button>
                  )}
                  {canWrite && (
                    <div className="ml-auto flex items-center gap-1.5">
                      <button
                        type="button"
                        onClick={() => onEditPeer(peer)}
                        className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-slate-700 bg-slate-800 text-slate-300"
                        aria-label={t("ab.table.editPeerTitle")}
                      >
                        <Pencil className="h-3.5 w-3.5" />
                      </button>
                      <button
                        type="button"
                        onClick={() => onDeletePeer(peer)}
                        className="inline-flex h-8 w-8 items-center justify-center rounded-lg border border-rose-500/30 bg-rose-500/10 text-rose-300"
                        aria-label={t("ab.table.removePeerTitle")}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  )}
                </div>
              </div>
            );
          })
        )}
      </div>
    </div>
  );
}
