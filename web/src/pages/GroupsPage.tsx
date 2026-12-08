import { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import {
  ArrowUpDown,
  FolderKanban,
  Globe,
  Loader2,
  Monitor,
  Pencil,
  Plus,
  RotateCcw,
  Save,
  Search,
  Shield,
  SlidersHorizontal,
  Trash2,
  Users as UsersIcon,
  X,
} from "lucide-react";
import { createGroup, deleteGroup, updateGroup } from "../api/groups";
import { listRelayNodes } from "../api/system";
import type {
  DeviceGroup,
  DeviceGroupMember,
  DeviceGroupRole,
  RelayNode,
  Strategy,
  User,
} from "../api/types";
import { useConfirm } from "../components/ConfirmDialog";
import { Modal } from "../components/Modal";
import type { NavNavigate } from "../components/navConfig";
import { ToneBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { formatTime } from "../utils/format";
import { readStorage, writeStorage } from "../utils/storage";

interface GroupsPageProps {
  currentUser: User;
  groups: DeviceGroup[];
  users: User[];
  strategies: Strategy[];
  onNavigate: NavNavigate;
  onRefresh: () => Promise<void>;
}

type GroupSortKey = "name" | "devices" | "createdAt";
const GROUP_SORT_STORAGE_KEY = "rustdeck_groups_sort";

function readInitialGroupSort(): GroupSortKey {
  const v = readStorage<string>(GROUP_SORT_STORAGE_KEY, "name");
  return v === "devices" || v === "createdAt" || v === "name" ? v : "name";
}

function getGroupMembers(g: DeviceGroup): DeviceGroupMember[] {
  if (g.members && g.members.length > 0) return g.members;
  return (g.user_ids ?? []).map((uid) => ({
    user_id: uid,
    role: "control" as const,
  }));
}

export function GroupsPage({
  currentUser,
  groups,
  users,
  strategies,
  onNavigate,
  onRefresh,
}: GroupsPageProps) {
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;
  const { showToast } = useToast();
  const confirm = useConfirm();

  const [search, setSearch] = useState("");
  const [sortBy, setSortBy] = useState<GroupSortKey>(readInitialGroupSort);
  const [membersModalGroup, setMembersModalGroup] =
    useState<DeviceGroup | null>(null);
  const [deletingId, setDeletingId] = useState<number | null>(null);

  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<DeviceGroup | null>(null);
  const [name, setName] = useState("");
  const [note, setNote] = useState("");
  const [strategyId, setStrategyId] = useState("");
  const [relayNodeId, setRelayNodeId] = useState("");
  const [relayNodes, setRelayNodes] = useState<RelayNode[]>([]);
  const [loadingRelays, setLoadingRelays] = useState(false);
  const [watermarkEnabled, setWatermarkEnabled] = useState(false);
  const [memberRoles, setMemberRoles] = useState<
    Record<number, DeviceGroupRole>
  >({});
  const [memberSearch, setMemberSearch] = useState("");
  const [formError, setFormError] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    writeStorage(GROUP_SORT_STORAGE_KEY, sortBy);
  }, [sortBy]);

  useEffect(() => {
    if (!currentUser.is_admin || !modalOpen) return;
    let active = true;
    setLoadingRelays(true);
    void listRelayNodes()
      .then((list) => {
        if (active) setRelayNodes(list);
      })
      .catch((err) => {
        if (active) {
          showToast(
            err instanceof Error
              ? err.message
              : tRef.current("system.relays.loadFailed"),
            "error",
          );
        }
      })
      .finally(() => {
        if (active) setLoadingRelays(false);
      });
    return () => {
      active = false;
    };
  }, [currentUser.is_admin, modalOpen, showToast]);

  useEffect(() => {
    if (!modalOpen) return;
    setFormError("");
    setMemberSearch("");
    if (editing) {
      setName(editing.name || "");
      setNote(editing.note || "");
      setStrategyId(
        editing.strategy_id != null ? String(editing.strategy_id) : "",
      );
      setRelayNodeId(
        editing.relay_node_id != null ? String(editing.relay_node_id) : "",
      );
      setWatermarkEnabled(Boolean(editing.watermark_enabled));
      const rolesMap: Record<number, DeviceGroupRole> = {};
      for (const m of getGroupMembers(editing)) {
        rolesMap[m.user_id] = m.role || "control";
      }
      setMemberRoles(rolesMap);
    } else {
      setName("");
      setNote("");
      setStrategyId("");
      setRelayNodeId("");
      setWatermarkEnabled(false);
      setMemberRoles({});
    }
  }, [modalOpen, editing]);

  const userNameMap = useMemo(() => {
    const map = new Map<number, string>();
    for (const u of users) {
      map.set(
        u.id,
        u.display_name ? `${u.display_name} (@${u.name})` : `@${u.name}`,
      );
    }
    return map;
  }, [users]);

  const filteredGroups = useMemo(() => {
    const kw = search.trim().toLowerCase();
    const list = groups.filter((g) => {
      if (!kw) return true;
      const memberNames = getGroupMembers(g)
        .map((m) => userNameMap.get(m.user_id) ?? "")
        .join(" ");
      return [g.name, g.note, g.strategy_name, g.relay_node_name, memberNames]
        .filter(Boolean)
        .join(" ")
        .toLowerCase()
        .includes(kw);
    });
    return [...list].sort((a, b) => {
      if (sortBy === "devices") {
        const diff = b.device_count - a.device_count;
        if (diff !== 0) return diff;
      } else if (sortBy === "createdAt") {
        const diff = (b.created_at || 0) - (a.created_at || 0);
        if (diff !== 0) return diff;
      }
      const nameCmp = a.name.localeCompare(b.name, undefined, {
        sensitivity: "base",
      });
      if (nameCmp !== 0) return nameCmp;
      return a.id - b.id;
    });
  }, [groups, search, sortBy, userNameMap]);

  const filteredUsers = useMemo(() => {
    const kw = memberSearch.trim().toLowerCase();
    if (!kw) return users;
    return users.filter((u) =>
      `${u.name} ${u.display_name || ""} ${u.email || ""}`
        .toLowerCase()
        .includes(kw),
    );
  }, [users, memberSearch]);

  const toggleUser = (uid: number) => {
    setMemberRoles((prev) => {
      const next = { ...prev };
      if (uid in next) {
        delete next[uid];
      } else {
        next[uid] = "control";
      }
      return next;
    });
  };

  const setUserRole = (uid: number, role: DeviceGroupRole) => {
    setMemberRoles((prev) => ({ ...prev, [uid]: role }));
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) {
      setFormError(t("groups.errNameRequired"));
      return;
    }
    setFormError("");
    setSubmitting(true);
    try {
      const members: DeviceGroupMember[] = Object.entries(memberRoles).map(
        ([uid, role]) => ({ user_id: Number(uid), role }),
      );
      const payload = {
        name: trimmed,
        note: note.trim(),
        members,
        strategy_id: strategyId === "" ? null : Number(strategyId),
        relay_node_id: relayNodeId === "" ? null : Number(relayNodeId),
        watermark_enabled: watermarkEnabled,
      };
      if (editing) {
        await updateGroup(editing.id, payload);
        showToast(t("groups.updateSuccess"), "success");
      } else {
        await createGroup(payload);
        showToast(t("groups.createSuccess"), "success");
      }
      setModalOpen(false);
      await onRefresh();
    } catch (err) {
      setFormError(
        err instanceof Error ? err.message : t("groups.saveFailed"),
      );
    } finally {
      setSubmitting(false);
    }
  };

  const handleDelete = async (group: DeviceGroup) => {
    const ok = await confirm({
      title: t("groups.delete.title"),
      message: t("groups.delete.message", { name: group.name }),
      confirmText: t("common.delete"),
      danger: true,
    });
    if (!ok) return;
    setDeletingId(group.id);
    try {
      await deleteGroup(group.id);
      showToast(t("groups.delete.success"), "success");
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("groups.delete.failed"),
        "error",
      );
    } finally {
      setDeletingId(null);
    }
  };

  const renderRoleBadge = (role: DeviceGroupRole) => (
    <span
      className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
        role === "manage"
          ? "bg-violet-500/20 text-violet-300"
          : role === "view_only"
            ? "bg-amber-500/20 text-amber-300"
            : "bg-cyan-500/15 text-cyan-300"
      }`}
    >
      {role === "manage"
        ? t("groups.role.manageShort")
        : role === "view_only"
          ? t("groups.role.viewOnlyShort")
          : t("groups.role.controlShort")}
    </span>
  );

  return (
    <div className="space-y-4">
      <div className="space-y-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div>
            <h2 className="text-sm font-semibold text-slate-100">
              {t("groups.headerTitle", { count: groups.length })}
            </h2>
            <p className="mt-0.5 text-xs text-slate-400">
              {t("groups.headerDesc")}
            </p>
          </div>
          {currentUser.is_admin && (
            <button
              type="button"
              onClick={() => {
                setEditing(null);
                setModalOpen(true);
              }}
              className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-sm font-medium text-white hover:bg-blue-500"
            >
              <Plus className="h-4 w-4" />
              <span>{t("groups.createBtn")}</span>
            </button>
          )}
        </div>

        {groups.length > 0 && (
          <div className="flex flex-wrap items-center gap-2.5 pt-1">
            <div className="relative min-w-[220px] flex-1 sm:max-w-sm">
              <Search className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
              <input
                type="text"
                value={search}
                onChange={(e) => setSearch(e.target.value)}
                placeholder={t("groups.searchPlaceholder")}
                aria-label={t("groups.searchPlaceholder")}
                className="w-full rounded-xl border border-slate-700/80 bg-slate-950 py-1.5 pr-8 pl-9 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
              {search && (
                <button
                  type="button"
                  onClick={() => setSearch("")}
                  aria-label={t("common.clearSearch")}
                  className="absolute top-1/2 right-2 -translate-y-1/2 rounded p-0.5 text-slate-400 hover:text-slate-200"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              )}
            </div>

            <label className="inline-flex items-center gap-1.5 text-xs text-slate-400">
              <ArrowUpDown className="h-3.5 w-3.5" />
              <span className="sr-only">{t("groups.sort.label")}</span>
              <select
                value={sortBy}
                onChange={(e) => setSortBy(e.target.value as GroupSortKey)}
                aria-label={t("groups.sort.label")}
                className="rounded-xl border border-slate-700/80 bg-slate-950 px-2.5 py-1.5 text-xs text-slate-200 outline-none focus:border-blue-500"
              >
                <option value="name">{t("groups.sort.name")}</option>
                <option value="devices">{t("groups.sort.devices")}</option>
                <option value="createdAt">{t("groups.sort.createdAt")}</option>
              </select>
            </label>
          </div>
        )}
      </div>

      {groups.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-12 text-center">
          <p className="max-w-md text-sm text-slate-400">{t("groups.empty")}</p>
          {currentUser.is_admin && (
            <button
              type="button"
              onClick={() => {
                setEditing(null);
                setModalOpen(true);
              }}
              className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-4 py-2 text-xs font-medium text-white hover:bg-blue-500"
            >
              <Plus className="h-4 w-4" />
              <span>{t("groups.emptyCta")}</span>
            </button>
          )}
        </div>
      ) : filteredGroups.length === 0 ? (
        <div className="flex flex-col items-center justify-center gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-12 text-center">
          <p className="text-sm text-slate-400">{t("groups.emptyFiltered")}</p>
          <button
            type="button"
            onClick={() => setSearch("")}
            className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs font-medium text-slate-200 hover:bg-slate-700"
          >
            <RotateCcw className="h-3.5 w-3.5" />
            <span>{t("common.clearSearch")}</span>
          </button>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
          {filteredGroups.map((g) => {
            const memberList = getGroupMembers(g);
            return (
              <article
                key={g.id}
                className="flex flex-col justify-between rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5 transition hover:border-slate-700"
              >
                <div className="space-y-3">
                  <div className="flex items-start justify-between gap-2">
                    <div className="flex items-center gap-2.5">
                      <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-amber-500/25 bg-amber-500/12 text-amber-400">
                        <FolderKanban className="h-4 w-4" />
                      </div>
                      <div className="min-w-0">
                        <h3 className="truncate font-semibold text-slate-100">
                          {g.name}
                        </h3>
                        <p className="text-[11px] tabular-nums text-slate-500">
                          {t("groups.createdAt", {
                            time: formatTime(g.created_at),
                          })}
                        </p>
                      </div>
                    </div>
                  </div>

                  {g.note && (
                    <p className="line-clamp-2 text-xs leading-5 text-slate-400" title={g.note}>
                      {g.note}
                    </p>
                  )}

                  <div className="flex flex-wrap gap-1.5">
                    <button
                      type="button"
                      onClick={() =>
                        onNavigate("devices", { group: String(g.id) })
                      }
                      title={t("groups.viewDevicesTitle")}
                      className="rounded-md transition hover:brightness-115"
                    >
                      <ToneBadge tone="blue" className="font-mono tabular-nums">
                        <Monitor className="h-3 w-3" />
                        <span>
                          {g.device_count === 1
                            ? t("groups.deviceCountOne")
                            : t("groups.deviceCount", {
                                count: g.device_count,
                              })}
                        </span>
                      </ToneBadge>
                    </button>

                    <button
                      type="button"
                      disabled={memberList.length === 0}
                      onClick={() => setMembersModalGroup(g)}
                      title={
                        memberList.length > 0
                          ? t("groups.viewAllMembersTitle", {
                              count: memberList.length,
                            })
                          : undefined
                      }
                      className="rounded-md transition hover:brightness-115 disabled:cursor-default disabled:hover:brightness-100"
                    >
                      <ToneBadge tone="slate" className="font-mono tabular-nums">
                        <UsersIcon className="h-3 w-3" />
                        <span>
                          {memberList.length === 1
                            ? t("groups.memberCountOne")
                            : t("groups.memberCount", {
                                count: memberList.length,
                              })}
                        </span>
                      </ToneBadge>
                    </button>

                    {g.strategy_name && (
                      <button
                        type="button"
                        onClick={() =>
                          currentUser.is_admin && onNavigate("strategies")
                        }
                        disabled={!currentUser.is_admin}
                        title={
                          currentUser.is_admin
                            ? t("groups.viewPolicyTitle")
                            : undefined
                        }
                        className="rounded-md transition hover:brightness-115 disabled:cursor-default disabled:hover:brightness-100"
                      >
                        <ToneBadge tone="violet">
                          <SlidersHorizontal className="h-3 w-3" />
                          <span>
                            {t("groups.policyBadge", { name: g.strategy_name })}
                          </span>
                        </ToneBadge>
                      </button>
                    )}

                    {currentUser.is_admin && g.relay_node_name && (
                      <ToneBadge tone="cyan">
                        <Globe className="h-3 w-3" />
                        <span>
                          {t("groups.relayBadge", { name: g.relay_node_name })}
                        </span>
                      </ToneBadge>
                    )}

                    {g.watermark_enabled && (
                      <ToneBadge tone="amber">
                        <Shield className="h-3 w-3" />
                        <span>{t("groups.watermarkBadge")}</span>
                      </ToneBadge>
                    )}
                  </div>

                  {memberList.length > 0 && (
                    <div className="flex flex-wrap gap-1 pt-1">
                      {memberList.slice(0, 6).map((m) => (
                        <span
                          key={m.user_id}
                          className="inline-flex items-center gap-1 rounded-md bg-slate-950 px-2 py-0.5 text-[11px] text-slate-300"
                        >
                          <span>
                            {userNameMap.get(m.user_id) ?? `UID ${m.user_id}`}
                          </span>
                          {renderRoleBadge(m.role)}
                        </span>
                      ))}
                      {memberList.length > 6 && (
                        <button
                          type="button"
                          onClick={() => setMembersModalGroup(g)}
                          title={t("groups.viewAllMembersTitle", {
                            count: memberList.length,
                          })}
                          className="rounded-md border border-slate-700/80 bg-slate-950 px-2 py-0.5 text-[11px] font-medium text-blue-300 transition hover:border-blue-500/50 hover:bg-blue-500/10"
                        >
                          +{memberList.length - 6}
                        </button>
                      )}
                    </div>
                  )}
                </div>

                {currentUser.is_admin && (
                  <div className="mt-4 flex items-center justify-end gap-2 border-t border-slate-800/80 pt-3">
                    <button
                      type="button"
                      onClick={() => {
                        setEditing(g);
                        setModalOpen(true);
                      }}
                      className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2.5 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                      <span>{t("common.edit")}</span>
                    </button>
                    <button
                      type="button"
                      disabled={deletingId === g.id}
                      onClick={() => void handleDelete(g)}
                      className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 hover:bg-rose-500/20 disabled:opacity-50"
                    >
                      {deletingId === g.id ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="h-3.5 w-3.5" />
                      )}
                      <span>{t("common.delete")}</span>
                    </button>
                  </div>
                )}
              </article>
            );
          })}
        </div>
      )}

      {/* Read-only Members List Modal */}
      <Modal
        open={Boolean(membersModalGroup)}
        onClose={() => setMembersModalGroup(null)}
        title={t("groups.membersModalTitle", {
          name: membersModalGroup?.name ?? "",
        })}
        size="sm"
        footer={
          <button
            type="button"
            onClick={() => setMembersModalGroup(null)}
            className="rounded-lg bg-blue-600 px-4 py-2 text-xs font-medium text-white hover:bg-blue-500"
          >
            {t("common.close")}
          </button>
        }
      >
        {membersModalGroup && (
          <div className="max-h-72 space-y-1.5 overflow-y-auto">
            {getGroupMembers(membersModalGroup).map((m) => (
              <div
                key={m.user_id}
                className="flex items-center justify-between gap-2 rounded-lg border border-slate-800/80 bg-slate-950/60 px-3 py-2 text-xs"
              >
                <span className="truncate text-slate-200">
                  {userNameMap.get(m.user_id) ?? `UID ${m.user_id}`}
                </span>
                {renderRoleBadge(m.role)}
              </div>
            ))}
          </div>
        )}
      </Modal>

      {/* Create / Edit Group Modal */}
      <Modal
        open={modalOpen}
        onClose={() => {
          if (!submitting) {
            setModalOpen(false);
            setEditing(null);
          }
        }}
        closeOnBackdrop={false}
        title={
          editing
            ? t("groups.modal.editTitle", { name: editing.name })
            : t("groups.modal.createTitle")
        }
        size="md"
        footer={
          <>
            <button
              type="button"
              disabled={submitting}
              onClick={() => {
                if (!submitting) {
                  setModalOpen(false);
                  setEditing(null);
                }
              }}
              className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
            >
              {t("common.cancel")}
            </button>
            <button
              type="submit"
              form="group-upsert-form"
              disabled={submitting}
              className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
            >
              {submitting ? (
                <Loader2 className="h-4 w-4 animate-spin" />
              ) : (
                <Save className="h-4 w-4" />
              )}
              <span>
                {submitting ? t("common.saving") : t("groups.modal.saveBtn")}
              </span>
            </button>
          </>
        }
      >
        <form id="group-upsert-form" onSubmit={handleSubmit} className="space-y-4">
          {formError && (
            <div
              role="alert"
              className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
            >
              {formError}
            </div>
          )}

          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("groups.field.name")} <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => {
                setName(e.target.value);
                if (formError) setFormError("");
              }}
              placeholder={t("groups.field.namePlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>

          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.field.note")}
              </span>
              <input
                type="text"
                value={note}
                onChange={(e) => setNote(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("groups.field.strategy")}
              </span>
              <select
                value={strategyId}
                onChange={(e) => setStrategyId(e.target.value)}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                <option value="">{t("groups.field.strategyNone")}</option>
                {strategies.map((s) => (
                  <option key={s.id} value={s.id}>
                    {s.name}
                  </option>
                ))}
              </select>
            </label>
          </div>

          {currentUser.is_admin && (
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("groups.field.relay")}
              </span>
              {loadingRelays && relayNodes.length === 0 ? (
                <div className="flex items-center gap-2 rounded-lg border border-slate-800 bg-slate-950/60 px-3 py-2 text-xs text-slate-400">
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                  <span>{t("groups.loadingRelays")}</span>
                </div>
              ) : (
                <select
                  value={relayNodeId}
                  onChange={(e) => setRelayNodeId(e.target.value)}
                  className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
                >
                  <option value="">{t("groups.field.relayAuto")}</option>
                  {relayNodes.map((r) => {
                    const statusSuffix = !r.enabled
                      ? ` [${t("system.relays.badgeDisabled")}]`
                      : r.last_checked_at != null && !r.healthy
                        ? ` [${t("system.relays.badgeUnhealthy")}]`
                        : "";
                    return (
                      <option key={r.id} value={r.id}>
                        {r.name} ({r.host}){statusSuffix}
                      </option>
                    );
                  })}
                </select>
              )}
            </label>
          )}

          <label className="flex cursor-pointer items-start gap-2.5 rounded-xl border border-slate-800 bg-slate-950/60 px-3 py-2.5 text-xs transition hover:border-slate-700">
            <input
              type="checkbox"
              checked={watermarkEnabled}
              onChange={(e) => setWatermarkEnabled(e.target.checked)}
              className="mt-0.5 h-4 w-4 shrink-0 rounded border-slate-700 bg-slate-950 text-blue-600"
            />
            <span className="space-y-0.5">
              <span className="block font-medium text-slate-200">
                {t("groups.field.watermark")}
              </span>
              <span className="block text-[11px] leading-relaxed text-slate-400">
                {t("groups.field.watermarkHint")}
              </span>
            </span>
          </label>

          <div>
            <span className="mb-2 block text-xs font-medium text-slate-300">
              {t("groups.field.members")}
            </span>
            {users.length > 5 && (
              <div className="relative mb-2">
                <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-slate-500" />
                <input
                  type="text"
                  value={memberSearch}
                  onChange={(e) => setMemberSearch(e.target.value)}
                  placeholder={t("groups.searchMembersPlaceholder")}
                  className="w-full rounded-lg border border-slate-700/80 bg-slate-950 py-1.5 pr-8 pl-8 text-xs text-slate-100 outline-none focus:border-blue-500"
                />
                {memberSearch && (
                  <button
                    type="button"
                    onClick={() => setMemberSearch("")}
                    aria-label={t("common.clearSearch")}
                    className="absolute top-1/2 right-2 -translate-y-1/2 rounded p-0.5 text-slate-400 hover:text-slate-200"
                  >
                    <X className="h-3.5 w-3.5" />
                  </button>
                )}
              </div>
            )}
            <div className="max-h-56 space-y-1 overflow-y-auto rounded-xl border border-slate-800 bg-slate-950/60 p-2.5">
              {filteredUsers.map((u) => {
                const role = memberRoles[u.id];
                const checked = role !== undefined;
                return (
                  <div
                    key={u.id}
                    className="flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-sm hover:bg-slate-900"
                  >
                    <label className="flex min-w-0 flex-1 cursor-pointer items-center gap-2.5">
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => toggleUser(u.id)}
                        className="h-4 w-4 shrink-0 rounded border-slate-700 bg-slate-950 text-blue-600"
                      />
                      <span className="truncate text-slate-200">
                        {u.display_name || u.name}
                      </span>
                      <span className="shrink-0 font-mono text-xs text-slate-500">
                        @{u.name}
                      </span>
                    </label>
                    {checked && (
                      <select
                        aria-label={`${u.display_name || u.name} role`}
                        value={role}
                        onChange={(e) =>
                          setUserRole(u.id, e.target.value as DeviceGroupRole)
                        }
                        className="rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs text-slate-200 outline-none focus:border-blue-500"
                      >
                        <option value="view_only">
                          {t("groups.role.viewOnly")}
                        </option>
                        <option value="control">
                          {t("groups.role.control")}
                        </option>
                        <option value="manage">
                          {t("groups.role.manage")}
                        </option>
                      </select>
                    )}
                  </div>
                );
              })}
            </div>
          </div>
        </form>
      </Modal>
    </div>
  );
}
