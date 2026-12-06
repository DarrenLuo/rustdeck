import { useEffect, useState, type FormEvent } from "react";
import { Save } from "lucide-react";
import type { User } from "../../api/types";
import { createUser, updateUser } from "../../api/users";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";

interface UserFormModalProps {
  open: boolean;
  editing: User | null;
  currentUserId: number;
  onClose: () => void;
  onSuccess: () => Promise<void>;
}

export function UserFormModal({
  open,
  editing,
  currentUserId,
  onClose,
  onSuccess,
}: UserFormModalProps) {
  const { showToast } = useToast();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [email, setEmail] = useState("");
  const [note, setNote] = useState("");
  const [isAdmin, setIsAdmin] = useState(false);
  const [status, setStatus] = useState(1);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    if (editing) {
      setUsername(editing.name);
      setPassword("");
      setDisplayName(editing.display_name || "");
      setEmail(editing.email || "");
      setNote(editing.note || "");
      setIsAdmin(editing.is_admin);
      setStatus(editing.status);
    } else {
      setUsername("");
      setPassword("");
      setDisplayName("");
      setEmail("");
      setNote("");
      setIsAdmin(false);
      setStatus(1);
    }
  }, [open, editing]);

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!editing && (!username.trim() || password.length < 4)) {
      showToast("请输入用户名以及至少 4 位初始密码", "warning");
      return;
    }
    if (editing && password && password.length < 4) {
      showToast("重置密码长度至少为 4 位", "warning");
      return;
    }
    setSubmitting(true);
    try {
      if (editing) {
        await updateUser(editing.id, {
          display_name: displayName.trim(),
          email: email.trim(),
          note: note.trim(),
          status,
          is_admin: isAdmin,
          password: password || undefined,
        });
        showToast("用户信息已更新", "success");
      } else {
        await createUser({
          username: username.trim(),
          password,
          display_name: displayName.trim(),
          email: email.trim(),
          note: note.trim(),
          is_admin: isAdmin,
        });
        showToast("用户已创建", "success");
      }
      onClose();
      await onSuccess();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "保存失败", "error");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={editing ? `编辑用户 · @${editing.name}` : "新建用户账号"}
      size="md"
      footer={
        <>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
          >
            取消
          </button>
          <button
            type="submit"
            form="user-upsert-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            <Save className="h-4 w-4" />
            <span>{submitting ? "保存中..." : "保存"}</span>
          </button>
        </>
      }
    >
      <form id="user-upsert-form" onSubmit={handleSubmit} className="space-y-4">
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              用户名 <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={username}
              disabled={Boolean(editing)}
              onChange={(e) => setUsername(e.target.value)}
              placeholder="例如 alice"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500 disabled:opacity-60"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {editing ? "重置密码（留空不修改）" : "初始密码（至少 4 位）*"}
            </span>
            <input
              type="password"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder={editing ? "留空保持原密码" : "输入初始密码"}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">显示名称</span>
            <input
              type="text"
              value={displayName}
              onChange={(e) => setDisplayName(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">邮箱</span>
            <input
              type="email"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">备注</span>
          <input
            type="text"
            value={note}
            onChange={(e) => setNote(e.target.value)}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </label>

        <div className="flex flex-wrap items-center gap-6 pt-1">
          <label className="flex items-center gap-2 text-sm text-slate-300">
            <input
              type="checkbox"
              checked={isAdmin}
              disabled={editing?.id === currentUserId}
              onChange={(e) => setIsAdmin(e.target.checked)}
              className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
            />
            <span>管理员权限</span>
          </label>

          {editing && editing.id !== currentUserId && (
            <label className="flex items-center gap-2 text-sm text-slate-300">
              <span>状态:</span>
              <select
                value={status}
                onChange={(e) => setStatus(Number(e.target.value))}
                className="rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-1 text-xs text-slate-100"
              >
                <option value={1}>正常</option>
                <option value={0}>已禁用</option>
              </select>
            </label>
          )}
        </div>
      </form>
    </Modal>
  );
}
