import { useEffect, useState, type FormEvent } from "react";
import { Loader2, Save } from "lucide-react";
import type { User } from "../../api/types";
import { createUser, updateUser } from "../../api/users";
import { useI18n } from "../../i18n";
import { Modal } from "../Modal";
import { PasswordInput } from "../PasswordInput";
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
  const { t } = useI18n();
  const { showToast } = useToast();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [email, setEmail] = useState("");
  const [note, setNote] = useState("");
  const [isAdmin, setIsAdmin] = useState(false);
  const [status, setStatus] = useState(1);
  const [formError, setFormError] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    setFormError("");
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
      setFormError(t("users.errCreateValidation"));
      return;
    }
    if (editing && password && password.length < 4) {
      setFormError(t("users.errPasswordMinLength"));
      return;
    }
    setFormError("");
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
        showToast(t("users.updatedToast"), "success");
      } else {
        await createUser({
          username: username.trim(),
          password,
          display_name: displayName.trim(),
          email: email.trim(),
          note: note.trim(),
          is_admin: isAdmin,
        });
        showToast(t("users.createdToast"), "success");
      }
      onClose();
      await onSuccess();
    } catch (err) {
      setFormError(
        err instanceof Error ? err.message : t("users.saveFailed"),
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={() => {
        if (!submitting) onClose();
      }}
      closeOnBackdrop={false}
      title={
        editing
          ? t("users.editModalTitle", { name: editing.name })
          : t("users.createModalTitle")
      }
      size="md"
      footer={
        <>
          <button
            type="button"
            disabled={submitting}
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="user-upsert-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <Save className="h-4 w-4" />
            )}
            <span>{submitting ? t("common.saving") : t("common.save")}</span>
          </button>
        </>
      }
    >
      <form
        id="user-upsert-form"
        onSubmit={handleSubmit}
        autoComplete="off"
        className="space-y-4"
      >
        {formError && (
          <div
            role="alert"
            className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
          >
            {formError}
          </div>
        )}

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("users.fieldUsername")}{" "}
              <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              name="rustdeck_target_user"
              autoComplete="off"
              value={username}
              disabled={Boolean(editing)}
              onChange={(e) => {
                setUsername(e.target.value);
                if (formError) setFormError("");
              }}
              placeholder={t("users.fieldUsernamePlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500 disabled:opacity-60"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {editing
                ? t("users.fieldResetPassword")
                : t("users.fieldInitPassword")}
            </span>
            <PasswordInput
              name="rustdeck_target_password"
              autoComplete="new-password"
              value={password}
              onChange={(e) => {
                setPassword(e.target.value);
                if (formError) setFormError("");
              }}
              placeholder={
                editing
                  ? t("users.fieldResetPasswordPlaceholder")
                  : t("users.fieldInitPasswordPlaceholder")
              }
              className="w-full rounded-lg border border-slate-700 bg-slate-950 py-2 pr-10 pl-3 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("users.fieldDisplayName")}
            </span>
            <input
              type="text"
              autoComplete="off"
              value={displayName}
              onChange={(e) => setDisplayName(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("users.fieldEmail")}
            </span>
            <input
              type="email"
              autoComplete="off"
              value={email}
              onChange={(e) => setEmail(e.target.value)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </div>

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("users.fieldNote")}
          </span>
          <input
            type="text"
            autoComplete="off"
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
            <span>{t("users.fieldIsAdmin")}</span>
          </label>

          {editing && editing.id !== currentUserId && (
            <label className="flex items-center gap-2 text-sm text-slate-300">
              <span>{t("users.fieldStatus")}</span>
              <select
                value={status}
                onChange={(e) => setStatus(Number(e.target.value))}
                className="rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-1 text-xs text-slate-100"
              >
                <option value={1}>{t("users.statusActive")}</option>
                <option value={0}>{t("users.statusDisabled")}</option>
              </select>
            </label>
          )}
        </div>
      </form>
    </Modal>
  );
}
