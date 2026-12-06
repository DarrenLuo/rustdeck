import { useEffect, useState, type FormEvent } from "react";
import { Save } from "lucide-react";
import { createSharedAB, updateSharedAB } from "../../api/addressbook";
import type { AddressBook, User } from "../../api/types";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";

interface SharedAbModalProps {
  open: boolean;
  editing: AddressBook | null;
  currentUserId: number;
  users: User[];
  onClose: () => void;
  onSuccess: (guid?: string) => Promise<void>;
}

export function SharedAbModal({
  open,
  editing,
  currentUserId,
  users,
  onClose,
  onSuccess,
}: SharedAbModalProps) {
  const { showToast } = useToast();
  const [name, setName] = useState("");
  const [note, setNote] = useState("");
  const [password, setPassword] = useState("");
  const [shareRules, setShareRules] = useState<Record<number, number>>({});
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    if (editing) {
      setName(editing.name || "");
      setNote(editing.note || "");
      setPassword(editing.default_password || "");
      const map: Record<number, number> = {};
      for (const s of editing.shares ?? []) {
        map[s.user_id] = s.rule;
      }
      setShareRules(map);
    } else {
      setName("");
      setNote("");
      setPassword("");
      setShareRules({});
    }
  }, [open, editing]);

  const candidateUsers = users.filter(
    (u) => u.id !== (editing?.owner_id ?? currentUserId),
  );

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmed = name.trim();
    if (!trimmed) {
      showToast("请输入共享地址簿名称", "warning");
      return;
    }
    const shares = Object.entries(shareRules)
      .filter(([, rule]) => rule > 0)
      .map(([uid, rule]) => ({ user_id: Number(uid), rule }));

    setSubmitting(true);
    try {
      if (editing) {
        await updateSharedAB(editing.guid, {
          name: trimmed,
          note: note.trim(),
          password,
          shares,
        });
        showToast("共享地址簿已更新", "success");
        onClose();
        await onSuccess(editing.guid);
      } else {
        const created = await createSharedAB({
          name: trimmed,
          note: note.trim(),
          password,
          shares,
        });
        showToast("共享地址簿已创建", "success");
        onClose();
        await onSuccess(created.guid);
      }
    } catch (err) {
      showToast(err instanceof Error ? err.message : "操作失败", "error");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={editing ? `编辑共享地址簿 · ${editing.name}` : "新建共享地址簿"}
      subtitle="配置共享成员的只读 (R)、读写 (RW) 或完全控制 (F) 权限"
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
            form="shared-ab-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            <Save className="h-4 w-4" />
            <span>{submitting ? "保存中..." : "保存"}</span>
          </button>
        </>
      }
    >
      <form id="shared-ab-form" onSubmit={handleSubmit} className="space-y-4">
        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            地址簿名称 <span className="text-rose-400">*</span>
          </span>
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder="例如 运维共享机房"
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </label>

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">备注说明</span>
            <input
              type="text"
              value={note}
              onChange={(e) => setNote(e.target.value)}
              placeholder="可选描述"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              默认访问密码（可选）
            </span>
            <input
              type="text"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder="留空不设默认密码"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <div>
          <span className="mb-2 block text-xs font-medium text-slate-300">
            共享授权成员
          </span>
          {candidateUsers.length === 0 ? (
            <p className="rounded-xl border border-slate-800 bg-slate-950/60 p-3 text-xs text-slate-500">
              暂无其他可共享用户
            </p>
          ) : (
            <div className="max-h-56 space-y-1.5 overflow-y-auto rounded-xl border border-slate-800 bg-slate-950/60 p-2.5">
              {candidateUsers.map((u) => {
                const rule = shareRules[u.id] ?? 0;
                return (
                  <div
                    key={u.id}
                    className="flex items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 hover:bg-slate-900"
                  >
                    <div className="min-w-0">
                      <div className="truncate text-xs font-medium text-slate-200">
                        {u.display_name || u.name}
                      </div>
                      <div className="truncate font-mono text-[11px] text-slate-500">
                        @{u.name}
                      </div>
                    </div>
                    <select
                      value={rule}
                      onChange={(e) =>
                        setShareRules((prev) => ({
                          ...prev,
                          [u.id]: Number(e.target.value),
                        }))
                      }
                      className="rounded-lg border border-slate-700 bg-slate-900 px-2.5 py-1 text-xs text-slate-200 outline-none focus:border-blue-500"
                    >
                      <option value={0}>不共享</option>
                      <option value={1}>只读 (R)</option>
                      <option value={2}>读写 (RW)</option>
                      <option value={3}>完全控制 (F)</option>
                    </select>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </form>
    </Modal>
  );
}
