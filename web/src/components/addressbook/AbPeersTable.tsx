import { Copy, ExternalLink, MonitorPlay, Pencil, Trash2 } from "lucide-react";
import { openWebRemoteTab } from "../../api/remote";
import type { AbPeer } from "../../api/types";
import { useI18n } from "../../i18n";
import { connectUrl, formatRustDeskId } from "../../utils/format";
import { PlatformBadge, ToneBadge } from "../StatusBadge";

interface AbPeersTableProps {
  peers: AbPeer[];
  loading: boolean;
  canWrite: boolean;
  webRemoteEnabled?: boolean;
  tagColorMap: Map<string, string>;
  onCopyId: (id: string) => void;
  onEditPeer: (peer: AbPeer) => void;
  onDeletePeer: (peer: AbPeer) => void;
}

export function AbPeersTable({
  peers,
  loading,
  canWrite,
  webRemoteEnabled = true,
  tagColorMap,
  onCopyId,
  onEditPeer,
  onDeletePeer,
}: AbPeersTableProps) {
  const { t } = useI18n();
  return (
    <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
      <div className="overflow-x-auto">
        <table className="w-full border-collapse text-left text-sm">
          <thead>
            <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
              <th className="px-4 py-3">{t("ab.field.deviceId")}</th>
              <th className="px-4 py-3">{t("ab.table.colAliasHost")}</th>
              <th className="px-4 py-3">{t("ab.field.tags")}</th>
              <th className="px-4 py-3">{t("ab.field.note")}</th>
              <th className="px-4 py-3 text-right">{t("ab.table.colActions")}</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-800/70">
            {loading ? (
              <tr>
                <td colSpan={5} className="px-4 py-10 text-center text-sm text-slate-500">
                  {t("common.loading")}
                </td>
              </tr>
            ) : peers.length === 0 ? (
              <tr>
                <td colSpan={5} className="px-4 py-10 text-center text-sm text-slate-500">
                  {t("ab.table.empty")}
                </td>
              </tr>
            ) : (
              peers.map((peer) => (
                <tr key={peer.id} className="transition hover:bg-slate-800/30">
                  <td className="px-4 py-3 align-top">
                    <button
                      type="button"
                      onClick={() => onCopyId(peer.id)}
                      className="inline-flex items-center gap-1 font-mono text-sm font-semibold text-blue-300 hover:text-blue-200"
                    >
                      <span>{formatRustDeskId(peer.id)}</span>
                      <Copy className="h-3 w-3 text-slate-500" />
                    </button>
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
                      <span className="font-medium text-slate-100">
                        {peer.alias || peer.hostname || t("ab.table.unnamed")}
                      </span>
                      <PlatformBadge platform={peer.platform} />
                    </div>
                    {(peer.hostname || peer.username) && (
                      <div className="mt-0.5 text-xs text-slate-400">
                        {[peer.hostname, peer.username].filter(Boolean).join(" · ")}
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
                                backgroundColor: tagColorMap.get(tag) ?? "#3b82f6",
                              }}
                            />
                            {tag}
                          </span>
                        ))
                      )}
                    </div>
                  </td>
                  <td className="px-4 py-3 align-top text-xs text-slate-400">
                    {peer.note || "-"}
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
                      {canWrite && (
                        <>
                          <button
                            type="button"
                            onClick={() => onEditPeer(peer)}
                            className="rounded-lg border border-slate-700 bg-slate-800 p-1.5 text-slate-300 hover:bg-slate-700"
                            title={t("ab.table.editPeerTitle")}
                          >
                            <Pencil className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            onClick={() => onDeletePeer(peer)}
                            className="rounded-lg border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20"
                            title={t("ab.table.removePeerTitle")}
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        </>
                      )}
                    </div>
                  </td>
                </tr>
              ))
            )}
          </tbody>
        </table>
      </div>
    </div>
  );
}
