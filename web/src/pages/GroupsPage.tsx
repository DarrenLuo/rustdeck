import { useEffect, useState, type FormEvent } from "react";
import {
  FolderKanban,
  Globe,
  Monitor,
  Pencil,
  Plus,
  Save,
  Shield,
  SlidersHorizontal,
  Trash2,
  Users as UsersIcon,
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
import { ToneBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { formatTime } from "../utils/format";

interface GroupsPageProps {
  currentUser: User;
  groups: DeviceGroup[];
  users: User[];
  strategies: Strategy[];
  onRefresh: () => Promise<void>;
}

export function GroupsPage({
  currentUser,
  groups,
  users,
  strategies,
  onRefresh,
}: GroupsPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();

  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<DeviceGroup | null>(null);
  const [name, setName] = useState("");
  const [note, setNote] = useState("");
  const [strategyId, setStrategyId] = useState("");
  const [relayNodeId, setRelayNodeId] = useState("");
  const [relayNodes, setRelayNodes] = useState<RelayNode[]>([]);
  const [watermarkEnabled, setWatermarkEnabled] = useState(false);
  const [memberRoles, setMemberRoles] = useState<Record<number, DeviceGroupRole>>({});
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!currentUser.is_admin || !modalOpen) return;
    let active = true;
    void listRelayNodes()
      .then((list) => {
        if (active) setRelayNodes(list);
      })
      .catch((err) => {
        if (active) {
          showToast(
            err instanceof Error ? err.message : t("system.relays.loadFailed"),
            "error",
          );
        }
      });
    return () => {
      active = false;
    };
  }, [currentUser.is_admin, modalOpen, showToast, t]);

  useEffect(() => {
    if (!modalOpen) return;
    if (editing) {
      setName(editing.name || "");
      setNote(editing.note || "");
      setStrategyId(editing.strategy_id != null ? String(editing.strategy_id) : "");
      setRelayNodeId(editing.relay_node_id != null ? String(editing.relay_node_id) : "");
      setWatermarkEnabled(Boolean(editing.watermark_enabled));
      const rolesMap: Record<number, DeviceGroupRole> = {};
      if (editing.members && editing.members.length > 0) {
        for (const m of editing.members) {
          rolesMap[m.user_id] = m.role || "control";
        }
      } else {
        for (const uid of editing.user_ids ?? []) {
          rolesMap[uid] = "control";
        }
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
      showToast(t("groups.errNameRequired"), "warning");
      return;
    }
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
      showToast(
        err instanceof Error ? err.message : t("groups.saveFailed"),
        "error",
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
    try {
      await deleteGroup(group.id);
      showToast(t("groups.delete.success"), "success");
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("groups.delete.failed"),
        "error",
      );
    }
  };

  const userNameMap = new Map<number, string>();
  for (const u of users) {
    userNameMap.set(u.id, u.display_name ? `${u.display_name} (@${u.name})` : u.name);
  }

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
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

      {groups.length === 0 ? (
        <div className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-12 text-center text-sm text-slate-500">
          {t("groups.empty")}
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2 xl:grid-cols-3">
          {groups.map((g) => (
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
                    <div>
                      <h3 className="font-semibold text-slate-100">{g.name}</h3>
                      <p className="text-[11px] text-slate-500">
                        {t("groups.createdAt", { time: formatTime(g.created_at) })}
                      </p>
                    </div>
                  </div>
                </div>

                {g.note && (
                  <p className="text-xs leading-5 text-slate-400">{g.note}</p>
                )}

                <div className="flex flex-wrap gap-1.5">
                  <ToneBadge tone="blue" className="font-mono">
                    <Monitor className="h-3 w-3" />
                    <span>
                      {g.device_count === 1
                        ? t("groups.deviceCountOne")
                        : t("groups.deviceCount", { count: g.device_count })}
                    </span>
                  </ToneBadge>
                  <ToneBadge tone="slate" className="font-mono">
                    <UsersIcon className="h-3 w-3" />
                    <span>
                      {g.user_ids.length === 1
                        ? t("groups.memberCountOne")
                        : t("groups.memberCount", { count: g.user_ids.length })}
                    </span>
                  </ToneBadge>
                  {g.strategy_name && (
                    <ToneBadge tone="violet">
                      <SlidersHorizontal className="h-3 w-3" />
                      <span>
                        {t("groups.policyBadge", { name: g.strategy_name })}
                      </span>
                    </ToneBadge>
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

                {(() => {
                  const list: DeviceGroupMember[] =
                    g.members && g.members.length > 0
                      ? g.members
                      : g.user_ids.map((uid) => ({
                          user_id: uid,
                          role: "control" as const,
                        }));
                  if (list.length === 0) return null;
                  return (
                    <div className="flex flex-wrap gap-1 pt-1">
                      {list.slice(0, 6).map((m) => (
                        <span
                          key={m.user_id}
                          className="inline-flex items-center gap-1 rounded-md bg-slate-950 px-2 py-0.5 text-[11px] text-slate-300"
                        >
                          <span>{userNameMap.get(m.user_id) ?? `UID ${m.user_id}`}</span>
                          <span
                            className={`rounded px-1 py-0 text-[10px] font-medium ${
                              m.role === "manage"
                                ? "bg-violet-500/20 text-violet-300"
                                : m.role === "view_only"
                                  ? "bg-amber-500/20 text-amber-300"
                                  : "bg-cyan-500/15 text-cyan-300"
                            }`}
                          >
                            {m.role === "manage"
                              ? t("groups.role.manageShort")
                              : m.role === "view_only"
                                ? t("groups.role.viewOnlyShort")
                                : t("groups.role.controlShort")}
                          </span>
                        </span>
                      ))}
                      {list.length > 6 && (
                        <span className="rounded-md bg-slate-950 px-2 py-0.5 text-[11px] text-slate-500">
                          +{list.length - 6}
                        </span>
                      )}
                    </div>
                  );
                })()}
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
                    onClick={() => handleDelete(g)}
                    className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 hover:bg-rose-500/20"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                    <span>{t("common.delete")}</span>
                  </button>
                </div>
              )}
            </article>
          ))}
        </div>
      )}

      <Modal
        open={modalOpen}
        onClose={() => {
          if (!submitting) {
            setModalOpen(false);
            setEditing(null);
          }
        }}
        closeOnBackdrop={!submitting}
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
              <Save className="h-4 w-4" />
              <span>{submitting ? t("common.saving") : t("groups.modal.saveBtn")}</span>
            </button>
          </>
        }
      >
        <form id="group-upsert-form" onSubmit={handleSubmit} className="space-y-4">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("groups.field.name")} <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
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

          {(relayNodes.length > 0 || relayNodeId !== "") && (
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("groups.field.relay")}
              </span>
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
            <div className="max-h-56 space-y-1 overflow-y-auto rounded-xl border border-slate-800 bg-slate-950/60 p-2.5">
              {users.map((u) => {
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
                        value={role}
                        onChange={(e) =>
                          setUserRole(u.id, e.target.value as DeviceGroupRole)
                        }
                        className="rounded-md border border-slate-700 bg-slate-950 px-2 py-1 text-xs text-slate-200 outline-none focus:border-blue-500"
                      >
                        <option value="view_only">{t("groups.role.viewOnly")}</option>
                        <option value="control">{t("groups.role.control")}</option>
                        <option value="manage">{t("groups.role.manage")}</option>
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
