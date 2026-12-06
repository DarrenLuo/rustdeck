import { useEffect, useState, type FormEvent } from "react";
import { Save } from "lucide-react";
import { createSharedAB, updateSharedAB } from "../../api/addressbook";
import type { AddressBook, User } from "../../api/types";
import { useI18n } from "../../i18n";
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
  const { t } = useI18n();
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
      showToast(t("ab.sharedModal.errNameRequired"), "warning");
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
        showToast(t("ab.sharedModal.updateSuccess"), "success");
        onClose();
        await onSuccess(editing.guid);
      } else {
        const created = await createSharedAB({
          name: trimmed,
          note: note.trim(),
          password,
          shares,
        });
        showToast(t("ab.sharedModal.createSuccess"), "success");
        onClose();
        await onSuccess(created.guid);
      }
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("ab.sharedModal.failed"),
        "error",
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={
        editing
          ? t("ab.sharedModal.editTitle", { name: editing.name })
          : t("ab.sharedModal.createTitle")
      }
      subtitle={t("ab.sharedModal.subtitle")}
      size="md"
      footer={
        <>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="shared-ab-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            <Save className="h-4 w-4" />
            <span>{submitting ? t("common.saving") : t("common.save")}</span>
          </button>
        </>
      }
    >
      <form id="shared-ab-form" onSubmit={handleSubmit} className="space-y-4">
        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("ab.sharedModal.fieldName")} <span className="text-rose-400">*</span>
          </span>
          <input
            type="text"
            value={name}
            onChange={(e) => setName(e.target.value)}
            placeholder={t("ab.sharedModal.fieldNamePlaceholder")}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </label>

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("ab.sharedModal.fieldNote")}
            </span>
            <input
              type="text"
              value={note}
              onChange={(e) => setNote(e.target.value)}
              placeholder={t("ab.sharedModal.fieldNotePlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("ab.sharedModal.fieldPassword")}
            </span>
            <input
              type="text"
              value={password}
              onChange={(e) => setPassword(e.target.value)}
              placeholder={t("ab.sharedModal.fieldPasswordPlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <div>
          <span className="mb-2 block text-xs font-medium text-slate-300">
            {t("ab.sharedModal.membersLabel")}
          </span>
          {candidateUsers.length === 0 ? (
            <p className="rounded-xl border border-slate-800 bg-slate-950/60 p-3 text-xs text-slate-500">
              {t("ab.sharedModal.noCandidates")}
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
                      <option value={0}>{t("ab.sharedModal.ruleNone")}</option>
                      <option value={1}>{t("badge.shareReadOnly")}</option>
                      <option value={2}>{t("badge.shareReadWrite")}</option>
                      <option value={3}>{t("badge.shareFull")}</option>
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
