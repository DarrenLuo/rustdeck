import { useState } from "react";
import { Pencil, Plus, ShieldOff, Trash2, UserCheck, UserX } from "lucide-react";
import type { User } from "../api/types";
import { deleteUser, resetUserTwoFa, updateUser } from "../api/users";
import { useConfirm } from "../components/ConfirmDialog";
import { ToneBadge, TwoFaBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { UserFormModal } from "../components/users/UserFormModal";
import { useI18n } from "../i18n";
import { formatTime } from "../utils/format";

interface UsersPageProps {
  currentUser: User;
  users: User[];
  onRefresh: () => Promise<void>;
}

export function UsersPage({ currentUser, users, onRefresh }: UsersPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<User | null>(null);

  if (!currentUser.is_admin) {
    return (
      <div className="rounded-2xl border border-slate-800 bg-slate-900/75 p-12 text-center text-sm text-slate-400">
        {t("users.adminOnly")}
      </div>
    );
  }

  const handleToggleStatus = async (u: User) => {
    const nextStatus = u.status === 1 ? 0 : 1;
    const ok = await confirm({
      title:
        nextStatus === 0 ? t("users.disableTitle") : t("users.enableTitle"),
      message:
        nextStatus === 0
          ? t("users.disableConfirm", { name: u.name })
          : t("users.enableConfirm", { name: u.name }),
      confirmText:
        nextStatus === 0 ? t("users.disableBtn") : t("users.enableBtn"),
      danger: nextStatus === 0,
    });
    if (!ok) return;
    try {
      await updateUser(u.id, { status: nextStatus });
      showToast(
        nextStatus === 1 ? t("users.enabledToast") : t("users.disabledToast"),
        "success",
      );
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("users.actionFailed"),
        "error",
      );
    }
  };

  const handleResetTwoFa = async (u: User) => {
    const ok = await confirm({
      title: t("users.resetTwoFaTitle"),
      message: t("users.resetTwoFaConfirm", { name: u.name }),
      confirmText: t("users.resetTwoFaBtn"),
      danger: true,
    });
    if (!ok) return;
    try {
      await resetUserTwoFa(u.id);
      showToast(t("users.resetTwoFaToast", { name: u.name }), "success");
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("users.resetFailed"),
        "error",
      );
    }
  };

  const handleDelete = async (u: User) => {
    if (u.id === currentUser.id) return;
    const ok = await confirm({
      title: t("users.deleteTitle"),
      message: t("users.deleteConfirm", { name: u.name }),
      confirmText: t("users.deleteConfirmBtn"),
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteUser(u.id);
      showToast(t("users.deletedToast"), "success");
      await onRefresh();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("users.deleteFailed"),
        "error",
      );
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div>
          <h2 className="text-sm font-semibold text-slate-100">
            {t("users.listTitle", { count: users.length })}
          </h2>
          <p className="mt-0.5 text-xs text-slate-400">{t("users.listDesc")}</p>
        </div>
        <button
          type="button"
          onClick={() => {
            setEditing(null);
            setModalOpen(true);
          }}
          className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-sm font-medium text-white hover:bg-blue-500"
        >
          <Plus className="h-4 w-4" />
          <span>{t("users.createBtn")}</span>
        </button>
      </div>

      <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead>
              <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
                <th className="px-4 py-3">{t("users.tableUser")}</th>
                <th className="px-4 py-3">{t("users.tableRoleSecurity")}</th>
                <th className="px-4 py-3">{t("users.tableEmailNote")}</th>
                <th className="px-4 py-3">{t("users.tableCreatedAt")}</th>
                <th className="px-4 py-3 text-right">
                  {t("users.tableActions")}
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-slate-800/70">
              {users.map((u) => {
                const isSelf = u.id === currentUser.id;
                return (
                  <tr key={u.id} className="hover:bg-slate-800/30">
                    <td className="px-4 py-3.5">
                      <div className="flex items-center gap-2">
                        <span className="font-medium text-slate-100">
                          {u.display_name || u.name}
                        </span>
                        {isSelf && (
                          <ToneBadge tone="cyan">
                            {t("users.currentAccountBadge")}
                          </ToneBadge>
                        )}
                      </div>
                      <div className="mt-0.5 font-mono text-xs text-slate-400">
                        @{u.name}
                      </div>
                    </td>
                    <td className="px-4 py-3.5">
                      <div className="flex flex-wrap gap-1.5">
                        <ToneBadge tone={u.is_admin ? "blue" : "slate"}>
                          {u.is_admin
                            ? t("common.admin")
                            : t("users.roleStandard")}
                        </ToneBadge>
                        <ToneBadge tone={u.status === 1 ? "emerald" : "rose"}>
                          {u.status === 1
                            ? t("users.statusActive")
                            : t("users.statusDisabled")}
                        </ToneBadge>
                        <TwoFaBadge enabled={u.totp_enabled} />
                      </div>
                    </td>
                    <td className="px-4 py-3.5 text-xs text-slate-400">
                      <div>{u.email || "-"}</div>
                      {u.note && (
                        <div className="mt-0.5 text-slate-500">{u.note}</div>
                      )}
                    </td>
                    <td className="px-4 py-3.5 font-mono text-xs text-slate-400">
                      {formatTime(u.created_at)}
                    </td>
                    <td className="px-4 py-3.5">
                      <div className="flex flex-wrap items-center justify-end gap-1.5">
                        {u.totp_enabled && (
                          <button
                            type="button"
                            onClick={() => handleResetTwoFa(u)}
                            className="inline-flex items-center gap-1 rounded-lg border border-amber-500/35 bg-amber-500/12 px-2.5 py-1.5 text-xs font-medium text-amber-300 hover:bg-amber-500/20"
                            title={t("users.resetTwoFaTooltip")}
                          >
                            <ShieldOff className="h-3.5 w-3.5" />
                            <span>{t("users.resetTwoFaBtn")}</span>
                          </button>
                        )}
                        {!isSelf && (
                          <button
                            type="button"
                            onClick={() => handleToggleStatus(u)}
                            className="rounded-lg border border-slate-700 bg-slate-800 p-1.5 text-slate-300 hover:bg-slate-700"
                            title={
                              u.status === 1
                                ? t("users.disableTooltip")
                                : t("users.enableTooltip")
                            }
                          >
                            {u.status === 1 ? (
                              <UserX className="h-3.5 w-3.5 text-amber-300" />
                            ) : (
                              <UserCheck className="h-3.5 w-3.5 text-emerald-300" />
                            )}
                          </button>
                        )}
                        <button
                          type="button"
                          onClick={() => {
                            setEditing(u);
                            setModalOpen(true);
                          }}
                          className="rounded-lg border border-slate-700 bg-slate-800 p-1.5 text-slate-300 hover:bg-slate-700"
                          title={t("users.editTooltip")}
                        >
                          <Pencil className="h-3.5 w-3.5" />
                        </button>
                        <button
                          type="button"
                          disabled={isSelf}
                          onClick={() => handleDelete(u)}
                          className="rounded-lg border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-35"
                          title={
                            isSelf
                              ? t("users.cannotDeleteSelfTooltip")
                              : t("users.deleteTooltip")
                          }
                        >
                          <Trash2 className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </div>

      <UserFormModal
        open={modalOpen}
        editing={editing}
        currentUserId={currentUser.id}
        onClose={() => setModalOpen(false)}
        onSuccess={onRefresh}
      />
    </div>
  );
}
