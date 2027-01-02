import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import {
  ArrowLeft, ChevronDown, Clipboard as ClipboardIcon, Clock, Eye, EyeOff, FolderOpen,
  GripVertical, Hand, Keyboard, Maximize2, Minimize2, Pin, PinOff, PowerOff, SlidersHorizontal,
  Terminal as TerminalIcon, Volume2, VolumeX, ZoomIn,
} from "lucide-react";
import type { RemoteDisplayInfo, RemoteQuality } from "../../api/remote";
import { useI18n } from "../../i18n";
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
import { RemoteDiagnostics } from "./RemoteDiagnostics";
import { DisplayMenu, QualityMenu, ShortcutMenu } from "./RemoteHudMenus";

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

export interface RemoteHudProps {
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
  diagMenuOpen: boolean;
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
  onToggleDiagMenu: () => void;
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

export function RemoteHud(props: RemoteHudProps) {
  const {
    stage, displayName, normalizedId, scaleMode, keyInputMode, isFullscreen, hudPinned, hudVisible,
    clipboardOpen, clipboardUnread, filesOpen, hasActiveFileTransfer, audioSupported, audioEnabled,
    privacySupported, privacyModeOn, terminalSupported, touchpadMode, zoomScale, readOnly,
    allowFileTransfer = true, expiresAt, isGuest, onRevealHud, onHudMouseEnter, onHudMouseLeave,
    onToggleKeyInputMode, onToggleScaleMode, onToggleAudio, onToggleFiles, onTogglePrivacyMode,
    onOpenTerminal, onToggleTouchpadMode, onResetZoom, onToggleClipboard, onToggleFullscreen,
    onToggleHudPinned, onDisconnect, onExitToConsole,
  } = props;
  const { t } = useI18n();
  const [nowSec, setNowSec] = useState(() => Math.floor(Date.now() / 1000));
  const [hudOffsetX, setHudOffsetX] = useState(0);
  const dragStateRef = useRef<{ startX: number; baseOffset: number } | null>(
    null,
  );

  useEffect(() => {
    if (!isGuest || !expiresAt) return;
    setNowSec(Math.floor(Date.now() / 1000));
    const id = window.setInterval(() => {
      setNowSec(Math.floor(Date.now() / 1000));
    }, 1000);
    return () => window.clearInterval(id);
  }, [isGuest, expiresAt]);

  const remainingSec = isGuest && expiresAt ? Math.max(0, expiresAt - nowSec) : null;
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
        inert={!hudVisible}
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
          className="inline-flex shrink-0 cursor-grab rounded p-0.5 text-slate-500 hover:bg-slate-800 hover:text-slate-300 active:cursor-grabbing"
        >
          <GripVertical className="h-3.5 w-3.5" />
        </button>

        {/* Identity */}
        <div
          className="flex shrink-0 items-center gap-1.5 pr-1"
          title={`${displayName} (${formatRustDeskId(normalizedId)})`}
        >
          <span className={`h-2 w-2 shrink-0 rounded-full ${statusDotClass}`} />
          <span className="max-w-[120px] truncate font-semibold text-slate-100">
            {displayName}
          </span>
          {readOnly && (
            <span
              className="inline-flex items-center gap-1 rounded-md border border-amber-500/40 bg-amber-500/15 px-1.5 py-0.5 text-[10px] font-semibold text-amber-200"
              title={t("remote.hud.readOnlyTip")}
            >
              <Eye className="h-3 w-3 shrink-0" />
              <span>{t("remote.hud.readOnlyBadge")}</span>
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

        {stage === "ready" && <RemoteDiagnostics {...props} />}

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

        {stage === "ready" && <DisplayMenu {...props} />}
        {stage === "ready" && <QualityMenu {...props} />}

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

        {stage === "ready" && <ShortcutMenu {...props} />}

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
            className="inline-flex shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-emerald-300 transition hover:bg-slate-700 hover:text-emerald-200"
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
            className={`inline-flex shrink-0 rounded-lg border p-1.5 transition ${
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

        {/* Fullscreen Toggle */}
        <button
          type="button"
          onClick={onToggleFullscreen}
          aria-label={
            isFullscreen
              ? t("remote.hud.exitFullscreen")
              : t("remote.hud.fullscreen")
          }
          className="inline-flex shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-300 transition hover:bg-slate-700 hover:text-slate-100"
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
            className={`inline-flex shrink-0 rounded-lg border p-1.5 transition ${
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
            <span>{t("remote.page.disconnect")}</span>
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
