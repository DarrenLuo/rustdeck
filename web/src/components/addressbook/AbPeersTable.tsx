import { Copy, ExternalLink, Pencil, Trash2 } from "lucide-react";
import type { AbPeer } from "../../api/types";
import { connectUrl, formatRustDeskId } from "../../utils/format";
import { PlatformBadge, ToneBadge } from "../StatusBadge";

interface AbPeersTableProps {
  peers: AbPeer[];
  loading: boolean;
  canWrite: boolean;
  tagColorMap: Map<string, string>;
  onCopyId: (id: string) => void;
  onEditPeer: (peer: AbPeer) => void;
  onDeletePeer: (peer: AbPeer) => void;
}

export function AbPeersTable({
  peers,
  loading,
  canWrite,
  tagColorMap,
  onCopyId,
  onEditPeer,
  onDeletePeer,
}: AbPeersTableProps) {
  return (
    <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
      <div className="overflow-x-auto">
        <table className="w-full border-collapse text-left text-sm">
          <thead>
            <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
              <th className="px-4 py-3">设备 ID</th>
              <th className="px-4 py-3">别名 / 主机信息</th>
              <th className="px-4 py-3">标签</th>
              <th className="px-4 py-3">备注</th>
              <th className="px-4 py-3 text-right">操作</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-800/70">
            {loading ? (
              <tr>
                <td colSpan={5} className="px-4 py-10 text-center text-sm text-slate-500">
                  加载中...
                </td>
              </tr>
            ) : peers.length === 0 ? (
              <tr>
                <td colSpan={5} className="px-4 py-10 text-center text-sm text-slate-500">
                  当前筛选条件下暂无主机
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
                        <ToneBadge tone="amber">强制中继</ToneBadge>
                      </div>
                    )}
                  </td>
                  <td className="px-4 py-3 align-top">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium text-slate-100">
                        {peer.alias || peer.hostname || "未命名"}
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
                        peer.tags.map((t) => (
                          <span
                            key={t}
                            className="inline-flex items-center gap-1 rounded-md border border-slate-700 bg-slate-950 px-2 py-0.5 text-xs text-slate-200"
                          >
                            <span
                              className="h-2 w-2 rounded-full"
                              style={{
                                backgroundColor: tagColorMap.get(t) ?? "#3b82f6",
                              }}
                            />
                            {t}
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
                      <a
                        href={connectUrl(peer.id)}
                        className="inline-flex items-center gap-1 rounded-lg bg-blue-600/90 px-2.5 py-1.5 text-xs font-medium text-white hover:bg-blue-500"
                      >
                        <ExternalLink className="h-3.5 w-3.5" />
                        <span>连接</span>
                      </a>
                      {canWrite && (
                        <>
                          <button
                            type="button"
                            onClick={() => onEditPeer(peer)}
                            className="rounded-lg border border-slate-700 bg-slate-800 p-1.5 text-slate-300 hover:bg-slate-700"
                            title="编辑主机"
                          >
                            <Pencil className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            onClick={() => onDeletePeer(peer)}
                            className="rounded-lg border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20"
                            title="移除主机"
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
