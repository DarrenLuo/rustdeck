import type { FormEvent, RefObject } from "react";
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  Eye,
  EyeOff,
  KeyRound,
  Loader2,
  PowerOff,
  RefreshCw,
  ShieldAlert,
} from "lucide-react";
import type { RemoteDisplayInfo } from "../../api/remote";
import { useI18n } from "../../i18n";
import { formatRustDeskId } from "../../utils/format";
import type { RemoteSessionStage } from "./RemoteHud";

const endMessages = {
  admin_kicked: ["remote.closed.adminKickedTitle", "remote.closed.adminKickedDesc"],
  share_expired: ["remote.closed.shareExpiredTitle", "remote.closed.shareExpiredDesc"],
  session_expired: ["remote.closed.sessionExpiredTitle", "remote.closed.sessionExpiredDesc"],
} as const;

export type RemoteEndReasonCode = keyof typeof endMessages | null;

interface RemoteOverlaysProps {
  stage: RemoteSessionStage;
  displayName: string;
  normalizedId: string;
  hasVideoFrame: boolean;
  waitingFrameSlow?: boolean;
  activeDisplayInfo?: RemoteDisplayInfo;
  authReason: "password_needed" | "wrong_password";
  authMessage: string;
  authPassword: string;
  authPasswordRef?: RefObject<HTMLInputElement | null>;
  showPassword: boolean;
  rememberPassword: boolean;
  auth2faCode: string;
  auth2faMessage: string;
  authSubmitting: boolean;
  endReason: string;
  endReasonCode?: RemoteEndReasonCode;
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
  onRefreshVideo?: () => void;
  onReconnect: () => void;
  onCancelReconnect: () => void;
  onDisconnect: () => void;
  onExitToConsole: () => void;
}

const overlayLayout = "fixed inset-0 z-30 flex items-center-safe justify-center overflow-y-auto overscroll-contain p-6 pt-[calc(env(safe-area-inset-top)+52px)] pb-[max(1.5rem,env(safe-area-inset-bottom))] sm:pointer-fine:pt-6";

export function RemoteOverlays({
  stage,
  displayName,
  normalizedId,
  hasVideoFrame,
  waitingFrameSlow = false,
  activeDisplayInfo,
  authReason,
  authMessage,
  authPassword,
  authPasswordRef,
  showPassword,
  rememberPassword,
  auth2faCode,
  auth2faMessage,
  authSubmitting,
  endReason,
  endReasonCode = null,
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
  onRefreshVideo,
  onReconnect,
  onCancelReconnect,
  onDisconnect,
  onExitToConsole,
}: RemoteOverlaysProps) {
  const { t } = useI18n();

  const progressSteps = [
    { key: "probe", label: t("remote.stage.stepProbe") },
    { key: "connect", label: t("remote.stage.stepConnect") },
    { key: "auth", label: t("remote.stage.stepAuth") },
    { key: "video", label: t("remote.stage.stepVideo") },
  ];
  const currentStepIdx =
    stage === "probing"
      ? 0
      : stage === "connecting" || stage === "handshaking"
        ? 1
        : stage === "auth_waiting_accept"
          ? 2
          : 3;

  const isHardTerminated =
    endReasonCode === "admin_kicked" || endReasonCode === "share_expired";

  const message = endReasonCode && endMessages[endReasonCode];
  const endTitle = message ? t(message[0]) : t("remote.closed.title");
  const endBody = message ? t(message[1]) : endReason || t("remote.closed.defaultReason");

  return (
    <>
      {/* Waiting for initial decoded frame overlay */}
      {stage === "ready" && !hasVideoFrame && (
        <div className="pointer-events-none absolute inset-0 z-30 flex flex-col items-center justify-center gap-3 bg-slate-950/75 p-6 text-center text-sm text-slate-300 sm:pointer-fine:fixed">
          <Loader2 className="h-7 w-7 animate-spin text-blue-400" />
          <span>{t("remote.stage.waitingFrame")}</span>
          {activeDisplayInfo && (
            <span className="font-mono text-xs text-slate-500">
              {activeDisplayInfo.width}×{activeDisplayInfo.height}
            </span>
          )}
          {waitingFrameSlow && onRefreshVideo && (
            <div className="pointer-events-auto mt-2 flex flex-col items-center gap-2">
              <p className="max-w-xs text-xs text-amber-300/90">
                {t("remote.notice.waitingFrameSlow")}
              </p>
              <button
                type="button"
                onClick={onRefreshVideo}
                className="inline-flex items-center gap-1.5 rounded-xl border border-blue-500/40 bg-blue-600/20 px-3.5 py-1.5 text-xs font-medium text-blue-200 transition hover:bg-blue-600/35"
              >
                <RefreshCw className="h-3.5 w-3.5" />
                <span>{t("remote.hud.refreshVideo")}</span>
              </button>
            </div>
          )}
        </div>
      )}

      {/* Connecting / Probing / Handshaking / Waiting Accept Overlays */}
      {(stage === "probing" ||
        stage === "connecting" ||
        stage === "handshaking" ||
        stage === "auth_waiting_accept") && (
        <div className={`${overlayLayout} bg-slate-950/90`}>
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

            {/* 4-Step Connection Progress Stepper */}
            <ol className="mt-5 grid grid-cols-4 gap-1.5 text-[10px]">
              {progressSteps.map((step, idx) => {
                const done = idx < currentStepIdx;
                const active = idx === currentStepIdx;
                return (
                  <li key={step.key} className="flex flex-col items-center gap-1">
                    <span
                      className={`flex h-5 w-5 items-center justify-center rounded-full border font-mono text-[10px] font-semibold ${
                        done
                          ? "border-emerald-500/50 bg-emerald-500/20 text-emerald-300"
                          : active
                            ? "border-blue-400 bg-blue-600/30 text-blue-200"
                            : "border-slate-700 bg-slate-950 text-slate-500"
                      }`}
                    >
                      {done ? <Check className="h-3 w-3" /> : idx + 1}
                    </span>
                    <span
                      className={
                        active
                          ? "font-medium text-blue-200"
                          : done
                            ? "text-emerald-300/80"
                            : "text-slate-500"
                      }
                    >
                      {step.label}
                    </span>
                  </li>
                );
              })}
            </ol>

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
        <div className={`${overlayLayout} bg-slate-950/90 select-text`}>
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
              <div
                role="alert"
                className="mt-4 flex items-start gap-2 rounded-xl border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
              >
                <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
                <div className="space-y-0.5">
                  {authReason === "wrong_password" && (
                    <div>{t("remote.auth.wrongPassword")}</div>
                  )}
                  {authMessage && (
                    <div className="text-rose-200/85">{authMessage}</div>
                  )}
                </div>
              </div>
            )}

            <form onSubmit={onPasswordSubmit} className="mt-5 space-y-4">
              <div>
                <label
                  htmlFor="remote-auth-password"
                  className="mb-1.5 block text-xs font-medium text-slate-300"
                >
                  {t("remote.auth.passwordLabel")}
                </label>
                <div className="relative">
                  <input
                    id="remote-auth-password"
                    ref={authPasswordRef}
                    type={showPassword ? "text" : "password"}
                    autoFocus
                    autoComplete="current-password"
                    value={authPassword}
                    onChange={(e) => onAuthPasswordChange(e.target.value)}
                    placeholder={t("remote.auth.passwordPlaceholder")}
                    className="w-full rounded-xl border border-slate-700 bg-slate-950 py-2.5 pr-10 pl-3.5 text-base text-slate-100 placeholder-slate-500 focus:border-blue-500 focus:outline-none sm:pointer-fine:text-sm"
                  />
                  <button
                    type="button"
                    onClick={onToggleShowPassword}
                    aria-pressed={showPassword}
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
                    className="mt-0.5 h-3.5 w-3.5 shrink-0 rounded border-slate-600 bg-slate-900 text-base text-blue-500 focus:ring-blue-500 sm:pointer-fine:text-xs"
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

            <div className="space-y-2">
              <button
                type="button"
                disabled={authSubmitting}
                onClick={onRequestApproval}
                className="w-full rounded-xl border border-slate-700 bg-slate-800/80 px-4 py-2.5 text-xs font-medium text-slate-200 transition hover:bg-slate-700 disabled:opacity-50"
              >
                {t("remote.auth.requestApproval")}
              </button>
              <button
                type="button"
                onClick={onExitToConsole}
                className="inline-flex w-full items-center justify-center gap-1.5 rounded-xl px-4 py-2 text-xs text-slate-400 transition hover:bg-slate-800/60 hover:text-slate-200"
              >
                <ArrowLeft className="h-3.5 w-3.5" />
                <span>
                  {isGuest
                    ? t("remote.share.backToShare")
                    : t("remote.page.backConsole")}
                </span>
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Remote Peer 2FA Prompt */}
      {stage === "auth_2fa_required" && (
        <div className={`${overlayLayout} bg-slate-950/90 select-text`}>
          <div className="w-full max-w-sm rounded-2xl border border-slate-800 bg-slate-900/95 p-6 shadow-2xl">
            <h2 className="text-base font-semibold text-slate-100">
              {t("remote.auth.2faTitle")}
            </h2>
            <p className="mt-1.5 text-xs text-slate-400">
              {t("remote.auth.2faDesc")}
            </p>
            {auth2faMessage && (
              <div
                role="alert"
                className="mt-3 flex items-start gap-2 rounded-xl border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
              >
                <AlertTriangle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span>{auth2faMessage}</span>
              </div>
            )}
            <form onSubmit={on2faSubmit} className="mt-4 space-y-3">
              <input
                type="text"
                inputMode="numeric"
                autoComplete="one-time-code"
                autoFocus
                maxLength={12}
                value={auth2faCode}
                onChange={(e) => onAuth2faCodeChange(e.target.value)}
                placeholder={t("remote.auth.2faPlaceholder")}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3.5 py-2.5 text-center font-mono text-base tracking-widest text-slate-100 focus:border-blue-500 focus:outline-none sm:pointer-fine:text-lg"
              />
              <button
                type="submit"
                disabled={!auth2faCode.trim() || authSubmitting}
                className="flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
              >
                {authSubmitting && <Loader2 className="h-4 w-4 animate-spin" />}
                <span>{t("remote.auth.2faSubmit")}</span>
              </button>
              <button
                type="button"
                onClick={onExitToConsole}
                className="inline-flex w-full items-center justify-center gap-1.5 rounded-xl px-4 py-2 text-xs text-slate-400 transition hover:bg-slate-800/60 hover:text-slate-200"
              >
                <ArrowLeft className="h-3.5 w-3.5" />
                <span>
                  {isGuest
                    ? t("remote.share.backToShare")
                    : t("remote.page.backConsole")}
                </span>
              </button>
            </form>
          </div>
        </div>
      )}

      {/* Exponential Backoff Auto-Reconnecting Overlay */}
      {stage === "reconnecting" && (
        <div className={`${overlayLayout} bg-slate-950/90 select-text`}>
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
        <div className={`${overlayLayout} bg-slate-950/92 select-text`}>
          <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900/95 p-7 text-center shadow-2xl">
            <div
              className={`mx-auto mb-4 flex h-12 w-12 items-center justify-center rounded-2xl ${
                isHardTerminated
                  ? "bg-amber-500/15 text-amber-400"
                  : stage === "error"
                    ? "bg-rose-500/15 text-rose-400"
                    : "bg-slate-800 text-slate-300"
              }`}
            >
              {isHardTerminated ? (
                <ShieldAlert className="h-6 w-6" />
              ) : stage === "error" ? (
                <AlertTriangle className="h-6 w-6" />
              ) : (
                <PowerOff className="h-6 w-6" />
              )}
            </div>
            <h2 className="text-base font-semibold text-slate-100">
              {endTitle}
            </h2>
            <p className="mt-2 text-xs leading-relaxed text-slate-400">
              {endBody}
            </p>
            <div className="mt-6 flex flex-wrap items-center justify-center gap-2.5">
              {!isGuest && !isHardTerminated && (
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
                  {isGuest
                    ? t("remote.share.backToShare")
                    : t("remote.page.backConsole")}
                </span>
              </button>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
