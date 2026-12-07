import type { FormEvent } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  PowerOff,
  RefreshCw,
} from "lucide-react";
import type { RemoteDisplayInfo } from "../../api/remote";
import { useI18n } from "../../i18n";
import { formatRustDeskId } from "../../utils/format";
import type { RemoteSessionStage } from "./RemoteHud";

interface RemoteOverlaysProps {
  stage: RemoteSessionStage;
  displayName: string;
  normalizedId: string;
  hasVideoFrame: boolean;
  activeDisplayInfo?: RemoteDisplayInfo;
  authReason: "password_needed" | "wrong_password";
  authMessage: string;
  authPassword: string;
  showPassword: boolean;
  rememberPassword: boolean;
  auth2faCode: string;
  auth2faMessage: string;
  authSubmitting: boolean;
  endReason: string;
  reconnectAttempt: number;
  reconnectMaxAttempts: number;
  reconnectSecondsLeft: number;
  isGuest?: boolean;
  onAuthPasswordChange: (val: string) => void;
  onToggleShowPassword: () => void;
  onToggleRememberPassword: (val: boolean) => void;
  onPasswordSubmit: (e: FormEvent) => void;
  onRequestApproval: () => void;
  onAuth2faCodeChange: (val: string) => void;
  on2faSubmit: (e: FormEvent) => void;
  onReconnect: () => void;
  onCancelReconnect: () => void;
  onDisconnect: () => void;
  onExitToConsole: () => void;
}

export function RemoteOverlays({
  stage,
  displayName,
  normalizedId,
  hasVideoFrame,
  activeDisplayInfo,
  authReason,
  authMessage,
  authPassword,
  showPassword,
  rememberPassword,
  auth2faCode,
  auth2faMessage,
  authSubmitting,
  endReason,
  reconnectAttempt,
  reconnectMaxAttempts,
  reconnectSecondsLeft,
  isGuest = false,
  onAuthPasswordChange,
  onToggleShowPassword,
  onToggleRememberPassword,
  onPasswordSubmit,
  onRequestApproval,
  onAuth2faCodeChange,
  on2faSubmit,
  onReconnect,
  onCancelReconnect,
  onDisconnect,
  onExitToConsole,
}: RemoteOverlaysProps) {
  const { t } = useI18n();

  return (
    <>
      {/* Waiting for initial decoded frame overlay */}
      {stage === "ready" && !hasVideoFrame && (
        <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-3 bg-slate-950/75 text-sm text-slate-300">
          <Loader2 className="h-7 w-7 animate-spin text-blue-400" />
          <span>{t("remote.stage.waitingFrame")}</span>
          {activeDisplayInfo && (
            <span className="font-mono text-xs text-slate-500">
              {activeDisplayInfo.width}×{activeDisplayInfo.height}
            </span>
          )}
        </div>
      )}

      {/* Connecting / Probing / Handshaking / Waiting Accept Overlays */}
      {(stage === "probing" ||
        stage === "connecting" ||
        stage === "handshaking" ||
        stage === "auth_waiting_accept") && (
        <div className="absolute inset-0 flex items-center justify-center bg-slate-950/90 p-6">
          <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900/95 p-7 text-center shadow-2xl">
            <div className="mx-auto mb-4 flex h-12 w-12 items-center justify-center rounded-2xl bg-blue-500/15 text-blue-400">
              <Loader2 className="h-6 w-6 animate-spin" />
            </div>
            <h2 className="text-base font-semibold text-slate-100">
              {stage === "auth_waiting_accept"
                ? t("remote.stage.waitingAccept")
                : displayName}
            </h2>
            <p className="mt-2 text-xs leading-relaxed text-slate-400">
              {stage === "probing"
                ? t("remote.stage.probing")
                : stage === "connecting"
                  ? t("remote.stage.connecting")
                  : stage === "handshaking"
                    ? t("remote.stage.handshaking")
                    : t("remote.stage.waitingAcceptDesc")}
            </p>
            <div className="mt-5 flex justify-center">
              <button
                type="button"
                onClick={onDisconnect}
                className="rounded-lg border border-slate-700 bg-slate-800 px-4 py-1.5 text-xs font-medium text-slate-300 hover:bg-slate-700"
              >
                {t("common.cancel")}
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Password / Click-to-Accept Auth Modal */}
      {stage === "auth_required" && (
        <div className="absolute inset-0 flex items-center justify-center bg-slate-950/90 p-6 select-text">
          <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900/95 p-6 shadow-2xl">
            <div className="flex items-center gap-3">
              <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-blue-500/15 text-blue-400">
                <KeyRound className="h-5 w-5" />
              </div>
              <div className="min-w-0">
                <h2 className="truncate text-base font-semibold text-slate-100">
                  {t("remote.auth.title")}
                </h2>
                <p className="truncate font-mono text-xs text-slate-400">
                  {displayName} ({formatRustDeskId(normalizedId)})
                </p>
              </div>
            </div>

            {(authReason === "wrong_password" || authMessage) && (
              <div className="mt-4 flex items-start gap-2 rounded-xl border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
                <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
                <span>
                  {authReason === "wrong_password"
                    ? t("remote.auth.wrongPassword")
                    : authMessage}
                </span>
              </div>
            )}

            <form onSubmit={onPasswordSubmit} className="mt-5 space-y-4">
              <div>
                <label className="mb-1.5 block text-xs font-medium text-slate-300">
                  {t("remote.auth.passwordLabel")}
                </label>
                <div className="relative">
                  <input
                    type={showPassword ? "text" : "password"}
                    autoFocus
                    value={authPassword}
                    onChange={(e) => onAuthPasswordChange(e.target.value)}
                    placeholder={t("remote.auth.passwordPlaceholder")}
                    className="w-full rounded-xl border border-slate-700 bg-slate-950 py-2.5 pr-10 pl-3.5 text-sm text-slate-100 placeholder-slate-500 focus:border-blue-500 focus:outline-none"
                  />
                  <button
                    type="button"
                    onClick={onToggleShowPassword}
                    aria-label={showPassword ? t("common.hide") : t("common.show")}
                    className="absolute top-1/2 right-2.5 -translate-y-1/2 rounded p-1 text-slate-400 hover:text-slate-200"
                  >
                    {showPassword ? (
                      <EyeOff className="h-4 w-4" />
                    ) : (
                      <Eye className="h-4 w-4" />
                    )}
                  </button>
                </div>
              </div>

              {!isGuest && (
                <label className="flex cursor-pointer items-start gap-2.5 rounded-xl border border-slate-800 bg-slate-950/60 px-3 py-2.5 text-xs transition hover:border-slate-700">
                  <input
                    type="checkbox"
                    checked={rememberPassword}
                    onChange={(e) => onToggleRememberPassword(e.target.checked)}
                    className="mt-0.5 h-3.5 w-3.5 shrink-0 rounded border-slate-600 bg-slate-900 text-blue-500 focus:ring-blue-500"
                  />
                  <span className="space-y-0.5">
                    <span className="block font-medium text-slate-200">
                      {t("remote.auth.rememberPassword")}
                    </span>
                    <span className="block text-[11px] leading-relaxed text-slate-400">
                      {t("remote.auth.rememberPasswordHint")}
                    </span>
                  </span>
                </label>
              )}

              <button
                type="submit"
                disabled={!authPassword || authSubmitting}
                className="flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-medium text-white transition hover:bg-blue-500 disabled:opacity-50"
              >
                {authSubmitting && <Loader2 className="h-4 w-4 animate-spin" />}
                <span>{t("remote.auth.submit")}</span>
              </button>
            </form>

            <div className="my-4 flex items-center gap-3 text-xs text-slate-500">
              <div className="h-px flex-1 bg-slate-800" />
              <span>{t("remote.auth.or")}</span>
              <div className="h-px flex-1 bg-slate-800" />
            </div>

            <button
              type="button"
              disabled={authSubmitting}
              onClick={onRequestApproval}
              className="w-full rounded-xl border border-slate-700 bg-slate-800/80 px-4 py-2.5 text-xs font-medium text-slate-200 transition hover:bg-slate-700 disabled:opacity-50"
            >
              {t("remote.auth.requestApproval")}
            </button>
          </div>
        </div>
      )}

      {/* Remote Peer 2FA Prompt */}
      {stage === "auth_2fa_required" && (
        <div className="absolute inset-0 flex items-center justify-center bg-slate-950/90 p-6 select-text">
          <div className="w-full max-w-sm rounded-2xl border border-slate-800 bg-slate-900/95 p-6 shadow-2xl">
            <h2 className="text-base font-semibold text-slate-100">
              {t("remote.auth.2faTitle")}
            </h2>
            <p className="mt-1.5 text-xs text-slate-400">{t("remote.auth.2faDesc")}</p>
            {auth2faMessage && (
              <div className="mt-3 flex items-start gap-2 rounded-xl border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
                <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span>{auth2faMessage}</span>
              </div>
            )}
            <form onSubmit={on2faSubmit} className="mt-4 space-y-4">
              <input
                type="text"
                inputMode="numeric"
                autoFocus
                maxLength={12}
                value={auth2faCode}
                onChange={(e) => onAuth2faCodeChange(e.target.value)}
                placeholder={t("remote.auth.2faPlaceholder")}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3.5 py-2.5 text-center font-mono text-lg tracking-widest text-slate-100 focus:border-blue-500 focus:outline-none"
              />
              <button
                type="submit"
                disabled={!auth2faCode.trim() || authSubmitting}
                className="flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
              >
                {authSubmitting && <Loader2 className="h-4 w-4 animate-spin" />}
                <span>{t("remote.auth.2faSubmit")}</span>
              </button>
            </form>
          </div>
        </div>
      )}

      {/* Exponential Backoff Auto-Reconnecting Overlay */}
      {stage === "reconnecting" && (
        <div className="absolute inset-0 flex items-center justify-center bg-slate-950/90 p-6 select-text">
          <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900/95 p-7 text-center shadow-2xl">
            <div className="mx-auto mb-4 flex h-12 w-12 items-center justify-center rounded-2xl bg-amber-500/15 text-amber-400">
              <Loader2 className="h-6 w-6 animate-spin" />
            </div>
            <h2 className="text-base font-semibold text-slate-100">
              {t("remote.reconnect.title")}
            </h2>
            <p className="mt-2 text-xs leading-relaxed text-slate-400">
              {t("remote.reconnect.desc", {
                attempt: reconnectAttempt,
                max: reconnectMaxAttempts,
                seconds: reconnectSecondsLeft,
              })}
            </p>
            <div className="mt-6 flex flex-wrap items-center justify-center gap-2.5">
              <button
                type="button"
                onClick={onReconnect}
                className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-4 py-2 text-xs font-medium text-white transition hover:bg-blue-500"
              >
                <RefreshCw className="h-3.5 w-3.5" />
                <span>{t("remote.reconnect.now")}</span>
              </button>
              <button
                type="button"
                onClick={onCancelReconnect}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-4 py-2 text-xs font-medium text-slate-200 transition hover:bg-slate-700"
              >
                <span>{t("common.cancel")}</span>
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Closed / Error Screen */}
      {(stage === "closed" || stage === "error") && (
        <div className="absolute inset-0 flex items-center justify-center bg-slate-950/92 p-6 select-text">
          <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900/95 p-7 text-center shadow-2xl">
            <div
              className={`mx-auto mb-4 flex h-12 w-12 items-center justify-center rounded-2xl ${
                stage === "error"
                  ? "bg-rose-500/15 text-rose-400"
                  : "bg-slate-800 text-slate-300"
              }`}
            >
              {stage === "error" ? (
                <AlertTriangle className="h-6 w-6" />
              ) : (
                <PowerOff className="h-6 w-6" />
              )}
            </div>
            <h2 className="text-base font-semibold text-slate-100">
              {t("remote.closed.title")}
            </h2>
            <p className="mt-2 text-xs leading-relaxed text-slate-400">
              {endReason || t("remote.closed.defaultReason")}
            </p>
            <div className="mt-6 flex flex-wrap items-center justify-center gap-2.5">
              {!isGuest && (
                <button
                  type="button"
                  onClick={onReconnect}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-4 py-2 text-xs font-medium text-white transition hover:bg-blue-500"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  <span>{t("remote.page.reconnect")}</span>
                </button>
              )}
              <button
                type="button"
                onClick={onExitToConsole}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-4 py-2 text-xs font-medium text-slate-200 transition hover:bg-slate-700"
              >
                <ArrowLeft className="h-3.5 w-3.5" />
                <span>
                  {isGuest ? t("remote.share.backToShare") : t("remote.page.backConsole")}
                </span>
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
