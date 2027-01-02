import { useEffect, useState } from "react";
import { Activity, Wifi } from "lucide-react";
import { useI18n } from "../../i18n";
import { routeLabels } from "./remoteControlLabels";
import type { RemoteHudProps } from "./RemoteHud";

type DiagnosticsProps = Pick<RemoteHudProps,
  | "transport" | "routeReason" | "decoderMode" | "probeInfo" | "audioSupported" | "stats" | "rttMs"
  | "hudVisible" | "shortcutMenuOpen" | "qualityMenuOpen" | "displayMenuOpen"
>;

export function RemoteDiagnostics({
  transport, routeReason, decoderMode, probeInfo, audioSupported, stats, rttMs,
  hudVisible, shortcutMenuOpen, qualityMenuOpen, displayMenuOpen,
}: DiagnosticsProps) {
  const { t } = useI18n();
  const [diagOpen, setDiagOpen] = useState(false);

  useEffect(() => {
    if (!hudVisible || shortcutMenuOpen || qualityMenuOpen || displayMenuOpen) setDiagOpen(false);
  }, [hudVisible, shortcutMenuOpen, qualityMenuOpen, displayMenuOpen]);

  const decoderLabel =
    decoderMode === "mse"
      ? t("remote.hud.decoderMse")
      : stats.hardwareAcceleration === "software"
        ? t("remote.hud.decoderWebCodecsSw")
        : t("remote.hud.decoderWebCodecs");
  const secureContext = probeInfo?.secureContext ?? Boolean(window.isSecureContext);
  const clipboardApiReady =
    secureContext &&
    Boolean(navigator.clipboard?.writeText);
  const kbLockSupported =
    secureContext &&
    Boolean((navigator as Navigator & { keyboard?: { lock?: unknown } }).keyboard?.lock);

  return (
    <div className="relative shrink-0">
      <button
        type="button"
        onClick={() => setDiagOpen((v) => !v)}
        aria-expanded={diagOpen}
        aria-label={t("remote.hud.diagTitle")}
        className={`inline-flex items-center gap-1.5 rounded-lg border px-2 py-0.5 font-mono text-[11px] tabular-nums transition ${
          diagOpen
            ? "border-blue-500/50 bg-blue-600/20 text-blue-200"
            : "border-slate-700/70 bg-slate-800/75 text-slate-300 hover:bg-slate-800"
        }`}
        title={t("remote.hud.diagTitle")}
      >
        {transport ? (
          <Wifi
            className={`h-3 w-3 shrink-0 ${
              transport === "direct" ? "text-emerald-400" : "text-cyan-400"
            }`}
          />
        ) : (
          <Activity className="h-3 w-3 shrink-0 text-slate-400" />
        )}
        <span className="hidden items-center gap-1.5 md:inline-flex">
          {stats.codec && (
            <span className="uppercase text-blue-300">{stats.codec}</span>
          )}
          <span className="text-slate-600">·</span>
          <span>{stats.fps} fps</span>
          {rttMs !== null && (
            <>
              <span className="text-slate-600">·</span>
              <span>{rttMs}ms</span>
            </>
          )}
        </span>
      </button>

      {diagOpen && (
        <div className="absolute top-full left-0 mt-1.5 w-72 rounded-xl border border-slate-700 bg-slate-900/98 p-3 text-xs shadow-2xl backdrop-blur-xl">
          <div className="mb-2 flex items-center justify-between border-b border-slate-800 pb-1.5 font-semibold text-slate-100">
            <span>{t("remote.hud.diagTitle")}</span>
            <span className="font-mono text-[10px] text-slate-400">
              {stats.width > 0 ? `${stats.width}×${stats.height}` : ""}
            </span>
          </div>
          <dl className="space-y-1.5 text-[11px]">
            <div className="flex items-center justify-between gap-2">
              <dt className="text-slate-400">
                {t("remote.hud.diagSecureContext")}
              </dt>
              <dd
                className={
                  secureContext
                    ? "font-medium text-emerald-300"
                    : "font-medium text-amber-300"
                }
              >
                {secureContext
                  ? t("remote.hud.diagYes")
                  : t("remote.hud.diagNo")}
              </dd>
            </div>
            <div className="flex items-center justify-between gap-2">
              <dt className="text-slate-400">
                {t("remote.hud.diagDecoder")}
              </dt>
              <dd className="font-mono text-blue-300">{decoderLabel}</dd>
            </div>
            {probeInfo && probeInfo.supportedCodecs.length > 0 && (
              <div className="flex items-center justify-between gap-2">
                <dt className="text-slate-400">
                  {t("remote.hud.diagCodecs")}
                </dt>
                <dd className="font-mono uppercase text-slate-200">
                  {probeInfo.supportedCodecs.join(", ")}
                </dd>
              </div>
            )}
            <div className="flex items-center justify-between gap-2">
              <dt className="text-slate-400">
                {t("remote.hud.diagTransport")}
              </dt>
              <dd className="text-slate-200">
                {transport === "direct"
                  ? t("remote.hud.transportDirect")
                  : t("remote.hud.transportRelay")}
                {rttMs !== null ? ` (${rttMs}ms)` : ""}
              </dd>
            </div>
            {routeReason && (
              <div className="flex items-center justify-between gap-2">
                <dt className="text-slate-400">
                  {t("remote.hud.diagRouteReason")}
                </dt>
                <dd
                  className={
                    routeReason === "web_lan_direct"
                      ? "text-emerald-300"
                      : "text-amber-300"
                  }
                >
                  {routeLabels[routeReason] ? t(routeLabels[routeReason]) : routeReason}
                </dd>
              </div>
            )}
            <div className="flex items-center justify-between gap-2">
              <dt className="text-slate-400">
                {t("remote.hud.diagAudio")}
              </dt>
              <dd
                className={
                  audioSupported ? "text-emerald-300" : "text-amber-300"
                }
              >
                {audioSupported
                  ? t("remote.hud.diagYes")
                  : t("remote.hud.diagHttpsRequired")}
              </dd>
            </div>
            <div className="flex items-center justify-between gap-2">
              <dt className="text-slate-400">
                {t("remote.hud.diagClipboard")}
              </dt>
              <dd
                className={
                  clipboardApiReady ? "text-emerald-300" : "text-amber-300"
                }
              >
                {clipboardApiReady
                  ? t("remote.hud.diagYes")
                  : t("remote.hud.diagHttpsRequired")}
              </dd>
            </div>
            <div className="flex items-center justify-between gap-2">
              <dt className="text-slate-400">
                {t("remote.hud.diagKeyboardLock")}
              </dt>
              <dd
                className={
                  kbLockSupported ? "text-emerald-300" : "text-slate-400"
                }
              >
                {kbLockSupported
                  ? t("remote.hud.diagYes")
                  : secureContext
                    ? t("remote.hud.diagNo")
                    : t("remote.hud.diagHttpsRequired")}
              </dd>
            </div>
          </dl>
        </div>
      )}
    </div>
  );
}
