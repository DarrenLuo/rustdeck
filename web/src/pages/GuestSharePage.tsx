import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useRef,
  useState,
  type FormEvent,
} from "react";
import {
  AlertTriangle,
  Clock,
  Eye,
  FolderOpen,
  KeyRound,
  Loader2,
  MonitorPlay,
  Shield,
  User as UserIcon,
} from "lucide-react";
import { ApiError } from "../api/client";
import {
  createPublicShareTicket,
  getPublicShareInfo,
  type RemoteTicketResponse,
} from "../api/remote";
import type { PublicShareInfo } from "../api/types";
import { LanguageToggle } from "../components/LanguageToggle";
import { PasswordInput } from "../components/PasswordInput";
import { RustDeckLogo } from "../components/RustDeckLogo";
import { PlatformBadge, ToneBadge } from "../components/StatusBadge";
import { ThemeToggle } from "../components/ThemeProvider";
import { useI18n } from "../i18n";
import { probeBrowserDecoder, type DecoderMode } from "../remote/decoder";
import { formatDuration, formatRustDeskId, formatTime } from "../utils/format";

const RemoteSessionPage = lazy(() => import("./RemoteSessionPage"));

interface GuestSharePageProps {
  token: string;
}

export default function GuestSharePage({ token }: GuestSharePageProps) {
  const { t } = useI18n();
  const tRef = useRef(t);
  tRef.current = t;

  const [loading, setLoading] = useState(true);
  const [info, setInfo] = useState<PublicShareInfo | null>(null);
  const [loadError, setLoadError] = useState("");
  const [decoderSupport, setDecoderSupport] = useState<DecoderMode | "probing">(
    "probing",
  );
  const [nowSec, setNowSec] = useState(() => Math.floor(Date.now() / 1000));
  const [guestName, setGuestName] = useState("");
  const [passcode, setPasscode] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [submitError, setSubmitError] = useState("");
  const [activeTicket, setActiveTicket] = useState<RemoteTicketResponse | null>(
    null,
  );

  // Probe browser decoding capabilities upfront BEFORE consuming a 1-use guest share quota
  useEffect(() => {
    let active = true;
    void probeBrowserDecoder().then((res) => {
      if (active) setDecoderSupport(res.mode);
    });
    return () => {
      active = false;
    };
  }, []);

  const fetchInfo = useCallback(async () => {
    setLoading(true);
    setLoadError("");
    try {
      const data = await getPublicShareInfo(token);
      setInfo(data);
    } catch (err) {
      setInfo(null);
      setLoadError(
        err instanceof Error
          ? err.message
          : tRef.current("remote.share.notFoundDesc"),
      );
    } finally {
      setLoading(false);
    }
  }, [token]);

  useEffect(() => {
    void fetchInfo();
  }, [fetchInfo]);

  useEffect(() => {
    if (!info || info.status !== "active" || activeTicket) return;
    setNowSec(Math.floor(Date.now() / 1000));
    const id = window.setInterval(() => {
      setNowSec(Math.floor(Date.now() / 1000));
    }, 1000);
    return () => window.clearInterval(id);
  }, [info, activeTicket]);

  const handleJoin = async (e: FormEvent) => {
    e.preventDefault();
    if (!info || info.status !== "active" || submitting) return;
    if (decoderSupport === "unsupported") {
      setSubmitError(t("remote.error.unsupportedDecoder"));
      return;
    }
    if (info.requires_passcode && !passcode.trim()) {
      setSubmitError(t("remote.share.passcodeRequired"));
      return;
    }
    setSubmitting(true);
    setSubmitError("");
    try {
      const ticket = await createPublicShareTicket(token, {
        guest_name: guestName.trim() || undefined,
        passcode: info.requires_passcode ? passcode : undefined,
      });
      setPasscode("");
      setActiveTicket(ticket);
    } catch (err) {
      if (err instanceof ApiError && err.retryAfter) {
        setSubmitError(
          t("login.rateLimitSuffix", {
            message: err.message,
            seconds: err.retryAfter,
          }),
        );
      } else {
        setSubmitError(
          err instanceof Error ? err.message : t("remote.share.joinFailed"),
        );
      }
    } finally {
      setSubmitting(false);
    }
  };

  if (activeTicket) {
    return (
      <Suspense
        fallback={
          <div className="force-dark fixed inset-0 flex items-center justify-center bg-[#070b14] text-slate-300">
            <Loader2 className="h-6 w-6 animate-spin text-blue-400" />
          </div>
        }
      >
        <RemoteSessionPage
          deviceId={activeTicket.device_id}
          guestTicket={activeTicket}
          onExitToConsole={() => {
            setActiveTicket(null);
            void fetchInfo();
          }}
        />
      </Suspense>
    );
  }

  const isViewOnly = info?.permission !== "control";
  const remainingSec = info ? Math.max(0, info.expires_at - nowSec) : 0;
  const effectiveStatus =
    info?.status === "active" && info.expires_at > 0 && remainingSec === 0
      ? "expired"
      : info?.status;
  const statusReasonKey =
    effectiveStatus === "revoked"
      ? "remote.share.statusRevoked"
      : effectiveStatus === "expired"
        ? "remote.share.statusExpired"
        : effectiveStatus === "exhausted"
          ? "remote.share.statusExhausted"
          : null;

  return (
    <div className="console-bg relative flex min-h-dvh flex-col items-center justify-center p-4 pt-16">
      <div className="fixed top-4 right-4 z-20 flex items-center gap-2">
        <LanguageToggle className="shadow-lg shadow-black/20 backdrop-blur-md" />
        <ThemeToggle className="shadow-lg shadow-black/20 backdrop-blur-md" />
      </div>

      <div className="w-full max-w-md space-y-5">
        <div className="flex flex-col items-center text-center">
          <RustDeckLogo className="mb-3 h-14 w-14 drop-shadow-[0_10px_24px_rgba(34,211,238,0.2)]" />
          <h1 className="text-xl font-bold tracking-tight text-slate-100">
            RustDeck
          </h1>
          <p className="mt-1 text-xs text-slate-400">
            {t("remote.share.guestSubtitle")}
          </p>
        </div>

        <div className="rounded-2xl border border-slate-800/90 bg-slate-900/85 p-6 shadow-2xl shadow-black/50 backdrop-blur-md">
          {loading ? (
            <div className="flex flex-col items-center justify-center gap-3 py-10 text-sm text-slate-400">
              <Loader2 className="h-6 w-6 animate-spin text-blue-400" />
              <span>{t("common.loading")}</span>
            </div>
          ) : !info ? (
            <div className="space-y-3 py-4 text-center">
              <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-2xl bg-rose-500/15 text-rose-400">
                <AlertTriangle className="h-6 w-6" />
              </div>
              <h2 className="text-base font-semibold text-slate-100">
                {t("remote.share.unavailableTitle")}
              </h2>
              <p className="text-xs leading-relaxed text-slate-400">
                {loadError || t("remote.share.notFoundDesc")}
              </p>
            </div>
          ) : (
            <div className="space-y-5">
              {/* Target Device Summary */}
              <div className="rounded-xl border border-slate-800 bg-slate-950/75 p-4">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="truncate text-base font-semibold text-slate-100">
                      {info.device_hostname || formatRustDeskId(info.device_id)}
                    </div>
                    <div className="mt-0.5 font-mono text-xs text-slate-400">
                      {formatRustDeskId(info.device_id)}
                    </div>
                  </div>
                  {info.platform && (
                    <PlatformBadge
                      platform={info.platform}
                      os={info.platform}
                    />
                  )}
                </div>

                {info.label && (
                  <p className="mt-2.5 text-xs text-slate-300">{info.label}</p>
                )}

                <div className="mt-3 flex flex-wrap gap-1.5">
                  <ToneBadge tone={isViewOnly ? "amber" : "cyan"}>
                    {isViewOnly ? (
                      <Eye className="h-3 w-3" />
                    ) : (
                      <MonitorPlay className="h-3 w-3" />
                    )}
                    <span>
                      {isViewOnly
                        ? t("remote.share.permViewOnly")
                        : t("remote.share.permControl")}
                    </span>
                  </ToneBadge>
                  {!isViewOnly && info.allow_file_transfer && (
                    <ToneBadge tone="blue">
                      <FolderOpen className="h-3 w-3" />
                      <span>{t("remote.share.filesAllowed")}</span>
                    </ToneBadge>
                  )}
                  {info.watermark_enabled && (
                    <ToneBadge tone="violet">
                      <Shield className="h-3 w-3" />
                      <span>{t("remote.share.watermarkOn")}</span>
                    </ToneBadge>
                  )}
                </div>

                <div className="mt-3 flex flex-wrap items-center justify-between gap-2 border-t border-slate-800/80 pt-2.5 text-[11px] tabular-nums text-slate-400">
                  <span className="inline-flex items-center gap-1">
                    <Clock className="h-3 w-3 text-slate-500" />
                    <span>
                      {effectiveStatus === "active" && remainingSec > 0
                        ? t("remote.share.remainingCountdown", {
                            time: formatDuration(remainingSec),
                          })
                        : t("remote.share.expiresAtLabel", {
                            time: formatTime(info.expires_at),
                          })}
                    </span>
                  </span>
                  <span className="font-mono">
                    {t("remote.share.remainingUses", {
                      count: info.remaining_uses,
                    })}
                  </span>
                </div>
              </div>

              {decoderSupport === "unsupported" && (
                <div
                  role="alert"
                  className="flex items-start gap-2.5 rounded-xl border border-rose-500/35 bg-rose-500/10 p-3.5 text-xs text-rose-200"
                >
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-rose-400" />
                  <span>{t("remote.error.unsupportedDecoder")}</span>
                </div>
              )}

              {statusReasonKey ? (
                <div
                  role="alert"
                  className="flex items-start gap-2.5 rounded-xl border border-rose-500/35 bg-rose-500/10 p-3.5 text-xs text-rose-200"
                >
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-rose-400" />
                  <span>{t(statusReasonKey)}</span>
                </div>
              ) : (
                <form onSubmit={handleJoin} className="space-y-4">
                  {submitError && (
                    <div
                      role="alert"
                      className="rounded-xl border border-rose-500/40 bg-rose-500/10 px-3.5 py-2.5 text-xs text-rose-300"
                    >
                      {submitError}
                    </div>
                  )}

                  <label className="block">
                    <span className="mb-1.5 block text-xs font-medium text-slate-300">
                      {t("remote.share.guestNameLabel")}
                    </span>
                    <div className="relative">
                      <UserIcon className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
                      <input
                        type="text"
                        maxLength={40}
                        value={guestName}
                        onChange={(e) => setGuestName(e.target.value)}
                        placeholder={t("remote.share.guestNamePlaceholder")}
                        className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pr-3 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                      />
                    </div>
                  </label>

                  {info.requires_passcode && (
                    <label className="block">
                      <span className="mb-1.5 block text-xs font-medium text-slate-300">
                        {t("remote.share.passcodeLabel")}{" "}
                        <span className="text-rose-400">*</span>
                      </span>
                      <div className="relative">
                        <KeyRound className="pointer-events-none absolute top-1/2 left-3 z-10 h-4 w-4 -translate-y-1/2 text-slate-500" />
                        <PasswordInput
                          value={passcode}
                          onChange={(e) => {
                            setPasscode(e.target.value);
                            if (submitError) setSubmitError("");
                          }}
                          autoFocus
                          autoComplete="off"
                          placeholder={t("remote.share.passcodePlaceholder")}
                          className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pr-10 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                        />
                      </div>
                    </label>
                  )}

                  <button
                    type="submit"
                    disabled={
                      submitting ||
                      decoderSupport === "probing" ||
                      decoderSupport === "unsupported"
                    }
                    className="flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-semibold text-white shadow-lg shadow-blue-600/20 transition hover:bg-blue-500 disabled:opacity-50"
                  >
                    {submitting || decoderSupport === "probing" ? (
                      <Loader2 className="h-4 w-4 animate-spin" />
                    ) : (
                      <MonitorPlay className="h-4 w-4" />
                    )}
                    <span>
                      {submitting
                        ? t("remote.share.joining")
                        : t("remote.share.joinBtn")}
                    </span>
                  </button>
                </form>
              )}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
