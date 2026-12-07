import { useEffect, useState } from "react";
import {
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
  Hand,
  Keyboard,
  Maximize2,
  Minimize2,
  Monitor,
  Pin,
  PinOff,
  PowerOff,
  RefreshCw,
  SlidersHorizontal,
  Volume2,
  VolumeX,
  Wifi,
} from "lucide-react";
import type { RemoteDisplayInfo, RemoteQuality } from "../../api/remote";
import { useI18n } from "../../i18n";
import type { DecodedVideoStats, DecoderMode } from "../../remote/decoder";
import type { KeyboardInputMode, RemoteShortcutId } from "../../remote/input";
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

interface RemoteHudProps {
  stage: RemoteSessionStage;
  displayName: string;
  normalizedId: string;
  transport: "direct" | "relay" | null;
  decoderMode: DecoderMode;
  stats: DecodedVideoStats;
  rttMs: number | null;
  displays: RemoteDisplayInfo[];
  currentDisplay: number;
  quality: RemoteQuality;
  scaleMode: RemoteScaleMode;
  keyInputMode: KeyboardInputMode;
  isFullscreen: boolean;
  hudPinned: boolean;
  hudVisible: boolean;
  shortcutMenuOpen: boolean;
  qualityMenuOpen: boolean;
  displayMenuOpen: boolean;
  clipboardOpen: boolean;
  filesOpen: boolean;
  hasActiveFileTransfer: boolean;
  audioSupported: boolean;
  audioEnabled: boolean;
  privacySupported: boolean;
  privacyModeOn: boolean;
  touchpadMode: boolean;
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
  onToggleKeyInputMode: () => void;
  onToggleScaleMode: () => void;
  onToggleShortcutMenu: () => void;
  onSendShortcut: (id: RemoteShortcutId) => void;
  onRefreshVideo: () => void;
  onToggleAudio: () => void;
  onToggleFiles: () => void;
  onTogglePrivacyMode: () => void;
  onToggleTouchpadMode: () => void;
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
  decoderMode,
  stats,
  rttMs,
  displays,
  currentDisplay,
  quality,
  scaleMode,
  keyInputMode,
  isFullscreen,
  hudPinned,
  hudVisible,
  shortcutMenuOpen,
  qualityMenuOpen,
  displayMenuOpen,
  clipboardOpen,
  filesOpen,
  hasActiveFileTransfer,
  audioSupported,
  audioEnabled,
  privacySupported,
  privacyModeOn,
  touchpadMode,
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
  onToggleKeyInputMode,
  onToggleScaleMode,
  onToggleShortcutMenu,
  onSendShortcut,
  onRefreshVideo,
  onToggleAudio,
  onToggleFiles,
  onTogglePrivacyMode,
  onToggleTouchpadMode,
  onToggleClipboard,
  onToggleFullscreen,
  onToggleHudPinned,
  onDisconnect,
  onExitToConsole,
}: RemoteHudProps) {
  const { t } = useI18n();
  const [nowSec, setNowSec] = useState(() => Math.floor(Date.now() / 1000));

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

  return (
    <>
      {/* Top hover reveal strip when HUD is hidden */}
      {stage === "ready" && !hudVisible && (
        <button
          type="button"
          onMouseEnter={onRevealHud}
          onClick={onRevealHud}
          aria-label={t("remote.hud.pinToolbar")}
          className="fixed top-0 left-1/2 z-40 flex h-5 w-40 -translate-x-1/2 cursor-pointer items-center justify-center rounded-b-lg border-x border-b border-slate-700/80 bg-slate-900/85 text-slate-400 shadow-lg backdrop-blur-md transition hover:h-6 hover:text-slate-100"
        >
          <ChevronDown className="h-3.5 w-3.5" />
        </button>
      )}

      {/* Floating Auto-Hiding Single-Line Top HUD */}
      <header
        onMouseEnter={onHudMouseEnter}
        onMouseLeave={onHudMouseLeave}
        className={`fixed top-2.5 left-1/2 z-40 flex max-w-[98vw] -translate-x-1/2 flex-nowrap items-center gap-1 rounded-xl border border-slate-700/80 bg-slate-900/92 px-2.5 py-1 text-xs whitespace-nowrap shadow-2xl backdrop-blur-xl transition-all duration-200 ${
          hudVisible
            ? "translate-y-0 opacity-100"
            : "pointer-events-none -translate-y-16 opacity-0"
        }`}
      >
        {/* Identity */}
        <div
          className="flex shrink-0 items-center gap-1.5 pr-1"
          title={`${displayName} (${formatRustDeskId(normalizedId)})`}
        >
          <span className="h-2 w-2 shrink-0 rounded-full bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.8)]" />
          <span className="max-w-[110px] truncate font-semibold text-slate-100">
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
              className={`inline-flex items-center gap-1 rounded-md border px-1.5 py-0.5 font-mono text-[10px] font-medium ${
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

        {/* Compact Transport + Telemetry Pill */}
        {stage === "ready" && (
          <div
            className="hidden shrink-0 items-center gap-1.5 rounded-lg border border-slate-700/70 bg-slate-800/75 px-2 py-0.5 font-mono text-[11px] text-slate-300 md:flex"
            title={`${
              transport === "direct"
                ? t("remote.hud.transportDirect")
                : t("remote.hud.transportRelay")
            } · ${
              decoderMode === "webcodecs"
                ? t("remote.hud.decoderWebCodecs")
                : t("remote.hud.decoderMse")
            }`}
          >
            {transport && (
              <Wifi
                className={`h-3 w-3 shrink-0 ${
                  transport === "direct" ? "text-emerald-400" : "text-cyan-400"
                }`}
              />
            )}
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
          </div>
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
              <div className="absolute top-full left-0 mt-1.5 w-52 rounded-xl border border-slate-700 bg-slate-900 p-1 shadow-2xl">
                {displays.map((d, idx) => (
                  <button
                    key={`${d.name}-${idx}`}
                    type="button"
                    onClick={() => onSwitchDisplay(idx)}
                    className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs transition ${
                      idx === currentDisplay
                        ? "bg-blue-600/25 text-blue-200"
                        : "text-slate-300 hover:bg-slate-800"
                    }`}
                  >
                    <span className="truncate">
                      {t("remote.hud.displayItem", {
                        index: idx + 1,
                        width: d.width,
                        height: d.height,
                      })}
                    </span>
                    {idx === currentDisplay && <Check className="h-3.5 w-3.5 shrink-0" />}
                  </button>
                ))}
              </div>
            )}
          </div>
        )}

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
              <div className="absolute top-full left-0 mt-1.5 w-36 rounded-xl border border-slate-700 bg-slate-900 p-1 shadow-2xl">
                {(["low", "balanced", "best"] as const).map((q) => (
                  <button
                    key={q}
                    type="button"
                    onClick={() => onQualityChange(q)}
                    className={`flex w-full items-center justify-between rounded-lg px-2.5 py-1.5 text-left text-xs transition ${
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
                    {quality === q && <Check className="h-3.5 w-3.5" />}
                  </button>
                ))}
              </div>
            )}
          </div>
        )}

        {/* Keyboard Mode Toggle: Physical Keys (Map) vs Local IME (Text) */}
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

        {/* Shortcuts & Refresh Menu (read-only shows standalone Refresh button) */}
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
              className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 transition hover:bg-slate-700"
              title={t("remote.hud.shortcuts")}
            >
              <Command className="h-3.5 w-3.5 text-amber-400" />
              <span className="hidden xl:inline">{t("remote.hud.shortcuts")}</span>
            </button>
            {shortcutMenuOpen && (
              <div className="absolute top-full right-0 mt-1.5 w-56 rounded-xl border border-slate-700 bg-slate-900 p-1 shadow-2xl">
                <button
                  type="button"
                  onClick={() => onSendShortcut("ctrl_alt_del")}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                >
                  {t("remote.hud.shortcutCtrlAltDel")}
                </button>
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

        {/* Audio Passthrough Toggle (muted by default, 1-click on-demand) */}
        {stage === "ready" && audioSupported && (
          <button
            type="button"
            onClick={onToggleAudio}
            aria-label={audioEnabled ? t("remote.hud.audioMute") : t("remote.hud.audioUnmute")}
            aria-pressed={audioEnabled}
            className={`shrink-0 rounded-lg border p-1.5 transition ${
              audioEnabled
                ? "border-emerald-500/50 bg-emerald-600/25 text-emerald-300"
                : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
            }`}
            title={audioEnabled ? t("remote.hud.audioMute") : t("remote.hud.audioUnmute")}
          >
            {audioEnabled ? <Volume2 className="h-3.5 w-3.5" /> : <VolumeX className="h-3.5 w-3.5" />}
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

        {/* Privacy Mode Toggle (shown when peer supports privacy screen) */}
        {stage === "ready" && !readOnly && privacySupported && (
          <button
            type="button"
            onClick={onTogglePrivacyMode}
            aria-label={privacyModeOn ? t("remote.hud.privacyOff") : t("remote.hud.privacyOn")}
            aria-pressed={privacyModeOn}
            className={`shrink-0 rounded-lg border p-1.5 transition ${
              privacyModeOn
                ? "border-violet-500/60 bg-violet-600/30 text-violet-200"
                : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
            }`}
            title={privacyModeOn ? t("remote.hud.privacyOff") : t("remote.hud.privacyOn")}
          >
            <EyeOff className="h-3.5 w-3.5" />
          </button>
        )}

        {/* Touchpad / Mobile Control Bar Toggle */}
        {stage === "ready" && !readOnly && (
          <button
            type="button"
            onClick={onToggleTouchpadMode}
            aria-label={touchpadMode ? t("remote.hud.touchpadOff") : t("remote.hud.touchpadOn")}
            aria-pressed={touchpadMode}
            className={`shrink-0 rounded-lg border p-1.5 transition ${
              touchpadMode
                ? "border-cyan-500/50 bg-cyan-600/25 text-cyan-200"
                : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
            }`}
            title={touchpadMode ? t("remote.hud.touchpadOff") : t("remote.hud.touchpadOn")}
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
            className={`inline-flex shrink-0 items-center gap-1 rounded-lg border px-2 py-1 transition ${
              clipboardOpen
                ? "border-blue-500/50 bg-blue-600/25 text-blue-200"
                : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
            }`}
            title={t("remote.hud.clipboard")}
          >
            <ClipboardIcon className="h-3.5 w-3.5" />
            <span className="hidden 2xl:inline">{t("remote.hud.clipboard")}</span>
          </button>
        )}

        {/* Fullscreen Toggle */}
        <button
          type="button"
          onClick={onToggleFullscreen}
          aria-label={isFullscreen ? t("remote.hud.exitFullscreen") : t("remote.hud.fullscreen")}
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-300 transition hover:bg-slate-700 hover:text-slate-100"
          title={isFullscreen ? t("remote.hud.exitFullscreen") : t("remote.hud.fullscreen")}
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
            aria-label={hudPinned ? t("remote.hud.unpinToolbar") : t("remote.hud.pinToolbar")}
            aria-pressed={hudPinned}
            className={`shrink-0 rounded-lg border p-1.5 transition ${
              hudPinned
                ? "border-blue-500/50 bg-blue-600/25 text-blue-200"
                : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700 hover:text-slate-100"
            }`}
            title={hudPinned ? t("remote.hud.unpinToolbar") : t("remote.hud.pinToolbar")}
          >
            {hudPinned ? <Pin className="h-3.5 w-3.5" /> : <PinOff className="h-3.5 w-3.5" />}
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
            <span className="hidden sm:inline">{t("remote.page.disconnect")}</span>
          </button>
        ) : (
          <button
            type="button"
            onClick={onExitToConsole}
            className="inline-flex shrink-0 items-center gap-1 rounded-lg border border-slate-700 bg-slate-800 px-2 py-1 font-medium text-slate-200 transition hover:bg-slate-700"
          >
            <ArrowLeft className="h-3.5 w-3.5" />
            <span>{isGuest ? t("remote.share.backToShare") : t("remote.page.backConsole")}</span>
          </button>
        )}
      </header>
    </>
  );
}
