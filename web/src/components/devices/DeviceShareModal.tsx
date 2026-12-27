import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import {
  AlertTriangle,
  Check,
  Clock,
  Copy,
  Dices,
  ExternalLink,
  Eye,
  FolderOpen,
  KeyRound,
  Link2,
  Loader2,
  MonitorPlay,
  RefreshCw,
  Shield,
  Trash2,
} from "lucide-react";
import {
  createDeviceShare,
  listDeviceShares,
  revokeDeviceShare,
} from "../../api/remote";
import type {
  CreatedRemoteShareResponse,
  Device,
  RemoteShare,
  RemoteSharePermission,
} from "../../api/types";
import { useI18n } from "../../i18n";
import { copyToClipboard, formatRustDeskId, formatTime } from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { Modal } from "../Modal";
import { PasswordInput } from "../PasswordInput";
import { ToneBadge } from "../StatusBadge";
import { useToast } from "../ToastProvider";

interface DeviceShareModalProps {
  device: Device | null;
  onClose: () => void;
}

const EXPIRY_PRESETS = [
  { secs: 900, labelKey: "devices.share.ttl15m" as const },
  { secs: 3600, labelKey: "devices.share.ttl1h" as const },
  { secs: 14400, labelKey: "devices.share.ttl4h" as const },
  { secs: 86400, labelKey: "devices.share.ttl24h" as const },
  { secs: 604800, labelKey: "devices.share.ttl7d" as const },
];

function generateRandomPasscode(length = 8): string {
  const alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
  const bytes = new Uint8Array(length);
  if (typeof crypto !== "undefined" && crypto.getRandomValues) {
    crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < length; i++) bytes[i] = Math.floor(Math.random() * 256);
  }
  return Array.from(bytes, (b) => alphabet[b % alphabet.length]).join("");
}

export function DeviceShareModal({ device, onClose }: DeviceShareModalProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();

  const tRef = useRef(t);
  tRef.current = t;
  const reqSeqRef = useRef(0);

  const [shares, setShares] = useState<RemoteShare[]>([]);
  const [loading, setLoading] = useState(false);
  const [actionError, setActionError] = useState("");
  const [loadError, setLoadError] = useState("");
  const [creating, setCreating] = useState(false);
  const [revokingId, setRevokingId] = useState<number | null>(null);
  const [createdResult, setCreatedResult] =
    useState<(CreatedRemoteShareResponse & { plainPasscode?: string }) | null>(null);
  const [copiedUrl, setCopiedUrl] = useState(false);
  const [everCopiedUrl, setEverCopiedUrl] = useState(false);
  const [nowSec, setNowSec] = useState(() => Math.floor(Date.now() / 1000));

  // Create form fields
  const [label, setLabel] = useState("");
  const [permission, setPermission] = useState<RemoteSharePermission>("view_only");
  const [allowFileTransfer, setAllowFileTransfer] = useState(false);
  const [autoAuth, setAutoAuth] = useState(false);
  const [watermarkEnabled, setWatermarkEnabled] = useState(true);
  const [passcode, setPasscode] = useState("");
  const [expiresInSecs, setExpiresInSecs] = useState(3600);
  const [maxUses, setMaxUses] = useState(1);

  const deviceId = device?.id ?? "";

  const loadShares = useCallback(async (targetId: string) => {
    if (!targetId) return;
    const seq = ++reqSeqRef.current;
    setLoading(true);
    setLoadError("");
    try {
      const list = await listDeviceShares(targetId);
      if (seq !== reqSeqRef.current) return;
      setShares(list);
    } catch (err) {
      if (seq !== reqSeqRef.current) return;
      setLoadError(
        err instanceof Error ? err.message : tRef.current("devices.share.loadFailed"),
      );
    } finally {
      if (seq === reqSeqRef.current) setLoading(false);
    }
  }, []);

  // Reset cross-device state immediately on device change (independent of `t` so language switching never wipes createdResult)
  useEffect(() => {
    setActionError("");
    if (!deviceId) {
      reqSeqRef.current += 1;
      setShares([]);
      setLoadError("");
      setCreatedResult(null);
      setCopiedUrl(false);
      setEverCopiedUrl(false);
      return;
    }
    setShares([]);
    setLoadError("");
    setCreatedResult(null);
    setCopiedUrl(false);
    setEverCopiedUrl(false);
    setLabel("");
    setPermission("view_only");
    setAllowFileTransfer(false);
    setAutoAuth(false);
    setWatermarkEnabled(true);
    setPasscode("");
    setExpiresInSecs(3600);
    setMaxUses(1);
    setNowSec(Math.floor(Date.now() / 1000));
    void loadShares(deviceId);
  }, [deviceId, loadShares]);

  // Keep expiry status badges accurate while modal remains open
  useEffect(() => {
    if (!deviceId) return;
    const id = window.setInterval(
      () => setNowSec(Math.floor(Date.now() / 1000)),
      15_000,
    );
    return () => window.clearInterval(id);
  }, [deviceId]);

  const handleRequestClose = async () => {
    if (creating) return;
    if (createdResult && !everCopiedUrl) {
      const ok = await confirm({
        title: t("devices.share.uncopiedConfirmTitle"),
        message: t("devices.share.uncopiedConfirmMsg"),
        confirmText: t("common.close"),
        danger: true,
      });
      if (!ok) return;
    }
    onClose();
  };

  const handleCreate = async (e: FormEvent) => {
    e.preventDefault();
    if (!device || creating) return;
    const enteredPasscode = passcode.trim();
    setActionError("");
    setCreating(true);
    try {
      const res = await createDeviceShare(device.id, {
        label: label.trim() || undefined,
        permission,
        allow_file_transfer: permission === "control" && allowFileTransfer,
        auto_auth: autoAuth,
        watermark_enabled: watermarkEnabled,
        passcode: enteredPasscode || undefined,
        expires_in_secs: expiresInSecs,
        max_uses: maxUses,
      });
      setCreatedResult({ ...res, plainPasscode: enteredPasscode || undefined });
      setCopiedUrl(false);
      setEverCopiedUrl(false);
      setLabel("");
      setPasscode("");
      showToast(t("devices.share.createSuccess"), "success");
      await loadShares(device.id);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t("devices.share.createFailed"));
    } finally {
      setCreating(false);
    }
  };

  const handleRevoke = async (share: RemoteShare) => {
    const ok = await confirm({
      title: t("devices.share.revokeTitle"),
      message: t("devices.share.revokeConfirm", {
        prefix: share.token_prefix,
      }),
      confirmText: t("devices.share.revokeBtn"),
      danger: true,
    });
    if (!ok) return;
    setActionError("");
    setRevokingId(share.id);
    try {
      const res = await revokeDeviceShare(share.id);
      showToast(
        res.kicked_sessions > 0
          ? t("devices.share.revokeKickedToast", {
              count: res.kicked_sessions,
            })
          : t("devices.share.revokeSuccess"),
        "success",
      );
      if (createdResult?.share.id === share.id) {
        setCreatedResult(null);
      }
      if (deviceId) await loadShares(deviceId);
    } catch (err) {
      setActionError(err instanceof Error ? err.message : t("devices.share.revokeFailed"));
    } finally {
      setRevokingId(null);
    }
  };

  const createdFullUrl = createdResult
    ? window.location.origin + "/share#" + encodeURIComponent(createdResult.token)
    : "";

  const handleCopyCreatedUrl = async (includePasscode = false) => {
    if (!createdFullUrl) return;
    setActionError("");
    const text =
      includePasscode && createdResult?.plainPasscode
        ? `${createdFullUrl}\n${t("devices.share.passcodeField")}: ${createdResult.plainPasscode}`
        : createdFullUrl;
    const ok = await copyToClipboard(text);
    if (ok) {
      setCopiedUrl(true);
      setEverCopiedUrl(true);
      showToast(
        includePasscode
          ? t("devices.share.copiedInvite")
          : t("devices.share.copiedUrl"),
        "success",
      );
      window.setTimeout(() => setCopiedUrl(false), 1800);
    } else {
      setActionError(t("common.copyFailed"));
    }
  };

  const protectUncopied = Boolean(createdResult && !everCopiedUrl);

  return (
    <Modal
      open={Boolean(device)}
      error={actionError}
      onClose={() => void handleRequestClose()}
      closeOnBackdrop={!creating && !protectUncopied}
      closeOnEscape={!creating && !protectUncopied}
      title={t("devices.share.modalTitle", {
        name: device?.hostname || (device ? formatRustDeskId(device.id) : ""),
      })}
      size="lg"
    >
      <div className="space-y-5">
        {/* Newly Created One-Time Share URL Banner */}
        {createdResult && (
          <div className="space-y-2.5 rounded-xl border border-emerald-500/40 bg-emerald-500/10 p-4">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs font-semibold text-emerald-300">
                <Link2 className="h-4 w-4 shrink-0" aria-hidden="true" />
                <span>{t("devices.share.createdBannerTitle")}</span>
              </div>
              <span className="text-[11px] text-emerald-200">
                {t("devices.share.shownOnceHint")}
              </span>
            </div>
            <div className="flex flex-wrap items-center gap-2">
              <input
                type="text"
                readOnly
                aria-label={t("devices.share.createdBannerTitle")}
                value={createdFullUrl}
                onFocus={(e) => e.currentTarget.select()}
                className="min-w-0 flex-1 rounded-lg border border-emerald-500/30 bg-slate-950/90 px-3 py-2 font-mono text-xs text-emerald-200 outline-none"
              />
              <button
                type="button"
                onClick={() => void handleCopyCreatedUrl(false)}
                className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-2 text-xs font-medium text-white transition hover:bg-emerald-700"
              >
                {copiedUrl ? (
                  <Check className="h-3.5 w-3.5" aria-hidden="true" />
                ) : (
                  <Copy className="h-3.5 w-3.5" aria-hidden="true" />
                )}
                <span>
                  {copiedUrl ? t("common.copied") : t("devices.share.copyUrl")}
                </span>
              </button>
              {createdResult.plainPasscode && (
                <button
                  type="button"
                  onClick={() => void handleCopyCreatedUrl(true)}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/40 bg-slate-900 px-3 py-2 text-xs font-medium text-emerald-200 transition hover:bg-slate-800"
                >
                  <KeyRound className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t("devices.share.copyInvite")}</span>
                </button>
              )}
              <a
                href={createdFullUrl}
                target="_blank"
                rel="noopener noreferrer"
                className="inline-flex items-center gap-1 rounded-lg border border-emerald-500/40 bg-slate-900 px-2.5 py-2 text-xs font-medium text-emerald-200 transition hover:bg-slate-800"
                title={
                  createdResult.share.max_uses === 1
                    ? `${t("devices.share.openPreview")} — ${t("devices.share.previewUsesWarn")}`
                    : t("devices.share.openPreview")
                }
                aria-label={t("devices.share.openPreview")}
              >
                <ExternalLink className="h-3.5 w-3.5" aria-hidden="true" />
              </a>
            </div>
            {createdResult.share.max_uses === 1 && (
              <p className="text-[11px] text-amber-300">
                {t("devices.share.previewUsesWarn")}
              </p>
            )}
          </div>
        )}

        {/* Create New Guest Share Link Form */}
        <form
          onSubmit={handleCreate}
          className="space-y-4 rounded-xl border border-slate-800 bg-slate-950/55 p-4"
        >
          <div className="text-xs font-semibold text-slate-200">
            {t("devices.share.createSectionTitle")}
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.share.labelField")}
              </span>
              <input
                type="text"
                maxLength={80}
                value={label}
                onChange={(e) => setLabel(e.target.value)}
                placeholder={t("devices.share.labelPlaceholder")}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </label>

            <div className="block">
              <div className="mb-1 flex items-center justify-between gap-2">
                <label
                  htmlFor="share-passcode-input"
                  className="text-xs font-medium text-slate-300"
                >
                  {t("devices.share.passcodeField")}
                </label>
                <button
                  type="button"
                  onClick={() => setPasscode(generateRandomPasscode())}
                  className="inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[11px] font-medium text-blue-400 transition hover:bg-blue-500/15"
                >
                  <Dices className="h-3 w-3" aria-hidden="true" />
                  <span>{t("devices.share.generatePasscode")}</span>
                </button>
              </div>
              <PasswordInput
                id="share-passcode-input"
                maxLength={64}
                autoComplete="new-password"
                value={passcode}
                onChange={(e) => setPasscode(e.target.value)}
                placeholder={t("devices.share.passcodePlaceholder")}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>
          </div>

          <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
            <div>
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.share.permissionField")}
              </span>
              <div className="grid grid-cols-2 gap-1.5 rounded-lg border border-slate-800 bg-slate-950 p-1 text-xs">
                <button
                  type="button"
                  onClick={() => {
                    setPermission("view_only");
                    setAllowFileTransfer(false);
                  }}
                  className={`flex items-center justify-center gap-1 rounded-md py-1.5 font-medium transition ${
                    permission === "view_only"
                      ? "bg-amber-500/20 text-amber-200"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  <Eye className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t("remote.share.permViewOnly")}</span>
                </button>
                <button
                  type="button"
                  onClick={() => setPermission("control")}
                  className={`flex items-center justify-center gap-1 rounded-md py-1.5 font-medium transition ${
                    permission === "control"
                      ? "bg-cyan-500/20 text-cyan-200"
                      : "text-slate-400 hover:text-slate-200"
                  }`}
                >
                  <MonitorPlay className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t("remote.share.permControl")}</span>
                </button>
              </div>
            </div>

            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.share.expiresField")}
              </span>
              <select
                value={expiresInSecs}
                onChange={(e) => setExpiresInSecs(Number(e.target.value))}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                {EXPIRY_PRESETS.map((p) => (
                  <option key={p.secs} value={p.secs}>
                    {t(p.labelKey)}
                  </option>
                ))}
              </select>
            </label>

            <label className="block">
              <span className="mb-1 block text-xs font-medium text-slate-300">
                {t("devices.share.maxUsesField")}
              </span>
              <select
                value={maxUses}
                onChange={(e) => setMaxUses(Number(e.target.value))}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
              >
                {[1, 3, 5, 10, 25, 50].map((n) => (
                  <option key={n} value={n}>
                    {t("devices.share.maxUsesOption", { count: n })}
                  </option>
                ))}
              </select>
            </label>
          </div>

          <div className="flex flex-wrap gap-x-5 gap-y-2 text-xs text-slate-300">
            <label className="inline-flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={watermarkEnabled}
                onChange={(e) => setWatermarkEnabled(e.target.checked)}
                className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
              />
              <span>{t("devices.share.optWatermark")}</span>
            </label>
            <label className="inline-flex cursor-pointer items-center gap-2">
              <input
                type="checkbox"
                checked={autoAuth}
                onChange={(e) => setAutoAuth(e.target.checked)}
                className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
              />
              <span>{t("devices.share.optAutoAuth")}</span>
            </label>
            {permission === "control" && (
              <label className="inline-flex cursor-pointer items-center gap-2">
                <input
                  type="checkbox"
                  checked={allowFileTransfer}
                  onChange={(e) => setAllowFileTransfer(e.target.checked)}
                  className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                />
                <span>{t("devices.share.optFiles")}</span>
              </label>
            )}
          </div>

          <div className="flex justify-end">
            <button
              type="submit"
              disabled={creating}
              className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-blue-700 disabled:opacity-50"
            >
              {creating ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
              ) : (
                <Link2 className="h-3.5 w-3.5" aria-hidden="true" />
              )}
              <span>
                {creating
                  ? t("devices.share.creatingBtn")
                  : t("devices.share.createBtn")}
              </span>
            </button>
          </div>
        </form>

        {/* Existing Share Links for This Device */}
        <div className="space-y-2">
          <div className="flex items-center justify-between text-xs font-semibold text-slate-300">
            <span>{t("devices.share.listTitle", { count: shares.length })}</span>
          </div>

          {loading ? (
            <div className="flex items-center justify-center gap-2 py-6 text-xs text-slate-400">
              <Loader2 className="h-4 w-4 animate-spin text-blue-400" aria-hidden="true" />
              <span>{t("common.loading")}</span>
            </div>
          ) : loadError ? (
            <div
              role="alert"
              className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-rose-500/35 bg-rose-500/10 px-4 py-3 text-xs text-rose-300"
            >
              <span className="inline-flex items-center gap-1.5">
                <AlertTriangle className="h-4 w-4 shrink-0" aria-hidden="true" />
                <span role="alert">{loadError}</span>
              </span>
              <button
                type="button"
                onClick={() => void loadShares(deviceId)}
                className="inline-flex items-center gap-1 rounded-lg border border-rose-500/40 bg-rose-500/15 px-2.5 py-1 font-medium text-rose-200 hover:bg-rose-500/25"
              >
                <RefreshCw className="h-3 w-3" aria-hidden="true" />
                <span>{t("sidebar.retry")}</span>
              </button>
            </div>
          ) : shares.length === 0 ? (
            <div className="rounded-xl border border-slate-800/80 bg-slate-950/40 py-6 text-center text-xs text-slate-500">
              {t("devices.share.emptyList")}
            </div>
          ) : (
            <div className="max-h-64 space-y-2 overflow-y-auto pr-1">
              {shares.map((s) => {
                const isRevoked = s.revoked;
                const isExpired = !isRevoked && s.expires_at <= nowSec;
                const isExhausted =
                  !isRevoked && !isExpired && s.used_count >= s.max_uses;
                return (
                  <div
                    key={s.id}
                    className="flex flex-wrap items-center justify-between gap-3 rounded-xl border border-slate-800 bg-slate-950/60 px-3.5 py-2.5 text-xs"
                  >
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-1.5">
                        <span className="font-mono font-semibold text-slate-200">
                          {s.token_prefix}…
                        </span>
                        {s.label && (
                          <span className="max-w-[200px] truncate text-slate-300" title={s.label}>
                            {s.label}
                          </span>
                        )}
                        {isRevoked ? (
                          <ToneBadge tone="rose">
                            {t("devices.share.badgeRevoked")}
                          </ToneBadge>
                        ) : isExpired ? (
                          <ToneBadge tone="slate">
                            {t("devices.share.badgeExpired")}
                          </ToneBadge>
                        ) : isExhausted ? (
                          <ToneBadge tone="slate">
                            {t("devices.share.badgeExhausted")}
                          </ToneBadge>
                        ) : (
                          <ToneBadge tone="emerald">
                            {t("devices.share.badgeActive")}
                          </ToneBadge>
                        )}
                        <ToneBadge
                          tone={s.permission === "control" ? "cyan" : "amber"}
                        >
                          {s.permission === "control"
                            ? t("remote.share.permControl")
                            : t("remote.share.permViewOnly")}
                        </ToneBadge>
                        {s.requires_passcode && (
                          <ToneBadge tone="slate">
                            <KeyRound className="h-3 w-3" aria-hidden="true" />
                            <span>{t("devices.share.badgePasscode")}</span>
                          </ToneBadge>
                        )}
                        {s.auto_auth && (
                          <ToneBadge tone="amber" title={t("devices.share.optAutoAuth")}>
                            <span>{t("devices.share.badgeAutoAuth")}</span>
                          </ToneBadge>
                        )}
                        {s.watermark_enabled && (
                          <ToneBadge tone="violet" title={t("devices.share.optWatermark")}>
                            <Shield className="h-3 w-3" aria-hidden="true" />
                            <span>{t("devices.share.badgeWatermark")}</span>
                          </ToneBadge>
                        )}
                        {s.allow_file_transfer && (
                          <ToneBadge tone="blue" title={t("devices.share.optFiles")}>
                            <FolderOpen className="h-3 w-3" aria-hidden="true" />
                            <span>{t("devices.share.badgeFiles")}</span>
                          </ToneBadge>
                        )}
                      </div>
                      <div className="flex flex-wrap items-center gap-3 text-[11px] tabular-nums text-slate-400">
                        <span className="font-mono">
                          {t("devices.share.usesCount", {
                            used: s.used_count,
                            max: s.max_uses,
                          })}
                        </span>
                        <span className="inline-flex items-center gap-1">
                          <Clock className="h-3 w-3 text-slate-500" aria-hidden="true" />
                          {formatTime(s.expires_at)}
                        </span>
                        <span>@{s.created_by_username}</span>
                      </div>
                    </div>

                    {!s.revoked && (
                      <button
                        type="button"
                        disabled={revokingId === s.id}
                        onClick={() => void handleRevoke(s)}
                        className="inline-flex items-center gap-1 rounded-lg border border-rose-500/35 bg-rose-500/12 px-2.5 py-1.5 text-xs font-medium text-rose-300 transition hover:bg-rose-500/20 disabled:opacity-50"
                      >
                        {revokingId === s.id ? (
                          <Loader2 className="h-3.5 w-3.5 animate-spin" aria-hidden="true" />
                        ) : (
                          <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
                        )}
                        <span>{t("devices.share.revokeBtn")}</span>
                      </button>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </Modal>
  );
}
