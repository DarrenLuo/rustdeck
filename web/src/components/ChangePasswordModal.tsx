import { useState, type FormEvent } from "react";
import { KeyRound } from "lucide-react";
import { changePassword } from "../api/auth";
import { useI18n } from "../i18n";
import { Modal } from "./Modal";
import { useToast } from "./ToastProvider";

interface ChangePasswordModalProps {
  open: boolean;
  onClose: () => void;
}

export function ChangePasswordModal({
  open,
  onClose,
}: ChangePasswordModalProps) {
  const { showToast } = useToast();
  const { t } = useI18n();
  const [oldPassword, setOldPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");

  const resetAndClose = () => {
    setOldPassword("");
    setNewPassword("");
    setConfirmPassword("");
    setError("");
    onClose();
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    if (!oldPassword || !newPassword) {
      setError(t("pwd.errRequired"));
      return;
    }
    if (newPassword.length < 4) {
      setError(t("pwd.errMinLength"));
      return;
    }
    if (newPassword !== confirmPassword) {
      setError(t("pwd.errMismatch"));
      return;
    }

    setSubmitting(true);
    try {
      await changePassword(oldPassword, newPassword);
      showToast(t("pwd.success"), "success");
      resetAndClose();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("pwd.failed"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={resetAndClose}
      title={t("pwd.title")}
      subtitle={t("pwd.subtitle")}
      size="sm"
      footer={
        <>
          <button
            type="button"
            onClick={resetAndClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 transition hover:bg-slate-700"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="change-password-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white transition hover:bg-blue-500 disabled:opacity-50"
          >
            <KeyRound className="h-4 w-4" />
            <span>{submitting ? t("common.saving") : t("pwd.confirmSubmit")}</span>
          </button>
        </>
      }
    >
      <form
        id="change-password-form"
        onSubmit={handleSubmit}
        className="space-y-4"
      >
        {error && (
          <div className="rounded-xl border border-rose-500/40 bg-rose-500/10 px-3.5 py-2.5 text-sm text-rose-300">
            {error}
          </div>
        )}
        <label className="block">
          <span className="mb-1.5 block text-xs font-medium text-slate-300">
            {t("pwd.oldLabel")}
          </span>
          <input
            type="password"
            value={oldPassword}
            onChange={(e) => setOldPassword(e.target.value)}
            autoComplete="current-password"
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
            placeholder={t("pwd.oldPlaceholder")}
          />
        </label>

        <label className="block">
          <span className="mb-1.5 block text-xs font-medium text-slate-300">
            {t("pwd.newLabel")}
          </span>
          <input
            type="password"
            value={newPassword}
            onChange={(e) => setNewPassword(e.target.value)}
            autoComplete="new-password"
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
            placeholder={t("pwd.newPlaceholder")}
          />
        </label>

        <label className="block">
          <span className="mb-1.5 block text-xs font-medium text-slate-300">
            {t("pwd.confirmLabel")}
          </span>
          <input
            type="password"
            value={confirmPassword}
            onChange={(e) => setConfirmPassword(e.target.value)}
            autoComplete="new-password"
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
            placeholder={t("pwd.confirmPlaceholder")}
          />
        </label>
      </form>
    </Modal>
  );
}
