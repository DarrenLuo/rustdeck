import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import {
  Activity,
  ArrowLeft,
  Check,
  ChevronDown,
  Clipboard as ClipboardIcon,
  Clock,
  Command,
  Eye,
  EyeOff,
  FolderOpen,
  Gauge,
  GripVertical,
  Hand,
  Keyboard,
  Maximize2,
  Minimize2,
  Monitor,
  MoreHorizontal,
  Pin,
  PinOff,
  PowerOff,
  RefreshCw,
  SlidersHorizontal,
  Terminal as TerminalIcon,
  Volume2,
  VolumeX,
  Wifi,
  ZoomIn,
} from "lucide-react";
import type { RemoteDisplayInfo, RemoteQuality } from "../../api/remote";
import { useI18n, type TranslationKey } from "../../i18n";
import type {
  CodecPreference,
  DecodedVideoStats,
  DecoderMode,
  DecoderProbeResult,
} from "../../remote/decoder";
import type {
  KeyboardInputMode,
  RemoteShortcutId,
  TargetPlatform,
} from "../../remote/input";
import { formatRustDeskId } from "../../utils/format";

export type RemoteSessionStage =
  | "probing"
  | "connecting"
  | "handshaking"
  | "auth_required"
  | "auth_waiting_accept"
  | "auth_2fa_required"
  | "ready"
  | "reconnecting"
  | "closed"
  | "error";

export type RemoteScaleMode = "fit" | "actual";

const CODEC_ORDER = ["h264", "vp9", "h265", "av1", "vp8"] as const;
const CODEC_LABELS: Record<(typeof CODEC_ORDER)[number], string> = {
  h264: "H.264",
  vp9: "VP9",
  h265: "H.265",
  av1: "AV1",
  vp8: "VP8",
};

interface RemoteHudProps {
  stage: RemoteSessionStage;
  displayName: string;
  normalizedId: string;
  transport: "direct" | "relay" | null;
  routeReason?: string;
  decoderMode: DecoderMode;
  probeInfo: DecoderProbeResult | null;
  targetPlatform: TargetPlatform;
  sasEnabled?: boolean;
  stats: DecodedVideoStats;
  rttMs: number | null;
  displays: RemoteDisplayInfo[];
  currentDisplay: number;
  quality: RemoteQuality;
  codecPreference: CodecPreference;
  scaleMode: RemoteScaleMode;
  keyInputMode: KeyboardInputMode;
  swapCmdCtrl: boolean;
  isFullscreen: boolean;
  hudPinned: boolean;
  hudVisible: boolean;
  shortcutMenuOpen: boolean;
  qualityMenuOpen: boolean;
  displayMenuOpen: boolean;
  clipboardOpen: boolean;
  clipboardUnread: boolean;
  filesOpen: boolean;
  hasActiveFileTransfer: boolean;
  audioSupported: boolean;
  audioEnabled: boolean;
  privacySupported: boolean;
  privacyModeOn: boolean;
  terminalSupported?: boolean;
  touchpadMode: boolean;
  mobileBarOpen: boolean;
  zoomScale: number;
  readOnly?: boolean;
  allowFileTransfer?: boolean;
  expiresAt?: number | null;
  isGuest?: boolean;
  onRevealHud: () => void;
  onHudMouseEnter: () => void;
  onHudMouseLeave: () => void;
  onToggleDisplayMenu: () => void;
  onSwitchDisplay: (idx: number) => void;
  onToggleQualityMenu: () => void;
  onQualityChange: (q: RemoteQuality) => void;
  onCodecPreferenceChange: (pref: CodecPreference) => void;
  onToggleKeyInputMode: () => void;
  onToggleSwapCmdCtrl: () => void;
  onToggleScaleMode: () => void;
  onToggleShortcutMenu: () => void;
  onSendShortcut: (id: RemoteShortcutId) => void;
  onRefreshVideo: () => void;
  onToggleAudio: () => void;
  onToggleFiles: () => void;
  onTogglePrivacyMode: () => void;
  onOpenTerminal?: () => void;
  onToggleTouchpadMode: () => void;
  onToggleMobileBar: () => void;
  onResetZoom: () => void;
  onToggleClipboard: () => void;
  onToggleFullscreen: () => void;
  onToggleHudPinned: () => void;
  onDisconnect: () => void;
  onExitToConsole: () => void;
}

export function RemoteHud({
  stage,
  displayName,
  normalizedId,
  transport,
  routeReason = "",
  decoderMode,
  probeInfo,
  targetPlatform,
  sasEnabled = true,
  stats,
  rttMs,
  displays,
  currentDisplay,
  quality,
  codecPreference,
  scaleMode,
  keyInputMode,
  swapCmdCtrl,
  isFullscreen,
  hudPinned,
  hudVisible,
  shortcutMenuOpen,
  qualityMenuOpen,
  displayMenuOpen,
  clipboardOpen,
  clipboardUnread,
  filesOpen,
  hasActiveFileTransfer,
  audioSupported,
  audioEnabled,
  privacySupported,
  privacyModeOn,
  terminalSupported = false,
  touchpadMode,
  mobileBarOpen,
  zoomScale,
  readOnly = false,
  allowFileTransfer = true,
  expiresAt = null,
  isGuest = false,
  onRevealHud,
  onHudMouseEnter,
  onHudMouseLeave,
  onToggleDisplayMenu,
  onSwitchDisplay,
  onToggleQualityMenu,
  onQualityChange,
  onCodecPreferenceChange,
  onToggleKeyInputMode,
  onToggleSwapCmdCtrl,
  onToggleScaleMode,
  onToggleShortcutMenu,
  onSendShortcut,
  onRefreshVideo,
  onToggleAudio,
  onToggleFiles,
  onTogglePrivacyMode,
  onOpenTerminal,
  onToggleTouchpadMode,
  onToggleMobileBar,
  onResetZoom,
  onToggleClipboard,
  onToggleFullscreen,
  onToggleHudPinned,
  onDisconnect,
  onExitToConsole,
}: RemoteHudProps) {
  const { t } = useI18n();
  const [nowSec, setNowSec] = useState(() => Math.floor(Date.now() / 1000));
  const [diagOpen, setDiagOpen] = useState(false);
  const [moreOpen, setMoreOpen] = useState(false);
  const [hudOffsetX, setHudOffsetX] = useState(0);
  const dragStateRef = useRef<{ startX: number; baseOffset: number } | null>(
    null,
  );
  const headerRef = useRef<HTMLElement | null>(null);

  // Mark hidden HUD inert so Tab never focuses invisible buttons
  useEffect(() => {
    const el = headerRef.current as (HTMLElement & { inert?: boolean }) | null;
    if (el) el.inert = !hudVisible;
    if (!hudVisible) {
      setDiagOpen(false);
      setMoreOpen(false);
    }
  }, [hudVisible]);

  // Close popovers if another HUD menu opens
  useEffect(() => {
    if (shortcutMenuOpen || qualityMenuOpen || displayMenuOpen) {
      setDiagOpen(false);
      setMoreOpen(false);
    }
  }, [shortcutMenuOpen, qualityMenuOpen, displayMenuOpen]);

  useEffect(() => {
    if (!expiresAt) return;
    setNowSec(Math.floor(Date.now() / 1000));
    const id = window.setInterval(() => {
      setNowSec(Math.floor(Date.now() / 1000));
    }, 1000);
    return () => window.clearInterval(id);
  }, [expiresAt]);

  const remainingSec = expiresAt ? Math.max(0, expiresAt - nowSec) : null;
  const countdownText =
    remainingSec !== null
      ? remainingSec >= 3600
        ? `${Math.floor(remainingSec / 3600)}h ${Math.floor((remainingSec % 3600) / 60)}m`
        : `${String(Math.floor(remainingSec / 60)).padStart(2, "0")}:${String(
            remainingSec % 60,
          ).padStart(2, "0")}`
      : null;

  const statusDotClass =
    stage === "ready"
      ? "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.8)]"
      : stage === "error"
        ? "bg-rose-400 shadow-[0_0_8px_rgba(251,113,133,0.8)]"
        : stage === "closed"
          ? "bg-slate-500"
          : "animate-pulse bg-amber-400 shadow-[0_0_8px_rgba(251,191,36,0.8)]";

  const decoderLabel =
    decoderMode === "mse"
      ? t("remote.hud.decoderMse")
      : stats.hardwareAcceleration === "software"
        ? t("remote.hud.decoderWebCodecsSw")
        : t("remote.hud.decoderWebCodecs");

  const codecs = probeInfo?.supportedCodecs;
  const orderedCodecs = codecs
    ? CODEC_ORDER.filter((codec) => codecs.includes(codec))
    : [];
  const activeCodec: CodecPreference =
    codecPreference === "auto" || orderedCodecs.includes(codecPreference)
      ? codecPreference
      : "auto";
  const codecOptions: CodecPreference[] = ["auto", ...orderedCodecs];
  const codecSelector =
    (qualityMenuOpen || moreOpen) &&
    decoderMode === "webcodecs" &&
    orderedCodecs.length > 1 && (
      <div className="mt-1.5 border-t border-slate-800 pt-1.5">
        <div className="px-1.5 pb-1 text-[11px] font-medium text-slate-400">
          {t("remote.hud.codecPreference")}
        </div>
        <div
          role="radiogroup"
          aria-label={t("remote.hud.codecPreference")}
          className="grid grid-cols-2 gap-0.5 rounded-lg bg-slate-950/70 p-0.5 ring-1 ring-slate-800/90"
        >
          {codecOptions.map((option) => {
            const selected = activeCodec === option;
            const spanFull = option === "auto" && codecOptions.length % 2 === 1;
            const label =
              option === "auto"
                ? t("remote.hud.codecAuto")
                : CODEC_LABELS[option];
            return (
              <button
                key={option}
                type="button"
                role="radio"
                aria-checked={selected}
                onClick={() => {
                  onCodecPreferenceChange(option);
                  setMoreOpen(false);
                }}
                className={`flex items-center justify-center gap-1 rounded-md px-2 py-1 text-[11px] font-medium transition-colors duration-150 focus-visible:outline-2 focus-visible:outline-offset-[-1px] focus-visible:outline-blue-400 ${
                  spanFull ? "col-span-2" : ""
                } ${
                  selected
                    ? "bg-blue-600/30 text-blue-100 ring-1 ring-blue-500/40"
                    : "text-slate-300 hover:bg-slate-800/80 hover:text-slate-100"
                }`}
              >
                <span>{label}</span>
                {selected && <Check className="h-3 w-3 shrink-0 text-blue-300" />}
              </button>
            );
          })}
        </div>
      </div>
    );

  const secureContext = probeInfo?.secureContext ?? Boolean(window.isSecureContext);
  const clipboardApiReady =
    secureContext &&
    typeof navigator !== "undefined" &&
    Boolean(navigator.clipboard?.writeText);
  const kbLockSupported =
    secureContext &&
    typeof navigator !== "undefined" &&
    Boolean((navigator as Navigator & { keyboard?: { lock?: unknown } }).keyboard?.lock);

  const handleGripPointerDown = (e: ReactPointerEvent<HTMLButtonElement>) => {
    e.preventDefault();
    e.currentTarget.setPointerCapture(e.pointerId);
    dragStateRef.current = { startX: e.clientX, baseOffset: hudOffsetX };
  };

  const handleGripPointerMove = (e: ReactPointerEvent<HTMLButtonElement>) => {
    const st = dragStateRef.current;
    if (!st) return;
    const maxShift = Math.max(80, Math.floor(window.innerWidth * 0.35));
    const next = Math.max(
      -maxShift,
      Math.min(maxShift, st.baseOffset + (e.clientX - st.startX)),
    );
    setHudOffsetX(next);
  };

  const handleGripPointerUp = (e: ReactPointerEvent<HTMLButtonElement>) => {
    if (dragStateRef.current) {
      dragStateRef.current = null;
      try {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId);
        }
      } catch {
        // Ignore
      }
    }
  };

  return (
    <>
      {/* Top hover reveal handle when HUD is hidden (narrow centered pill to avoid colliding with remote window titlebars) */}
      {stage === "ready" && !hudVisible && (
        <button
          type="button"
          onMouseEnter={onRevealHud}
          onClick={onRevealHud}
          aria-label={t("remote.hud.pinToolbar")}
          style={{ transform: `translateX(calc(-50% + ${hudOffsetX}px))` }}
          className="fixed top-0 left-1/2 z-40 flex h-5 w-28 cursor-pointer items-center justify-center rounded-b-lg border-x border-b border-slate-700/80 bg-slate-900/85 text-slate-400 shadow-lg backdrop-blur-md transition-[height,color] hover:h-6 hover:text-slate-100"
        >
          <ChevronDown className="h-3.5 w-3.5" />
        </button>
      )}

      {/* Floating Auto-Hiding Draggable Top HUD */}
      <header
        ref={headerRef}
        onMouseEnter={onHudMouseEnter}
        onMouseLeave={onHudMouseLeave}
        style={{
          transform: hudVisible
            ? `translateX(calc(-50% + ${hudOffsetX}px)) translateY(0)`
            : `translateX(calc(-50% + ${hudOffsetX}px)) translateY(-4rem)`,
        }}
        className={`fixed top-2.5 left-1/2 z-40 flex max-w-[98vw] flex-nowrap items-center gap-1 rounded-xl border border-slate-700/80 bg-slate-900/92 px-2 py-1 text-xs whitespace-nowrap shadow-2xl backdrop-blur-xl transition-[opacity,transform] duration-200 ${
          hudVisible ? "opacity-100" : "pointer-events-none opacity-0"
        }`}
      >
        {/* Drag Grip Handle (double-click to recenter) */}
        <button
          type="button"
          onPointerDown={handleGripPointerDown}
          onPointerMove={handleGripPointerMove}
          onPointerUp={handleGripPointerUp}
          onPointerCancel={handleGripPointerUp}
          onDoubleClick={() => setHudOffsetX(0)}
          title={t("remote.hud.dragHandle")}
          aria-label={t("remote.hud.dragHandle")}
          className="hidden shrink-0 cursor-grab rounded p-0.5 text-slate-500 hover:bg-slate-800 hover:text-slate-300 active:cursor-grabbing sm:inline-flex"
        >
          <GripVertical className="h-3.5 w-3.5" />
        </button>

        {/* Identity */}
        <div
          className="flex shrink-0 items-center gap-1.5 pr-1"
          title={`${displayName} (${formatRustDeskId(normalizedId)})`}
        >
          <span className={`h-2 w-2 shrink-0 rounded-full ${statusDotClass}`} />
          <span className="max-w-[95px] truncate font-semibold text-slate-100 sm:max-w-[120px]">
            {displayName}
          </span>
          {readOnly && (
            <span
              className="inline-flex items-center gap-1 rounded-md border border-amber-500/40 bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-200"
              title={t("remote.hud.readOnlyTip")}
            >
              <Eye className="h-3 w-3 shrink-0" />
              <span className="hidden sm:inline">
                {t("remote.hud.readOnlyBadge")}
              </span>
            </span>
          )}
          {countdownText !== null && (
            <span
              className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 font-mono text-[10px] font-medium tabular-nums ${
                (remainingSec ?? 0) <= 300
                  ? "border-rose-500/50 bg-rose-500/15 text-rose-200"
                  : "border-slate-700 bg-slate-800/80 text-slate-300"
              }`}
              title={t("remote.hud.shareExpiresTip")}
            >
              <Clock className="h-3 w-3 shrink-0" />
              <span>{countdownText}</span>
            </span>
          )}
        </div>

        {/* Clickable Transport + Telemetry Pill -> Diagnostics Popover */}
        {stage === "ready" && (
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => {
                setDiagOpen((v) => !v);
                setMoreOpen(false);
              }}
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
                        {(() => {
                          const map: Record<string, TranslationKey> = {
                            web_lan_direct: "dashboard.activeConns.reason.web_lan_direct",
                            web_lan_fallback: "dashboard.activeConns.reason.web_lan_fallback",
                            web_relay: "dashboard.activeConns.reason.web_relay",
                          };
                          return map[routeReason] ? t(map[routeReason]) : routeReason;
                        })()}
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
        )}

        {/* Pinch Zoom Reset Pill */}
        {stage === "ready" && zoomScale > 1.02 && (
          <button
            type="button"
            onClick={onResetZoom}
            className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-cyan-500/40 bg-cyan-500/15 px-2 py-1 font-mono text-[11px] font-medium text-cyan-200 hover:bg-cyan-500/25"
            title={t("remote.hud.zoomReset", {
              pct: Math.round(zoomScale * 100),
            })}
          >
            <ZoomIn className="h-3 w-3" />
            <span>{Math.round(zoomScale * 100)}%</span>
          </button>
        )}

        <div className="mx-0.5 h-3.5 w-px shrink-0 bg-slate-700/80" />

        {/* Multi-Monitor Switcher */}
        {stage === "ready" && displays.length > 1 && (
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={onToggleDisplayMenu}
              aria-label={t("remote.hud.display")}
              aria-expanded={displayMenuOpen}
              className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 transition hover:bg-slate-700"
              title={t("remote.hud.display")}
            >
              <Monitor className="h-3.5 w-3.5 text-blue-400" />
              <span>#{currentDisplay + 1}</span>
              <ChevronDown className="h-3 w-3 text-slate-400" />
            </button>
            {displayMenuOpen && (
              <div className="absolute top-full left-0 mt-1.5 w-60 rounded-xl border border-slate-700 bg-slate-900 p-1 shadow-2xl">
                {displays.map((d, idx) => {
                  const offline = d.online === false;
                  return (
                    <button
                      key={`${d.name}-${idx}`}
                      type="button"
                      disabled={offline}
                      onClick={() => onSwitchDisplay(idx)}
                      className={`flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs transition disabled:cursor-not-allowed disabled:opacity-45 ${
                        idx === currentDisplay
                          ? "bg-blue-600/25 text-blue-200"
                          : "text-slate-300 hover:bg-slate-800"
                      }`}
                    >
                      <span className="truncate">
                        {d.name ? `${d.name} · ` : ""}
                        {t("remote.hud.displayItem", {
                          index: idx + 1,
                          width: d.width,
                          height: d.height,
                        })}
                        {offline ? ` (${t("remote.hud.displayOffline")})` : ""}
                      </span>
                      {idx === currentDisplay && (
                        <Check className="h-3.5 w-3.5 shrink-0" />
                      )}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {/* Desktop-visible secondary controls (collapsed into More menu on < sm) */}
        <div className="hidden items-center gap-1 sm:flex">
          {/* Quality Preset Menu */}
          {stage === "ready" && (
            <div className="relative shrink-0">
              <button
                type="button"
                onClick={onToggleQualityMenu}
                aria-label={t("remote.hud.quality")}
                aria-expanded={qualityMenuOpen}
                className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 transition hover:bg-slate-700"
                title={t("remote.hud.quality")}
              >
                <Gauge className="h-3.5 w-3.5 text-cyan-400" />
                <span className="hidden lg:inline">
                  {quality === "low"
                    ? t("remote.hud.qualityLow")
                    : quality === "best"
                      ? t("remote.hud.qualityBest")
                      : t("remote.hud.qualityBalanced")}
                </span>
              </button>
              {qualityMenuOpen && (
                <div className="absolute top-full left-0 mt-1.5 w-48 rounded-xl border border-slate-700/90 bg-slate-900/95 p-1.5 shadow-2xl backdrop-blur-md">
                  <div className="px-1.5 pt-0.5 pb-1 text-[11px] font-medium text-slate-400">
                    {t("remote.hud.quality")}
                  </div>
                  <div
                    role="radiogroup"
                    aria-label={t("remote.hud.quality")}
                    className="space-y-0.5"
                  >
                    {(["low", "balanced", "best"] as const).map((q) => (
                      <button
                        key={q}
                        type="button"
                        role="radio"
                        aria-checked={quality === q}
                        onClick={() => onQualityChange(q)}
                        className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs transition-colors duration-150 ${
                          quality === q
                            ? "bg-blue-600/25 text-blue-200"
                            : "text-slate-300 hover:bg-slate-800"
                        }`}
                      >
                        <span>
                          {q === "low"
                            ? t("remote.hud.qualityLow")
                            : q === "best"
                              ? t("remote.hud.qualityBest")
                              : t("remote.hud.qualityBalanced")}
                        </span>
                        {quality === q && <Check className="h-3.5 w-3.5 text-blue-300" />}
                      </button>
                    ))}
                  </div>
                  {codecSelector}
                </div>
              )}
            </div>
          )}

          {/* Keyboard Mode Toggle */}
          {stage === "ready" && !readOnly && (
            <button
              type="button"
              onClick={onToggleKeyInputMode}
              aria-label={
                keyInputMode === "map"
                  ? t("remote.hud.keyModeMap")
                  : t("remote.hud.keyModeText")
              }
              className={`inline-flex shrink-0 items-center gap-1 rounded-lg border px-2 py-1 transition ${
                keyInputMode === "text"
                  ? "border-blue-500/50 bg-blue-600/25 text-blue-200"
                  : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
              }`}
              title={
                keyInputMode === "map"
                  ? t("remote.hud.keyModeMapTip")
                  : t("remote.hud.keyModeTextTip")
              }
            >
              <Keyboard className="h-3.5 w-3.5 text-emerald-400" />
              <span className="hidden lg:inline">
                {keyInputMode === "map"
                  ? t("remote.hud.keyModeMap")
                  : t("remote.hud.keyModeText")}
              </span>
            </button>
          )}

          {/* Scale Fit vs 1:1 */}
          {stage === "ready" && (
            <button
              type="button"
              onClick={onToggleScaleMode}
              aria-label={
                scaleMode === "fit"
                  ? t("remote.hud.scaleActual")
                  : t("remote.hud.scaleFit")
              }
              className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 transition hover:bg-slate-700"
              title={
                scaleMode === "fit"
                  ? t("remote.hud.scaleActual")
                  : t("remote.hud.scaleFit")
              }
            >
              <SlidersHorizontal className="h-3.5 w-3.5 text-slate-300" />
              <span className="hidden xl:inline">
                {scaleMode === "fit"
                  ? t("remote.hud.scaleFit")
                  : t("remote.hud.scaleActual")}
              </span>
            </button>
          )}

          {/* Shortcuts & Refresh Menu */}
          {stage === "ready" && readOnly && (
            <button
              type="button"
              onClick={onRefreshVideo}
              aria-label={t("remote.hud.refreshVideo")}
              className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-blue-300 transition hover:bg-slate-700"
              title={t("remote.hud.refreshVideo")}
            >
              <RefreshCw className="h-3.5 w-3.5" />
            </button>
          )}
          {stage === "ready" && !readOnly && (
            <div className="relative shrink-0">
              <button
                type="button"
                onClick={onToggleShortcutMenu}
                aria-label={t("remote.hud.shortcuts")}
                aria-expanded={shortcutMenuOpen}
                className={`inline-flex items-center gap-1 rounded-lg border px-2 py-1 transition ${
                  swapCmdCtrl
                    ? "border-amber-500/45 bg-amber-500/15 text-amber-200"
                    : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
                }`}
                title={t("remote.hud.shortcuts")}
              >
                <Command className="h-3.5 w-3.5 text-amber-400" />
                <span className="hidden xl:inline">
                  {t("remote.hud.shortcuts")}
                </span>
              </button>
              {shortcutMenuOpen && (
                <div className="absolute top-full right-0 mt-1.5 w-60 rounded-xl border border-slate-700 bg-slate-900 p-1 shadow-2xl">
                  {targetPlatform === "macos" ? (
                    <>
                      <button
                        type="button"
                        onClick={() => onSendShortcut("cmd_space")}
                        className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                      >
                        {t("remote.hud.shortcutSpotlight")}
                      </button>
                      <button
                        type="button"
                        onClick={() => onSendShortcut("cmd_tab")}
                        className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                      >
                        {t("remote.hud.shortcutCmdTab")}
                      </button>
                      <button
                        type="button"
                        onClick={() => onSendShortcut("cmd_opt_esc")}
                        className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                      >
                        {t("remote.hud.shortcutForceQuit")}
                      </button>
                    </>
                  ) : (
                    <>
                      {sasEnabled && (
                        <button
                          type="button"
                          onClick={() => onSendShortcut("ctrl_alt_del")}
                          className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                        >
                          {t("remote.hud.shortcutCtrlAltDel")}
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() => onSendShortcut("ctrl_shift_esc")}
                        className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                      >
                        {t("remote.hud.shortcutTaskMgr")}
                      </button>
                      <button
                        type="button"
                        onClick={() => onSendShortcut("win")}
                        className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                      >
                        {t("remote.hud.shortcutWin")}
                      </button>
                      <button
                        type="button"
                        onClick={() => onSendShortcut("alt_tab")}
                        className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                      >
                        {t("remote.hud.shortcutAltTab")}
                      </button>
                    </>
                  )}
                  <button
                    type="button"
                    onClick={() => onSendShortcut("lock_screen")}
                    className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                  >
                    {t("remote.hud.shortcutLock")}
                  </button>
                  <div className="my-1 h-px bg-slate-800" />
                  <button
                    type="button"
                    onClick={onToggleSwapCmdCtrl}
                    title={t("remote.hud.swapCmdCtrlTip")}
                    className="flex w-full items-center justify-between gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                  >
                    <span>{t("remote.hud.swapCmdCtrl")}</span>
                    {swapCmdCtrl && (
                      <Check className="h-3.5 w-3.5 text-emerald-400" />
                    )}
                  </button>
                  <button
                    type="button"
                    onClick={onRefreshVideo}
                    className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-blue-300 hover:bg-slate-800"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    <span>{t("remote.hud.refreshVideo")}</span>
                  </button>
                </div>
              )}
            </div>
          )}

          {/* Audio Passthrough Toggle (always visible; shows HTTPS tooltip when unsupported) */}
          {stage === "ready" && (
            <button
              type="button"
              disabled={!audioSupported}
              onClick={onToggleAudio}
              aria-label={
                !audioSupported
                  ? t("remote.hud.audioNeedsHttps")
                  : audioEnabled
                    ? t("remote.hud.audioMute")
                    : t("remote.hud.audioUnmute")
              }
              aria-pressed={audioEnabled}
              className={`shrink-0 rounded-lg border p-1.5 transition disabled:cursor-not-allowed disabled:opacity-40 ${
                audioEnabled
                  ? "border-emerald-500/50 bg-emerald-600/25 text-emerald-300"
                  : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
              }`}
              title={
                !audioSupported
                  ? t("remote.hud.audioNeedsHttps")
                  : audioEnabled
                    ? t("remote.hud.audioMute")
                    : t("remote.hud.audioUnmute")
              }
            >
              {audioEnabled ? (
                <Volume2 className="h-3.5 w-3.5" />
              ) : (
                <VolumeX className="h-3.5 w-3.5" />
              )}
            </button>
          )}
        </div>

        {/* File Manager Drawer Toggle */}
        {stage === "ready" && !readOnly && allowFileTransfer && (
          <button
            type="button"
            onClick={onToggleFiles}
            aria-label={t("remote.hud.files")}
            aria-pressed={filesOpen}
            className={`relative inline-flex shrink-0 items-center gap-1 rounded-lg border px-2 py-1 transition ${
              filesOpen
                ? "border-amber-500/50 bg-amber-500/20 text-amber-200"
                : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
            }`}
            title={t("remote.hud.files")}
          >
            <FolderOpen className="h-3.5 w-3.5 text-amber-400" />
            <span className="hidden 2xl:inline">{t("remote.hud.files")}</span>
            {hasActiveFileTransfer && (
              <span className="absolute -top-0.5 -right-0.5 h-2 w-2 animate-pulse rounded-full bg-blue-400" />
            )}
          </button>
        )}

        {/* Open Native Remote Terminal Tab */}
        {stage === "ready" && !readOnly && !isGuest && terminalSupported && onOpenTerminal && (
          <button
            type="button"
            onClick={onOpenTerminal}
            aria-label={t("remote.hud.openTerminal")}
            className="hidden shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-emerald-300 transition hover:bg-slate-700 hover:text-emerald-200 sm:inline-flex"
            title={t("remote.hud.openTerminal")}
          >
            <TerminalIcon className="h-3.5 w-3.5" />
          </button>
        )}

        {/* Privacy Mode Toggle */}
        {stage === "ready" && !readOnly && privacySupported && (
          <button
            type="button"
            onClick={onTogglePrivacyMode}
            aria-label={
              privacyModeOn
                ? t("remote.hud.privacyOff")
                : t("remote.hud.privacyOn")
            }
            aria-pressed={privacyModeOn}
            className={`hidden shrink-0 rounded-lg border p-1.5 transition sm:inline-flex ${
              privacyModeOn
                ? "border-violet-500/60 bg-violet-600/30 text-violet-200"
                : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
            }`}
            title={
              privacyModeOn
                ? t("remote.hud.privacyOff")
                : t("remote.hud.privacyOn")
            }
          >
            <EyeOff className="h-3.5 w-3.5" />
          </button>
        )}

        {/* Touchpad Mode Toggle */}
        {stage === "ready" && !readOnly && (
          <button
            type="button"
            onClick={onToggleTouchpadMode}
            aria-label={
              touchpadMode
                ? t("remote.hud.touchpadOff")
                : t("remote.hud.touchpadOn")
            }
            aria-pressed={touchpadMode}
            className={`shrink-0 rounded-lg border p-1.5 transition ${
              touchpadMode
                ? "border-cyan-500/50 bg-cyan-600/25 text-cyan-200"
                : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
            }`}
            title={
              touchpadMode
                ? t("remote.hud.touchpadOff")
                : t("remote.hud.touchpadOn")
            }
          >
            <Hand className="h-3.5 w-3.5" />
          </button>
        )}

        {/* Clipboard Drawer Toggle */}
        {stage === "ready" && !readOnly && (
          <button
            type="button"
            onClick={onToggleClipboard}
            aria-label={t("remote.hud.clipboard")}
            aria-pressed={clipboardOpen}
            className={`relative inline-flex shrink-0 items-center gap-1 rounded-lg border px-2 py-1 transition ${
              clipboardOpen
                ? "border-blue-500/50 bg-blue-600/25 text-blue-200"
                : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
            }`}
            title={t("remote.hud.clipboard")}
          >
            <ClipboardIcon className="h-3.5 w-3.5" />
            <span className="hidden 2xl:inline">
              {t("remote.hud.clipboard")}
            </span>
            {clipboardUnread && !clipboardOpen && (
              <span className="absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full bg-cyan-400" />
            )}
          </button>
        )}

        {/* Mobile < sm Overflow "More" Popover */}
        {stage === "ready" && (
          <div className="relative shrink-0 sm:hidden">
            <button
              type="button"
              onClick={() => {
                setMoreOpen((v) => !v);
                setDiagOpen(false);
              }}
              aria-expanded={moreOpen}
              aria-label={t("remote.hud.more")}
              className="rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-300 hover:bg-slate-700"
            >
              <MoreHorizontal className="h-3.5 w-3.5" />
            </button>
            {moreOpen && (
              <div className="absolute top-full right-0 mt-1.5 w-56 space-y-1 rounded-xl border border-slate-700 bg-slate-900 p-1.5 text-xs whitespace-normal shadow-2xl">
                {!readOnly && (
                  <button
                    type="button"
                    onClick={() => {
                      onToggleMobileBar();
                      setMoreOpen(false);
                    }}
                    className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-slate-200 hover:bg-slate-800"
                  >
                    <span className="inline-flex items-center gap-2">
                      <Keyboard className="h-3.5 w-3.5 text-blue-400" />
                      <span>{t("remote.hud.mobileBar")}</span>
                    </span>
                    {mobileBarOpen && (
                      <Check className="h-3.5 w-3.5 text-emerald-400" />
                    )}
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => {
                    onToggleScaleMode();
                    setMoreOpen(false);
                  }}
                  className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-slate-200 hover:bg-slate-800"
                >
                  <span>
                    {scaleMode === "fit"
                      ? t("remote.hud.scaleActual")
                      : t("remote.hud.scaleFit")}
                  </span>
                </button>
                <div className="px-0.5 pt-1">
                  <div className="px-1.5 pb-1 text-[11px] font-medium text-slate-400">
                    {t("remote.hud.quality")}
                  </div>
                  <div
                    role="radiogroup"
                    aria-label={t("remote.hud.quality")}
                    className="grid grid-cols-3 gap-0.5 rounded-lg bg-slate-950/70 p-0.5 ring-1 ring-slate-800/90"
                  >
                    {(["low", "balanced", "best"] as const).map((q) => (
                      <button
                        key={q}
                        type="button"
                        role="radio"
                        aria-checked={quality === q}
                        onClick={() => {
                          onQualityChange(q);
                          setMoreOpen(false);
                        }}
                        className={`rounded-md px-1.5 py-1 text-[11px] font-medium transition-colors duration-150 ${
                          quality === q
                            ? "bg-blue-600/30 text-blue-100 ring-1 ring-blue-500/40"
                            : "text-slate-300 hover:bg-slate-800/80 hover:text-slate-100"
                        }`}
                      >
                        {q === "low"
                          ? t("remote.hud.qualityLow")
                          : q === "best"
                            ? t("remote.hud.qualityBest")
                            : t("remote.hud.qualityBalanced")}
                      </button>
                    ))}
                  </div>
                  {codecSelector}
                </div>
                <button
                  type="button"
                  disabled={!audioSupported}
                  onClick={() => {
                    onToggleAudio();
                    setMoreOpen(false);
                  }}
                  className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-slate-200 hover:bg-slate-800 disabled:opacity-45"
                >
                  <span>
                    {audioEnabled
                      ? t("remote.hud.audioMute")
                      : t("remote.hud.audioUnmute")}
                  </span>
                </button>
                {!readOnly && privacySupported && (
                  <button
                    type="button"
                    onClick={() => {
                      onTogglePrivacyMode();
                      setMoreOpen(false);
                    }}
                    className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-slate-200 hover:bg-slate-800"
                  >
                    <span>
                      {privacyModeOn
                        ? t("remote.hud.privacyOff")
                        : t("remote.hud.privacyOn")}
                    </span>
                  </button>
                )}
                <button
                  type="button"
                  onClick={() => {
                    onRefreshVideo();
                    setMoreOpen(false);
                  }}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-blue-300 hover:bg-slate-800"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  <span>{t("remote.hud.refreshVideo")}</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    onToggleHudPinned();
                    setMoreOpen(false);
                  }}
                  className="flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-slate-200 hover:bg-slate-800"
                >
                  <span>
                    {hudPinned
                      ? t("remote.hud.unpinToolbar")
                      : t("remote.hud.pinToolbar")}
                  </span>
                </button>
              </div>
            )}
          </div>
        )}

        {/* Fullscreen Toggle */}
        <button
          type="button"
          onClick={onToggleFullscreen}
          aria-label={
            isFullscreen
              ? t("remote.hud.exitFullscreen")
              : t("remote.hud.fullscreen")
          }
          className="hidden shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-300 transition hover:bg-slate-700 hover:text-slate-100 sm:inline-flex"
          title={
            isFullscreen
              ? t("remote.hud.exitFullscreen")
              : t("remote.hud.fullscreen")
          }
        >
          {isFullscreen ? (
            <Minimize2 className="h-3.5 w-3.5" />
          ) : (
            <Maximize2 className="h-3.5 w-3.5" />
          )}
        </button>

        {/* Pin HUD Toggle */}
        {stage === "ready" && (
          <button
            type="button"
            onClick={onToggleHudPinned}
            aria-label={
              hudPinned
                ? t("remote.hud.unpinToolbar")
                : t("remote.hud.pinToolbar")
            }
            aria-pressed={hudPinned}
            className={`hidden shrink-0 rounded-lg border p-1.5 transition sm:inline-flex ${
              hudPinned
                ? "border-blue-500/50 bg-blue-600/25 text-blue-200"
                : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
            }`}
            title={
              hudPinned
                ? t("remote.hud.unpinToolbar")
                : t("remote.hud.pinToolbar")
            }
          >
            {hudPinned ? (
              <Pin className="h-3.5 w-3.5" />
            ) : (
              <PinOff className="h-3.5 w-3.5" />
            )}
          </button>
        )}

        {/* Disconnect / Back */}
        {stage === "ready" || stage === "auth_waiting_accept" ? (
          <button
            type="button"
            onClick={onDisconnect}
            aria-label={t("remote.page.disconnect")}
            className="inline-flex shrink-0 items-center gap-1 rounded-lg bg-rose-600/90 px-2 py-1 font-medium text-white transition hover:bg-rose-500"
            title={t("remote.page.disconnect")}
          >
            <PowerOff className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">
              {t("remote.page.disconnect")}
            </span>
          </button>
        ) : (
          <button
            type="button"
            onClick={onExitToConsole}
            className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2 py-1 font-medium text-slate-200 transition hover:bg-slate-700"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            <span>
              {isGuest
                ? t("remote.share.backToShare")
                : t("remote.page.backConsole")}
            </span>
          </button>
        )}
      </header>
    </>
  );
}
