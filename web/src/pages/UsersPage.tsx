import { useState } from "react";
import { Pencil, Plus, ShieldOff, Trash2, UserCheck, UserX } from "lucide-react";
import type { User } from "../api/types";
import { deleteUser, resetUserTwoFa, updateUser } from "../api/users";
import { useConfirm } from "../components/ConfirmDialog";
import { ToneBadge, TwoFaBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import { UserFormModal } from "../components/users/UserFormModal";
import { formatTime } from "../utils/format";

interface UsersPageProps {
  currentUser: User;
  users: User[];
  onRefresh: () => Promise<void>;
}

export function UsersPage({ currentUser, users, onRefresh }: UsersPageProps) {
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<User | null>(null);

  if (!currentUser.is_admin) {
    return (
      <div className="rounded-2xl border border-slate-800 bg-slate-900/75 p-12 text-center text-sm text-slate-400">
        仅管理员可访问用户管理页面
      </div>
    );
  }

  const handleToggleStatus = async (u: User) => {
    const nextStatus = u.status === 1 ? 0 : 1;
    const ok = await confirm({
      title: nextStatus === 0 ? "禁用用户账号" : "启用用户账号",
      message:
        nextStatus === 0
          ? `确认禁用用户「${u.name}」？禁用后该账号将无法登录控制台与客户端。`
          : `确认重新启用用户「${u.name}」？`,
      confirmText: nextStatus === 0 ? "禁用" : "启用",
      danger: nextStatus === 0,
    });
    if (!ok) return;
    try {
      await updateUser(u.id, { status: nextStatus });
      showToast(nextStatus === 1 ? "账号已启用" : "账号已禁用", "success");
      await onRefresh();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "操作失败", "error");
    }
  };

  const handleResetTwoFa = async (u: User) => {
    const ok = await confirm({
      title: "管理员重置 2FA",
      message: `确认强制关闭用户「${u.name}」的双因素认证 (2FA)？重置后该用户可直接使用密码登录并重新绑定验证器。`,
      confirmText: "重置 2FA",
      danger: true,
    });
    if (!ok) return;
    try {
      await resetUserTwoFa(u.id);
      showToast(`已重置用户 ${u.name} 的 2FA`, "success");
      await onRefresh();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "重置失败", "error");
    }
  };

  const handleDelete = async (u: User) => {
    if (u.id === currentUser.id) return;
    const ok = await confirm({
      title: "删除用户",
      message: `确定永久删除用户「${u.name}」？该用户的令牌与个人地址簿将一并清理。`,
      confirmText: "永久删除",
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteUser(u.id);
      showToast("用户已删除", "success");
      await onRefresh();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "删除失败", "error");
    }
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-slate-800/90 bg-slate-900/75 p-4">
        <div>
          <h2 className="text-sm font-semibold text-slate-100">
            系统用户 ({users.length})
          </h2>
          <p className="mt-0.5 text-xs text-slate-400">
            管理控制台与 RustDesk 客户端账号、管理员权限、启停状态及 2FA 重置
          </p>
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
          <span>新建用户</span>
        </button>
      </div>

      <div className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
        <div className="overflow-x-auto">
          <table className="w-full border-collapse text-left text-sm">
            <thead>
              <tr className="border-b border-slate-800 bg-slate-950/60 text-xs font-medium text-slate-400">
                <th className="px-4 py-3">用户名 / 显示名</th>
                <th className="px-4 py-3">角色与安全</th>
                <th className="px-4 py-3">邮箱 / 备注</th>
                <th className="px-4 py-3">创建时间</th>
                <th className="px-4 py-3 text-right">操作</th>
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
                        {isSelf && <ToneBadge tone="cyan">当前账号</ToneBadge>}
                      </div>
                      <div className="mt-0.5 font-mono text-xs text-slate-400">
                        @{u.name}
                      </div>
                    </td>
                    <td className="px-4 py-3.5">
                      <div className="flex flex-wrap gap-1.5">
                        <ToneBadge tone={u.is_admin ? "blue" : "slate"}>
                          {u.is_admin ? "管理员" : "普通用户"}
                        </ToneBadge>
                        <ToneBadge tone={u.status === 1 ? "emerald" : "rose"}>
                          {u.status === 1 ? "正常" : "已禁用"}
                        </ToneBadge>
                        <TwoFaBadge enabled={u.totp_enabled} />
                      </div>
                    </td>
                    <td className="px-4 py-3.5 text-xs text-slate-400">
                      <div>{u.email || "-"}</div>
                      {u.note && <div className="mt-0.5 text-slate-500">{u.note}</div>}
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
                            title="强制重置该用户 2FA"
                          >
                            <ShieldOff className="h-3.5 w-3.5" />
                            <span>重置 2FA</span>
                          </button>
                        )}
                        {!isSelf && (
                          <button
                            type="button"
                            onClick={() => handleToggleStatus(u)}
                            className="rounded-lg border border-slate-700 bg-slate-800 p-1.5 text-slate-300 hover:bg-slate-700"
                            title={u.status === 1 ? "禁用账号" : "启用账号"}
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
                          title="编辑用户 / 重置密码"
                        >
                          <Pencil className="h-3.5 w-3.5" />
                        </button>
                        <button
                          type="button"
                          disabled={isSelf}
                          onClick={() => handleDelete(u)}
                          className="rounded-lg border border-rose-500/30 bg-rose-500/10 p-1.5 text-rose-300 hover:bg-rose-500/20 disabled:cursor-not-allowed disabled:opacity-35"
                          title={isSelf ? "不可删除当前登录账号" : "删除用户"}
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
