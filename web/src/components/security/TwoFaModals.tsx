import { useEffect, useState, type FormEvent } from "react";
import {
  Check,
  Copy,
  Download,
  Loader2,
  ShieldAlert,
  ShieldCheck,
} from "lucide-react";
import { disableTwoFa, enableTwoFa } from "../../api/security";
import type { TwoFaSetupResponse } from "../../api/types";
import { useI18n } from "../../i18n";
import { copyToClipboard, downloadTextFile } from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { Modal } from "../Modal";
import { PasswordInput } from "../PasswordInput";
import { QrBox } from "../QrBox";
import { useToast } from "../ToastProvider";

interface EnableTwoFaModalProps {
  setupData: TwoFaSetupResponse | null;
  onClose: () => void;
  onEnabled: (recoveryCodes: string[]) => Promise<void>;
}

export function EnableTwoFaModal({
  setupData,
  onClose,
  onEnabled,
}: EnableTwoFaModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const [code, setCode] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");

  const handleClose = () => {
    if (submitting) return;
    setCode("");
    setError("");
    onClose();
  };

  const handleCopySecret = async () => {
    if (!setupData?.secret) return;
    const ok = await copyToClipboard(setupData.secret);
    showToast(
      ok ? t("security.secretCopied") : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    if (!code.trim()) {
      setError(t("security.errTotpRequired"));
      return;
    }
    setSubmitting(true);
    try {
      const res = await enableTwoFa(code.trim());
      showToast(t("security.enabledToast"), "success");
      setCode("");
      await onEnabled(res.recovery_codes ?? []);
    } catch (err) {
      setError(err instanceof Error ? err.message : t("security.verifyFailed"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={Boolean(setupData)}
      onClose={handleClose}
      closeOnBackdrop={false}
      title={t("security.enableModalTitle")}
      subtitle={t("security.enableModalSubtitle")}
      size="md"
      footer={
        <>
          <button
            type="button"
            disabled={submitting}
            onClick={handleClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="enable-2fa-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-4 py-2 text-sm font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <ShieldCheck className="h-4 w-4" />
            )}
            <span>
              {submitting
                ? t("security.verifying")
                : t("security.verifyEnableBtn")}
            </span>
          </button>
        </>
      }
    >
      {setupData && (
        <form id="enable-2fa-form" onSubmit={handleSubmit} className="space-y-4">
          <div className="flex justify-center">
            <QrBox
              svg={setupData.qr_svg}
              ariaLabel={t("security.qrAriaLabel")}
              sizeClass="w-48 h-48"
            />
          </div>

          <div className="rounded-xl border border-slate-800 bg-slate-950/70 p-3">
            <div className="flex items-center justify-between gap-2">
              <span className="text-xs text-slate-400">
                {t("security.manualSecretLabel")}
              </span>
              <button
                type="button"
                onClick={() => void handleCopySecret()}
                className="inline-flex items-center gap-1 text-xs text-blue-400 hover:text-blue-300"
              >
                <Copy className="h-3 w-3" />
                <span>{t("security.copySecretBtn")}</span>
              </button>
            </div>
            <div className="mt-1.5 break-all font-mono text-sm tracking-wider text-slate-100">
              {setupData.secret}
            </div>
          </div>

          {error && (
            <div
              role="alert"
              className="rounded-xl border border-rose-500/40 bg-rose-500/10 px-3.5 py-2.5 text-sm text-rose-300"
            >
              {error}
            </div>
          )}

          <label className="block">
            <span className="mb-1.5 block text-xs font-medium text-slate-300">
              {t("security.totpCodeLabel")}
            </span>
            <input
              type="text"
              inputMode="numeric"
              autoComplete="one-time-code"
              value={code}
              onChange={(e) => setCode(e.target.value)}
              placeholder="000000"
              autoFocus
              className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3.5 py-2.5 text-center font-mono text-lg tracking-[0.25em] text-slate-100 outline-none focus:border-blue-500"
            />
          </label>
        </form>
      )}
    </Modal>
  );
}

interface RecoveryCodesModalProps {
  codes: string[] | null;
  username: string;
  onClose: () => void;
}

export function RecoveryCodesModal({
  codes,
  username,
  onClose,
}: RecoveryCodesModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [copied, setCopied] = useState(false);
  const [hasSaved, setHasSaved] = useState(false);

  useEffect(() => {
    if (codes && codes.length > 0) {
      setCopied(false);
      setHasSaved(false);
    }
  }, [codes]);

  const formattedText = codes
    ? `${t("security.recoveryFileHeader", { username })}\n========================================\n${codes.join("\n")}\n`
    : "";

  const handleCopyAll = async () => {
    if (!codes) return;
    const ok = await copyToClipboard(codes.join("\n"));
    if (ok) {
      setCopied(true);
      setHasSaved(true);
      showToast(
        t("security.recoveryCopiedToast", { count: codes.length }),
        "success",
      );
      window.setTimeout(() => setCopied(false), 2000);
    }
  };

  const handleDownload = () => {
    if (!formattedText) return;
    downloadTextFile(formattedText, `rustdeck-2fa-recovery-${username}.txt`);
    setHasSaved(true);
    showToast(t("security.recoveryDownloadedToast"), "success");
  };

  const handleRequestClose = async () => {
    if (!hasSaved) {
      const ok = await confirm({
        title: t("security.recoveryUncopiedConfirmTitle"),
        message: t("security.recoveryUncopiedConfirmMsg"),
        confirmText: t("common.close"),
        danger: true,
      });
      if (!ok) return;
    }
    onClose();
  };

  return (
    <Modal
      open={Boolean(codes && codes.length > 0)}
      onClose={() => void handleRequestClose()}
      closeOnBackdrop={false}
      closeOnEscape={false}
      title={t("security.recoveryTitle")}
      subtitle={t("security.recoverySubtitle")}
      size="md"
      footer={
        <>
          <button
            type="button"
            onClick={() => void handleCopyAll()}
            className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
          >
            {copied ? (
              <Check className="h-4 w-4 text-emerald-400" />
            ) : (
              <Copy className="h-4 w-4" />
            )}
            <span>{t("security.copyAllBtn")}</span>
          </button>
          <button
            type="button"
            onClick={handleDownload}
            className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
          >
            <Download className="h-4 w-4" />
            <span>{t("security.downloadTxtBtn")}</span>
          </button>
          <button
            type="button"
            onClick={() => void handleRequestClose()}
            className="rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500"
          >
            {t("security.savedConfirmBtn")}
          </button>
        </>
      }
    >
      <div className="space-y-4">
        <div className="rounded-xl border border-amber-500/35 bg-amber-500/10 p-3 text-xs leading-5 text-amber-200">
          {t("security.recoveryWarning")}
        </div>
        <div className="grid grid-cols-2 gap-2.5">
          {(codes ?? []).map((item) => (
            <div
              key={item}
              className="rounded-xl border border-slate-800 bg-slate-950 px-3 py-2.5 text-center font-mono text-sm font-semibold tracking-wider text-emerald-300 select-all"
            >
              {item}
            </div>
          ))}
        </div>
      </div>
    </Modal>
  );
}

interface DisableTwoFaModalProps {
  open: boolean;
  onClose: () => void;
  onDisabled: () => Promise<void>;
}

export function DisableTwoFaModal({
  open,
  onClose,
  onDisabled,
}: DisableTwoFaModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const [password, setPassword] = useState("");
  const [code, setCode] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");

  const handleClose = () => {
    if (submitting) return;
    setPassword("");
    setCode("");
    setError("");
    onClose();
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    if (!password || !code.trim()) {
      setError(t("security.errDisableFieldsRequired"));
      return;
    }
    setSubmitting(true);
    try {
      await disableTwoFa(password, code.trim());
      showToast(t("security.disabledToast"), "success");
      setPassword("");
      setCode("");
      onClose();
      await onDisabled();
    } catch (err) {
      setError(err instanceof Error ? err.message : t("security.disableFailed"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={handleClose}
      closeOnBackdrop={false}
      title={t("security.disableModalTitle")}
      subtitle={t("security.disableModalSubtitle")}
      size="sm"
      footer={
        <>
          <button
            type="button"
            disabled={submitting}
            onClick={handleClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="disable-2fa-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-rose-600 px-4 py-2 text-sm font-medium text-white hover:bg-rose-500 disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <ShieldAlert className="h-4 w-4" />
            )}
            <span>
              {submitting
                ? t("security.processing")
                : t("security.confirmDisableBtn")}
            </span>
          </button>
        </>
      }
    >
      <form id="disable-2fa-form" onSubmit={handleSubmit} className="space-y-4">
        {error && (
          <div
            role="alert"
            className="rounded-xl border border-rose-500/40 bg-rose-500/10 px-3.5 py-2.5 text-sm text-rose-300"
          >
            {error}
          </div>
        )}
        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("security.currentPasswordLabel")}
          </span>
          <PasswordInput
            value={password}
            onChange={(e) => setPassword(e.target.value)}
            autoComplete="current-password"
            className="w-full rounded-lg border border-slate-700 bg-slate-950 py-2 pr-10 pl-3 text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </label>
        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("security.codeOrRecoveryLabel")}
          </span>
          <input
            type="text"
            autoComplete="one-time-code"
            value={code}
            onChange={(e) => setCode(e.target.value)}
            placeholder={t("security.codeOrRecoveryPlaceholder")}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
          />
        </label>
      </form>
    </Modal>
  );
}
