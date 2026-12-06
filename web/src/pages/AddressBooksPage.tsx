import { useCallback, useEffect, useMemo, useState } from "react";
import { BookUser, Pencil, Plus, Search, Share2, Trash2 } from "lucide-react";
import {
  deleteAbPeers,
  deleteSharedAB,
  getAddressBookDetail,
} from "../api/addressbook";
import type {
  AbPeer,
  AbTag,
  AddressBook,
  AddressBookDetailResponse,
  User,
} from "../api/types";
import { AbPeerModal } from "../components/addressbook/AbPeerModal";
import { AbPeersTable } from "../components/addressbook/AbPeersTable";
import { AbTagBar } from "../components/addressbook/AbTagBar";
import { SharedAbModal } from "../components/addressbook/SharedAbModal";
import { useConfirm } from "../components/ConfirmDialog";
import { ShareRuleBadge, ToneBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { argbToHex, copyToClipboard, formatRustDeskId } from "../utils/format";

interface AddressBooksPageProps {
  currentUser: User;
  addressBooks: AddressBook[];
  users: User[];
  onRefreshList: () => Promise<void>;
}

export function AddressBooksPage({
  currentUser,
  addressBooks,
  users,
  onRefreshList,
}: AddressBooksPageProps) {
  const { showToast } = useToast();
  const confirm = useConfirm();

  const [selectedGuid, setSelectedGuid] = useState("");
  const [detail, setDetail] = useState<AddressBookDetailResponse | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [selectedTag, setSelectedTag] = useState("");
  const [peerSearch, setPeerSearch] = useState("");

  const [sharedModalOpen, setSharedModalOpen] = useState(false);
  const [editingSharedAb, setEditingSharedAb] = useState<AddressBook | null>(null);
  const [peerModalOpen, setPeerModalOpen] = useState(false);
  const [editingPeer, setEditingPeer] = useState<AbPeer | null>(null);

  useEffect(() => {
    if (addressBooks.length === 0) {
      setSelectedGuid("");
      setDetail(null);
      return;
    }
    if (!addressBooks.some((ab) => ab.guid === selectedGuid)) {
      const personal = addressBooks.find((ab) => ab.is_personal);
      setSelectedGuid(personal?.guid ?? addressBooks[0].guid);
    }
  }, [addressBooks, selectedGuid]);

  const loadDetail = useCallback(
    async (guid: string) => {
      if (!guid) return;
      setLoadingDetail(true);
      try {
        setDetail(await getAddressBookDetail(guid));
      } catch (err) {
        showToast(err instanceof Error ? err.message : "加载地址簿详情失败", "error");
      } finally {
        setLoadingDetail(false);
      }
    },
    [showToast],
  );

  useEffect(() => {
    setSelectedTag("");
    setPeerSearch("");
    if (selectedGuid) void loadDetail(selectedGuid);
  }, [selectedGuid, loadDetail]);

  const activeAb =
    detail?.address_book ??
    addressBooks.find((ab) => ab.guid === selectedGuid) ??
    null;

  const canWrite = Boolean(
    activeAb &&
      (activeAb.is_personal ||
        activeAb.owner_id === currentUser.id ||
        currentUser.is_admin ||
        activeAb.rule >= 2),
  );
  const canManageProfile = Boolean(
    activeAb &&
      !activeAb.is_personal &&
      (currentUser.is_admin ||
        activeAb.owner_id === currentUser.id ||
        activeAb.rule >= 3),
  );
  const canDeleteAb = Boolean(
    activeAb &&
      !activeAb.is_personal &&
      (currentUser.is_admin || activeAb.owner_id === currentUser.id),
  );

  const tagColorMap = useMemo(() => {
    const map = new Map<string, string>();
    for (const t of detail?.tags ?? []) map.set(t.name, argbToHex(t.color));
    return map;
  }, [detail?.tags]);

  const filteredPeers = useMemo(() => {
    const kw = peerSearch.trim().toLowerCase();
    return (detail?.peers ?? []).filter((p) => {
      if (selectedTag && !(p.tags ?? []).includes(selectedTag)) return false;
      if (!kw) return true;
      return [p.id, p.alias, p.hostname, p.username, p.platform, p.note, ...(p.tags ?? [])]
        .join(" ")
        .toLowerCase()
        .includes(kw);
    });
  }, [detail?.peers, selectedTag, peerSearch]);

  const handleDeleteAb = async (ab: AddressBook) => {
    const ok = await confirm({
      title: "删除共享地址簿",
      message: `确定永久删除共享地址簿「${ab.name}」及其中的所有主机与标签？`,
      confirmText: "删除",
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteSharedAB(ab.guid);
      showToast("共享地址簿已删除", "success");
      await onRefreshList();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "删除失败", "error");
    }
  };

  const handleDeletePeer = async (peer: AbPeer) => {
    if (!selectedGuid) return;
    const ok = await confirm({
      title: "移除地址簿主机",
      message: `确定从当前地址簿移除 ${peer.alias || peer.hostname || peer.id} (${formatRustDeskId(peer.id)})？`,
      confirmText: "移除",
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteAbPeers(selectedGuid, [peer.id]);
      showToast("主机已移除", "success");
      await Promise.all([loadDetail(selectedGuid), onRefreshList()]);
    } catch (err) {
      showToast(err instanceof Error ? err.message : "移除失败", "error");
    }
  };

  const handleCopyId = async (id: string) => {
    const ok = await copyToClipboard(id);
    showToast(ok ? `已复制设备 ID：${id}` : "复制失败", ok ? "success" : "error");
  };

  const personalAbs = addressBooks.filter((ab) => ab.is_personal);
  const sharedAbs = addressBooks.filter((ab) => !ab.is_personal);

  return (
    <div className="grid grid-cols-1 gap-5 lg:grid-cols-12">
      <aside className="space-y-4 lg:col-span-4 xl:col-span-3">
        <div className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
          <div className="mb-3 flex items-center justify-between">
            <h2 className="text-xs font-semibold tracking-wider text-slate-400 uppercase">
              地址簿列表
            </h2>
            <button
              type="button"
              onClick={() => {
                setEditingSharedAb(null);
                setSharedModalOpen(true);
              }}
              className="inline-flex items-center gap-1 rounded-lg bg-blue-600/90 px-2.5 py-1 text-xs font-medium text-white hover:bg-blue-500"
            >
              <Plus className="h-3.5 w-3.5" />
              <span>新建共享</span>
            </button>
          </div>

          <div className="space-y-1.5">
            {personalAbs.map((ab) => (
              <button
                key={ab.guid}
                type="button"
                onClick={() => setSelectedGuid(ab.guid)}
                className={`flex w-full items-center justify-between gap-2 rounded-xl border px-3 py-2.5 text-left transition ${
                  selectedGuid === ab.guid
                    ? "border-blue-500/40 bg-blue-500/15 text-blue-200"
                    : "border-slate-800/80 bg-slate-950/50 text-slate-300 hover:bg-slate-800/60"
                }`}
              >
                <div className="flex min-w-0 items-center gap-2">
                  <BookUser className="h-4 w-4 shrink-0 text-blue-400" />
                  <div className="min-w-0">
                    <div className="truncate text-sm font-medium">我的地址簿</div>
                    <div className="truncate text-[11px] text-slate-400">个人默认</div>
                  </div>
                </div>
                <span className="rounded-md bg-slate-900 px-2 py-0.5 font-mono text-xs text-slate-400">
                  {ab.peer_count}
                </span>
              </button>
            ))}

            {sharedAbs.length > 0 && (
              <div className="pt-2">
                <div className="mb-1.5 px-1 text-[11px] font-medium text-slate-500">
                  共享地址簿 ({sharedAbs.length})
                </div>
                <div className="space-y-1.5">
                  {sharedAbs.map((ab) => (
                    <button
                      key={ab.guid}
                      type="button"
                      onClick={() => setSelectedGuid(ab.guid)}
                      className={`flex w-full items-center justify-between gap-2 rounded-xl border px-3 py-2.5 text-left transition ${
                        selectedGuid === ab.guid
                          ? "border-cyan-500/40 bg-cyan-500/12 text-cyan-200"
                          : "border-slate-800/80 bg-slate-950/50 text-slate-300 hover:bg-slate-800/60"
                      }`}
                    >
                      <div className="flex min-w-0 items-center gap-2">
                        <Share2 className="h-4 w-4 shrink-0 text-cyan-400" />
                        <div className="min-w-0">
                          <div className="truncate text-sm font-medium">{ab.name}</div>
                          <div className="truncate text-[11px] text-slate-400">
                            创建者: {ab.owner}
                          </div>
                        </div>
                      </div>
                      <span className="rounded-md bg-slate-900 px-2 py-0.5 font-mono text-xs text-slate-400">
                        {ab.peer_count}
                      </span>
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>
        </div>
      </aside>

      <section className="space-y-4 lg:col-span-8 xl:col-span-9">
        {!activeAb ? (
          <div className="rounded-2xl border border-slate-800 bg-slate-900/75 p-12 text-center text-sm text-slate-500">
            请从左侧选择一个地址簿
          </div>
        ) : (
          <>
            <div className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4 sm:p-5">
              <div className="flex flex-wrap items-start justify-between gap-3">
                <div className="space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <h2 className="text-base font-semibold text-slate-100">
                      {activeAb.is_personal ? "我的地址簿" : activeAb.name}
                    </h2>
                    <ToneBadge tone={activeAb.is_personal ? "blue" : "cyan"}>
                      {activeAb.is_personal ? "个人地址簿" : "共享地址簿"}
                    </ToneBadge>
                    {!activeAb.is_personal && <ShareRuleBadge rule={activeAb.rule} />}
                  </div>
                  {activeAb.note && (
                    <p className="text-xs text-slate-400">{activeAb.note}</p>
                  )}
                  {!activeAb.is_personal && activeAb.shares?.length > 0 && (
                    <div className="flex flex-wrap items-center gap-1.5 pt-1 text-xs text-slate-400">
                      <span>已共享给:</span>
                      {activeAb.shares.map((s) => (
                        <ToneBadge key={s.user_id} tone="slate">
                          {s.username || `UID ${s.user_id}`} (
                          {s.rule >= 3 ? "F" : s.rule === 2 ? "RW" : "R"})
                        </ToneBadge>
                      ))}
                    </div>
                  )}
                </div>

                <div className="flex flex-wrap items-center gap-2">
                  {canManageProfile && (
                    <button
                      type="button"
                      onClick={() => {
                        setEditingSharedAb(activeAb);
                        setSharedModalOpen(true);
                      }}
                      className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                      <span>编辑共享设置</span>
                    </button>
                  )}
                  {canDeleteAb && (
                    <button
                      type="button"
                      onClick={() => handleDeleteAb(activeAb)}
                      className="inline-flex items-center gap-1 rounded-lg border border-rose-500/35 bg-rose-500/12 px-3 py-1.5 text-xs font-medium text-rose-300 hover:bg-rose-500/20"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      <span>删除地址簿</span>
                    </button>
                  )}
                </div>
              </div>

              <div className="mt-4">
                <AbTagBar
                  guid={activeAb.guid}
                  tags={(detail?.tags ?? []) as AbTag[]}
                  selectedTag={selectedTag}
                  canWrite={canWrite}
                  onSelectTag={setSelectedTag}
                  onChanged={() => loadDetail(activeAb.guid)}
                />
              </div>

              <div className="mt-4 flex flex-wrap items-center justify-between gap-3">
                <div className="relative min-w-[200px] flex-1 sm:max-w-xs">
                  <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
                  <input
                    type="text"
                    value={peerSearch}
                    onChange={(e) => setPeerSearch(e.target.value)}
                    placeholder="搜索主机 ID / 别名 / 备注 / 标签..."
                    className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-1.5 pr-3 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
                  />
                </div>
                {canWrite && (
                  <button
                    type="button"
                    onClick={() => {
                      setEditingPeer(null);
                      setPeerModalOpen(true);
                    }}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-xs font-medium text-white hover:bg-blue-500"
                  >
                    <Plus className="h-4 w-4" />
                    <span>添加主机</span>
                  </button>
                )}
              </div>
            </div>

            <AbPeersTable
              peers={filteredPeers}
              loading={loadingDetail && !detail}
              canWrite={canWrite}
              tagColorMap={tagColorMap}
              onCopyId={handleCopyId}
              onEditPeer={(peer) => {
                setEditingPeer(peer);
                setPeerModalOpen(true);
              }}
              onDeletePeer={handleDeletePeer}
            />
          </>
        )}
      </section>

      <SharedAbModal
        open={sharedModalOpen}
        editing={editingSharedAb}
        currentUserId={currentUser.id}
        users={users}
        onClose={() => setSharedModalOpen(false)}
        onSuccess={async (guid) => {
          await onRefreshList();
          if (guid) {
            setSelectedGuid(guid);
            await loadDetail(guid);
          }
        }}
      />

      {activeAb && (
        <AbPeerModal
          open={peerModalOpen}
          guid={activeAb.guid}
          editingPeer={editingPeer}
          tags={detail?.tags ?? []}
          onClose={() => setPeerModalOpen(false)}
          onSuccess={async () => {
            await Promise.all([loadDetail(activeAb.guid), onRefreshList()]);
          }}
        />
      )}
    </div>
  );
}
