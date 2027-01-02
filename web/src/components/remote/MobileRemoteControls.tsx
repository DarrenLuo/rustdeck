import {
  useEffect, useLayoutEffect, useRef, useState,
  type PointerEvent, type ReactNode,
} from "react";
import {
  ArrowLeft, ChevronsUpDown, ChevronDown, Clipboard, EyeOff, FolderOpen, Keyboard,
  Maximize2, Minimize2, Monitor, MousePointer2, Power, RefreshCw, RotateCcw,
  SlidersHorizontal, Terminal, Touchpad, Volume2, VolumeX, X,
} from "lucide-react";
import { useI18n } from "../../i18n";
import type { RemoteShortcutId } from "../../remote/input";
import type { useRemoteInput } from "../../remote/useRemoteInput";
import { clamp, type Point } from "../../remote/viewport";
import { popOverlay, pushOverlay } from "../overlayManager";
import { CODEC_LABELS, CODEC_ORDER, routeLabels } from "./remoteControlLabels";
import type { RemoteHudProps } from "./RemoteHud";

function viewportMode() {
  return {
    isMobileViewport: window.matchMedia("(pointer: coarse), (width < 640px)").matches,
    portrait: window.innerHeight > window.innerWidth,
  };
}

export function useMobileViewport() {
  const [mode, setMode] = useState(viewportMode);
  useEffect(() => {
    const pointer = window.matchMedia("(pointer: coarse)");
    const update = () => setMode(viewportMode());
    window.addEventListener("resize", update);
    pointer.addEventListener("change", update);
    return () => {
      window.removeEventListener("resize", update);
      pointer.removeEventListener("change", update);
    };
  }, []);
  return mode;
}

interface ControlsProps {
  hud: RemoteHudProps;
  portrait: boolean;
  dockVisible: boolean;
  deckVisible: boolean;
  toggleDeck: () => void;
  input: Pick<ReturnType<typeof useRemoteInput>, "pointerHandlers" | "cancelGesture" | "click" | "scroll" | "dragLocked">;
}

function FloatingPill({
  hud, open, bottomInset,
}: {
  hud: RemoteHudProps; open: () => void; bottomInset: number;
}) {
  const { t } = useI18n();
  const [position, setPosition] = useState({ x: 0, y: 0.92 });
  const drag = useRef<{ start: Point; offset: Point; width: number; height: number } | null>(null);
  const moved = useRef(false);

  function start(e: PointerEvent<HTMLButtonElement>) {
    if (!e.isPrimary) return;
    const button = e.currentTarget;
    const frame = button.parentElement!.getBoundingClientRect();
    const box = button.getBoundingClientRect();
    moved.current = false;
    drag.current = {
      start: { x: e.clientX, y: e.clientY },
      offset: { x: e.clientX - box.left + frame.left, y: e.clientY - box.top + frame.top },
      width: frame.width - box.width, height: frame.height - box.height,
    };
    button.setPointerCapture(e.pointerId);
  }

  function move(e: PointerEvent<HTMLButtonElement>) {
    const d = drag.current;
    if (!d || !e.isPrimary || d.width <= 0 || d.height <= 0) return;
    if (!moved.current && Math.hypot(e.clientX - d.start.x, e.clientY - d.start.y) < 6) return;
    moved.current = true;
    setPosition({
      x: clamp((e.clientX - d.offset.x) / d.width, 0, 1),
      y: clamp((e.clientY - d.offset.y) / d.height, 0, 1),
    });
  }

  function snap() {
    drag.current = null;
    setPosition(({ x, y }) => ({ x: Math.round(x), y }));
  }

  // Fractions of the available travel keep both edges safe through rotation,
  // touchpad resizing, and when the zoom badge changes the width of the button.
  const x = position.x * 100;
  const y = position.y * 100;
  const attention = hud.clipboardUnread || hud.hasActiveFileTransfer;
  return (
    <div
      data-remote-controls
      style={{
        bottom: bottomInset > 0
          ? `${bottomInset + 10}px`
          : "calc(env(safe-area-inset-bottom) + 10px)",
      }}
      className="force-dark pointer-events-none fixed z-40 top-[calc(env(safe-area-inset-top)+10px)] right-[calc(env(safe-area-inset-right)+10px)] left-[calc(env(safe-area-inset-left)+10px)]"
    >
      <button
        type="button"
        aria-label={t("remote.mobile.controls")}
        aria-haspopup="dialog"
        onPointerDown={start}
        onPointerMove={move}
        onPointerUp={snap}
        onPointerCancel={snap}
        onClick={(e) => { if (!moved.current || e.detail === 0) open(); }}
        onContextMenu={(e) => e.preventDefault()}
        style={{ left: `${x}%`, top: `${y}%`, transform: `translate(-${x}%, -${y}%)` }}
        className={`pointer-events-auto absolute flex min-h-11 min-w-11 touch-none items-center justify-center gap-1.5 rounded-full border border-white/15 bg-[#12151c]/90 px-3 text-xs font-medium text-zinc-100 shadow-[0_10px_28px_rgba(0,0,0,0.65),inset_0_1px_0_rgba(255,255,255,0.08)] backdrop-blur-xl ${drag.current ? "transition-none" : "transition-[left,transform,background-color] duration-200"}`}
      >
        <span className={`size-2 rounded-full ${attention ? "bg-amber-400 shadow-[0_0_8px_rgba(251,191,36,0.85)]" : "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.75)]"}`} />
        <SlidersHorizontal className="size-4 text-zinc-200" aria-hidden="true" />
        {hud.zoomScale > 1.02 && (
          <span className="font-mono text-[11px] tabular-nums text-teal-300">{Math.round(hud.zoomScale * 100)}%</span>
        )}
      </button>
    </div>
  );
}

const padPrimaryBtn =
  "inline-flex min-h-11 items-center justify-center gap-1.5 rounded-xl border border-white/10 bg-[#181c24] px-3 py-1.5 text-[13px] font-medium text-zinc-100 shadow-[inset_0_1px_0_rgba(255,255,255,0.06)] active:bg-[#232936] disabled:opacity-40";
const padUtilBtn =
  "inline-flex min-h-11 min-w-11 items-center justify-center rounded-xl border border-white/8 bg-[#12151c] px-2 text-zinc-300 active:bg-[#1f2430] disabled:opacity-40 aria-pressed:border-orange-500/60 aria-pressed:bg-orange-600/20 aria-pressed:text-orange-200";
const segmentItem =
  "inline-flex min-h-11 flex-1 items-center justify-center gap-1.5 rounded-[10px] px-2.5 text-[13px] font-medium text-zinc-300 transition-[background-color,color,box-shadow] duration-150 active:bg-white/5 disabled:opacity-40 aria-pressed:bg-orange-600 aria-pressed:text-white aria-pressed:shadow-[0_1px_6px_rgba(234,88,12,0.45),inset_0_1px_0_rgba(255,255,255,0.2)]";
const toolTile =
  "inline-flex min-h-11 flex-col items-center justify-center gap-1 rounded-xl border border-white/8 bg-[#181c24] px-2 py-2 text-[12px] font-medium leading-tight text-zinc-200 active:bg-[#232936] disabled:opacity-40 aria-pressed:border-orange-500/60 aria-pressed:bg-orange-600/20 aria-pressed:text-orange-200";
const keycapBtn =
  "inline-flex min-h-11 items-center justify-center rounded-xl border border-white/10 bg-[#181c24] px-2.5 py-1.5 font-mono text-[12px] font-medium text-zinc-100 shadow-[inset_0_-1px_0_rgba(0,0,0,0.45),inset_0_1px_0_rgba(255,255,255,0.06)] active:bg-[#252b38] disabled:opacity-40";

function defaultPadHeight() {
  return clamp(Math.round(window.innerHeight * 0.22), 128, 176);
}

function TouchpadDeck({
  hud, deckVisible, toggleDeck, input, inert, onHeightChange,
}: ControlsProps & { inert: boolean; onHeightChange: (height: number) => void }) {
  const { t } = useI18n();
  const dockRef = useRef<HTMLElement>(null);
  const lastY = useRef(0);
  const [padHeight, setPadHeight] = useState(defaultPadHeight);
  const resizeDrag = useRef<{ startY: number; startHeight: number } | null>(null);
  const zoomed = hud.zoomScale > 1.02;
  // Rotation or collapsing can remove a pad that still owns pointer capture.
  useLayoutEffect(() => input.cancelGesture, [input.cancelGesture, deckVisible]);

  useLayoutEffect(() => {
    const el = dockRef.current;
    if (!el) return;
    const report = () => onHeightChange(Math.ceil(el.getBoundingClientRect().height));
    report();
    const observer = new ResizeObserver(report);
    observer.observe(el);
    return () => {
      observer.disconnect();
      onHeightChange(0);
    };
  }, [onHeightChange]);

  function startResize(e: PointerEvent<HTMLDivElement>) {
    if (!e.isPrimary) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    resizeDrag.current = { startY: e.clientY, startHeight: padHeight };
  }

  function moveResize(e: PointerEvent<HTMLDivElement>) {
    const d = resizeDrag.current;
    if (!d || !e.isPrimary) return;
    const maxHeight = Math.max(200, Math.round(window.innerHeight * 0.42));
    setPadHeight(clamp(Math.round(d.startHeight + (d.startY - e.clientY)), 110, maxHeight));
  }

  function endResize() {
    resizeDrag.current = null;
  }

  return (
    <section
      ref={dockRef}
      data-remote-controls
      inert={inert}
      aria-label={t("remote.mobile.touchpad")}
      className="force-dark relative z-30 flex flex-none flex-col gap-2 border-t border-white/10 bg-[#090b0f]/98 px-2.5 pt-2 pb-[calc(env(safe-area-inset-bottom)+8px)] text-xs text-zinc-100"
    >
      {deckVisible && (
        <>
          <div
            aria-hidden="true"
            onPointerDown={startResize}
            onPointerMove={moveResize}
            onPointerUp={endResize}
            onPointerCancel={endResize}
            className="mx-auto -mt-1 flex h-4 w-20 cursor-ns-resize touch-none items-center justify-center"
          >
            <span className="h-1 w-9 rounded-full bg-white/25" />
          </div>
          <div className="flex gap-2" style={{ height: `${padHeight}px` }}>
            <div
              {...input.pointerHandlers}
              data-touchpad
              role="group"
              aria-label={t("remote.mobile.pad")}
              onContextMenu={(e) => e.preventDefault()}
              className={`remote-trackpad-surface flex flex-1 touch-none flex-col items-center justify-center gap-1.5 rounded-2xl border transition-[border-color,background-color] duration-150 ${
                input.dragLocked
                  ? "border-amber-400/60 bg-amber-500/8 text-amber-200"
                  : "border-white/10 bg-[#11141c] text-zinc-400 shadow-[inset_0_1px_0_rgba(255,255,255,0.04)]"
              }`}
            >
              <Touchpad className={`size-5 ${input.dragLocked ? "text-amber-300" : "text-zinc-500"}`} aria-hidden="true" />
              <span className="text-[12px] tracking-wide">{t("remote.mobile.padHint")}</span>
            </div>
            <div
              role="group"
              aria-label={t("remote.mobile.scroll")}
              className="flex w-12 touch-none flex-col items-center justify-center gap-1.5 rounded-2xl border border-white/10 bg-[#11141c] text-[11px] font-medium text-zinc-400 shadow-[inset_0_1px_0_rgba(255,255,255,0.04)] active:border-white/20 active:bg-[#191e29] active:text-zinc-200"
              onPointerDown={(e) => {
                if (!e.isPrimary) return;
                try {
                  e.currentTarget.setPointerCapture(e.pointerId);
                } catch {
                  // The pointer left the document before capture.
                  return;
                }
                lastY.current = e.clientY;
              }}
              onPointerMove={(e) => {
                if (!e.isPrimary || !e.currentTarget.hasPointerCapture(e.pointerId)) return;
                input.scroll(lastY.current - e.clientY);
                lastY.current = e.clientY;
              }}
            >
              <span aria-hidden="true" className="h-3.5 w-1 rounded-full bg-white/15" />
              <ChevronsUpDown className="size-4 text-zinc-400" aria-hidden="true" />
              <span>{t("remote.mobile.scroll")}</span>
              <span aria-hidden="true" className="h-3.5 w-1 rounded-full bg-white/15" />
            </div>
          </div>
        </>
      )}
      <div className="grid touch-none grid-cols-[1fr_1fr_auto_auto_auto] gap-1.5">
        <button type="button" className={padPrimaryBtn} onClick={() => input.click(0)}>
          {t("remote.mobile.left")}
        </button>
        <button type="button" className={padPrimaryBtn} onClick={() => input.click(2)}>
          {t("remote.mobile.right")}
        </button>
        <button
          type="button"
          className={padUtilBtn}
          aria-pressed={hud.mobileBarOpen}
          onClick={hud.onToggleMobileBar}
          aria-label={t("remote.mobile.keyboard")}
        >
          <Keyboard className="size-5" aria-hidden="true" />
        </button>
        <button
          type="button"
          className={`${padUtilBtn} ${zoomed ? "border-teal-400/50 bg-teal-500/15 text-teal-200" : ""}`}
          onClick={hud.onResetZoom}
          aria-label={t("remote.mobile.reset")}
        >
          <RotateCcw className="size-4" aria-hidden="true" />
        </button>
        <button
          type="button"
          className={padUtilBtn}
          aria-pressed={deckVisible}
          onClick={toggleDeck}
          aria-label={t(deckVisible ? "remote.mobile.collapse" : "remote.mobile.deck")}
        >
          {deckVisible
            ? <ChevronDown className="size-5" aria-hidden="true" />
            : <Touchpad className="size-4" aria-hidden="true" />}
        </button>
      </div>
    </section>
  );
}

function SheetSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <fieldset className="min-w-0 space-y-2 border-t border-white/8 pt-3">
      <legend className="px-0.5 text-[12px] font-medium text-zinc-400">{title}</legend>
      {children}
    </fieldset>
  );
}

function Diagnostics({ hud }: { hud: RemoteHudProps }) {
  const { t } = useI18n();
  const { routeReason, stats, rttMs, displays, currentDisplay } = hud;
  const display = displays[currentDisplay];
  const rows = [
    [t("remote.hud.diagTransport"), t(hud.transport === "direct" ? "remote.hud.transportDirect" : "remote.hud.transportRelay")],
    [t("remote.hud.diagRouteReason"), routeReason && routeLabels[routeReason] ? t(routeLabels[routeReason]) : routeReason],
    ["FPS / RTT", `${stats.fps} fps · ${rttMs === null ? "—" : `${rttMs} ms`}`],
    [t("remote.mobile.resolution"), `${stats.width || display?.width || "—"} × ${stats.height || display?.height || "—"}`],
    [t("remote.hud.diagDecoder"), `${hud.decoderMode} · ${stats.hardwareAcceleration} ${stats.codec}`.trim()],
  ];
  return (
    <section className="space-y-2 border-t border-white/8 pt-3">
      <h3 className="px-0.5 text-[12px] font-medium text-zinc-400">{t("remote.hud.diagTitle")}</h3>
      <dl className="space-y-1.5 rounded-xl border border-white/8 bg-[#0b0d12] px-3 py-2.5 text-[12px] tabular-nums">
        {rows.map(([label, value]) => (
          <div key={label} className="flex items-baseline justify-between gap-3">
            <dt className="shrink-0 text-zinc-400">{label}</dt>
            <dd className="min-w-0 text-right font-mono text-[11px] text-zinc-200 break-words">{value || "—"}</dd>
          </div>
        ))}
      </dl>
    </section>
  );
}

const DIALOG_LIGHT_DISMISS_ATTR = { closedby: "any" } as Record<string, string>;

function ActionSheet({ hud, portrait, deckVisible, toggleDeck, close }: ControlsProps & { close: () => void }) {
  const { t } = useI18n();
  const [confirm, setConfirm] = useState(false);
  const dialog = useRef<HTMLDialogElement>(null);
  useLayoutEffect(() => {
    const el = dialog.current!;
    const token = Symbol();
    el.showModal();
    pushOverlay(token, el);
    return () => {
      popOverlay(token);
      el.close();
    };
  }, []);
  useEffect(() => {
    if (!confirm) return;
    const timer = setTimeout(() => setConfirm(false), 4000);
    return () => clearTimeout(timer);
  }, [confirm]);

  function action(run: () => void) {
    return () => {
      close();
      run();
    };
  }

  function handleBackdropClick(e: React.MouseEvent<HTMLDialogElement>) {
    const el = dialog.current;
    if (!el || e.target !== el) return;
    // Fallback for Safari which does not yet support native <dialog closedby="any">
    const rect = el.getBoundingClientRect();
    const inside =
      rect.top <= e.clientY && e.clientY <= rect.bottom &&
      rect.left <= e.clientX && e.clientX <= rect.right;
    if (!inside) close();
  }

  const shortcuts: [RemoteShortcutId, string][] = hud.targetPlatform === "macos"
    ? [["cmd_space", "Cmd+Space"], ["cmd_tab", "Cmd+Tab"], ["cmd_opt_esc", "Cmd+Opt+Esc"]]
    : [["win", "Win"], ["alt_tab", "Alt+Tab"], ["ctrl_alt_del", "Ctrl+Alt+Del"], ["ctrl_shift_esc", "Ctrl+Shift+Esc"]];
  shortcuts.push(["lock_screen", t("remote.mobile.lock")]);
  const codecs = CODEC_ORDER.filter((id) => hud.probeInfo?.supportedCodecs.includes(id));
  const summaryMeta = [
    t(hud.transport === "direct" ? "remote.hud.transportDirect" : "remote.hud.transportRelay"),
    hud.stats.fps > 0 ? `${hud.stats.fps} fps` : null,
    hud.rttMs !== null ? `${hud.rttMs} ms` : null,
  ].filter(Boolean).join(" · ");

  return (
    <dialog
      ref={dialog}
      {...DIALOG_LIGHT_DISMISS_ATTR}
      data-remote-controls
      aria-label={t("remote.mobile.controls")}
      onCancel={close}
      onClick={handleBackdropClick}
      className="force-dark remote-mobile-sheet fixed inset-x-0 top-auto bottom-0 mx-auto max-h-[min(90dvh,calc(100dvh-env(safe-area-inset-top)-12px))] w-full max-w-xl overflow-y-auto overscroll-contain rounded-t-3xl border border-white/12 bg-[#11141b] text-xs text-zinc-100 shadow-[0_-18px_48px_rgba(0,0,0,0.75)] backdrop:bg-black/60 backdrop:backdrop-blur-xs landscape:inset-y-0 landscape:my-auto landscape:max-w-[min(38rem,92vw)] landscape:rounded-2xl"
    >
      <div className="space-y-3.5 px-4 pb-[calc(env(safe-area-inset-bottom)+14px)]">
        <div aria-hidden="true" className="mx-auto mt-2.5 h-1 w-9 rounded-full bg-white/20 landscape:hidden" />
        <div className="sticky top-0 z-10">
          <header className="flex items-center justify-between gap-3 border-b border-white/8 bg-[#11141b]/95 py-2.5 backdrop-blur-md">
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-2">
                <span className="size-2 shrink-0 rounded-full bg-emerald-400" aria-hidden="true" />
                <h2 className="truncate text-[15px] font-semibold tracking-tight text-zinc-100">{hud.displayName}</h2>
                {hud.readOnly && <span className="shrink-0 text-[12px] font-medium text-amber-300">{t("remote.hud.readOnlyBadge")}</span>}
              </div>
              {summaryMeta && (
                <p className="mt-0.5 truncate pl-4 text-[12px] tabular-nums text-zinc-400">{summaryMeta}</p>
              )}
            </div>
            <button
              type="button"
              className="inline-flex min-h-11 min-w-11 shrink-0 items-center justify-center rounded-xl border border-white/10 bg-[#181c24] text-zinc-300 active:bg-[#232936]"
              onClick={close}
              aria-label={t("common.close")}
            >
              <X className="size-5" aria-hidden="true" />
            </button>
          </header>
          <div data-rd-notifications="" className="empty:hidden" />
        </div>

        {/* Primary Input Mode Segmented Switch */}
        {!hud.readOnly && (
          <div role="group" aria-label={t("remote.mobile.touchpad")} className="flex gap-1 rounded-xl bg-[#090b0f] p-1 ring-1 ring-white/8">
            <button
              type="button"
              className={segmentItem}
              aria-pressed={hud.touchpadMode}
              onClick={hud.touchpadMode ? close : action(hud.onToggleTouchpadMode)}
            >
              <Touchpad className="size-4" aria-hidden="true" />
              <span>{t("remote.mobile.touchpad")}</span>
            </button>
            <button
              type="button"
              className={segmentItem}
              aria-pressed={!hud.touchpadMode}
              onClick={hud.touchpadMode ? action(hud.onToggleTouchpadMode) : close}
            >
              <MousePointer2 className="size-4" aria-hidden="true" />
              <span>{t("remote.mobile.direct")}</span>
            </button>
          </div>
        )}

        {/* Quick Tools Grid (compact icon+label tiles, >=44px touch targets) */}
        <SheetSection title={t("remote.mobile.tools")}>
          <div className="grid grid-cols-3 gap-1.5 landscape:grid-cols-4">
            {!hud.readOnly && (
              <button type="button" className={toolTile} aria-pressed={hud.mobileBarOpen} onClick={action(hud.onToggleMobileBar)}>
                <Keyboard className="size-4 text-orange-400" aria-hidden="true" />
                <span>{t("remote.mobile.keyboard")}</span>
              </button>
            )}
            {!hud.readOnly && portrait && hud.touchpadMode && (
              <button type="button" className={toolTile} aria-pressed={deckVisible} onClick={action(toggleDeck)}>
                <Touchpad className="size-4 text-teal-400" aria-hidden="true" />
                <span>{t(deckVisible ? "remote.mobile.collapse" : "remote.mobile.deck")}</span>
              </button>
            )}
            <button type="button" className={toolTile} onClick={action(hud.onToggleScaleMode)}>
              <SlidersHorizontal className="size-4 text-zinc-300" aria-hidden="true" />
              <span>{t(hud.scaleMode === "fit" ? "remote.hud.scaleActual" : "remote.hud.scaleFit")}</span>
            </button>
            {hud.zoomScale > 1.02 && (
              <button type="button" className={`${toolTile} border-teal-400/40 bg-teal-500/12 text-teal-200`} onClick={action(hud.onResetZoom)}>
                <RotateCcw className="size-4 text-teal-300" aria-hidden="true" />
                <span>{t("remote.mobile.reset")}</span>
              </button>
            )}
            {!hud.readOnly && (
              <button type="button" className={toolTile} aria-pressed={hud.clipboardOpen} onClick={action(hud.onToggleClipboard)}>
                <Clipboard className="size-4 text-sky-400" aria-hidden="true" />
                <span>{t("remote.hud.clipboard")}</span>
              </button>
            )}
            {!hud.readOnly && hud.allowFileTransfer && (
              <button type="button" className={toolTile} aria-pressed={hud.filesOpen} onClick={action(hud.onToggleFiles)}>
                <FolderOpen className="size-4 text-amber-400" aria-hidden="true" />
                <span>{t("remote.hud.files")}</span>
              </button>
            )}
            {!hud.readOnly && hud.terminalSupported && !hud.isGuest && hud.onOpenTerminal && (
              <button type="button" className={toolTile} onClick={action(hud.onOpenTerminal)}>
                <Terminal className="size-4 text-emerald-400" aria-hidden="true" />
                <span>{t("remote.terminal.title")}</span>
              </button>
            )}
            <button type="button" className={toolTile} disabled={!hud.audioSupported} aria-pressed={hud.audioEnabled} onClick={hud.onToggleAudio}>
              {hud.audioEnabled
                ? <Volume2 className="size-4 text-emerald-400" aria-hidden="true" />
                : <VolumeX className="size-4 text-zinc-400" aria-hidden="true" />}
              <span>{t("remote.mobile.audio")}</span>
            </button>
            {!hud.readOnly && hud.privacySupported && (
              <button type="button" className={toolTile} aria-pressed={hud.privacyModeOn} onClick={hud.onTogglePrivacyMode}>
                <EyeOff className="size-4 text-violet-400" aria-hidden="true" />
                <span>{t("remote.mobile.privacy")}</span>
              </button>
            )}
            {document.fullscreenEnabled && (
              <button type="button" className={toolTile} onClick={action(hud.onToggleFullscreen)}>
                {hud.isFullscreen
                  ? <Minimize2 className="size-4 text-zinc-300" aria-hidden="true" />
                  : <Maximize2 className="size-4 text-zinc-300" aria-hidden="true" />}
                <span>{t(hud.isFullscreen ? "remote.hud.exitFullscreen" : "remote.hud.fullscreen")}</span>
              </button>
            )}
            <button type="button" className={toolTile} onClick={action(hud.onRefreshVideo)}>
              <RefreshCw className="size-4 text-teal-400" aria-hidden="true" />
              <span>{t("remote.hud.refreshVideo")}</span>
            </button>
          </div>
        </SheetSection>

        {!hud.readOnly && (
          <SheetSection title={t("remote.hud.shortcuts")}>
            <div className="grid grid-cols-3 gap-1.5 landscape:grid-cols-5">
              {shortcuts.map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  className={keycapBtn}
                  disabled={id === "ctrl_alt_del" && hud.sasEnabled === false}
                  onClick={action(() => hud.onSendShortcut(id))}
                >
                  {label}
                </button>
              ))}
            </div>
          </SheetSection>
        )}

        {hud.displays.length > 1 && (
          <SheetSection title={t("remote.hud.display")}>
            <div className="flex flex-wrap gap-1 rounded-xl bg-[#090b0f] p-1 ring-1 ring-white/8">
              {hud.displays.map((display, i) => (
                <button
                  key={i}
                  type="button"
                  className={segmentItem}
                  disabled={display.online === false}
                  aria-pressed={hud.currentDisplay === i}
                  onClick={action(() => hud.onSwitchDisplay(i))}
                >
                  <Monitor className="size-3.5 shrink-0" aria-hidden="true" />
                  <span className="truncate">{t("remote.hud.displayItem", { index: i + 1, width: display.width, height: display.height })}</span>
                </button>
              ))}
            </div>
          </SheetSection>
        )}

        <SheetSection title={t("remote.hud.quality")}>
          <div className="flex gap-1 rounded-xl bg-[#090b0f] p-1 ring-1 ring-white/8">
            {(["low", "balanced", "best"] as const).map((q) => (
              <button type="button" key={q} className={segmentItem} aria-pressed={hud.quality === q} onClick={() => hud.onQualityChange(q)}>
                {t(q === "low" ? "remote.hud.qualityLow" : q === "best" ? "remote.hud.qualityBest" : "remote.hud.qualityBalanced")}
              </button>
            ))}
          </div>
        </SheetSection>

        {hud.decoderMode === "webcodecs" && codecs.length > 0 && (
          <SheetSection title={t("remote.hud.codecPreference")}>
            <div className="flex flex-wrap gap-1 rounded-xl bg-[#090b0f] p-1 ring-1 ring-white/8">
              {(["auto", ...codecs] as const).map((c) => (
                <button type="button" key={c} className={segmentItem} aria-pressed={hud.codecPreference === c} onClick={() => hud.onCodecPreferenceChange(c)}>
                  {c === "auto" ? t("remote.hud.codecAuto") : CODEC_LABELS[c]}
                </button>
              ))}
            </div>
          </SheetSection>
        )}

        <Diagnostics hud={hud} />

        <div className="border-t border-white/8 pt-3">
          <button
            type="button"
            aria-live="polite"
            className={`flex min-h-11 w-full items-center justify-center gap-2 rounded-xl border text-[13px] font-semibold transition-[background-color,border-color,color] duration-150 ${
              confirm
                ? "border-rose-500 bg-rose-600 text-white shadow-[0_4px_16px_rgba(225,29,72,0.45)]"
                : "border-rose-500/40 bg-rose-950/50 text-rose-200 active:bg-rose-900/70"
            }`}
            onClick={() => confirm ? hud.onDisconnect() : setConfirm(true)}
          >
            <Power className="size-4" aria-hidden="true" />
            <span>{t(confirm ? "remote.mobile.confirm" : "remote.page.disconnect")}</span>
          </button>
        </div>
      </div>
    </dialog>
  );
}

export function MobileRemoteControls(props: ControlsProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [dockHeight, setDockHeight] = useState(0);
  const { hud, dockVisible } = props;
  if (hud.stage !== "ready") {
    return (
      <header data-remote-controls className="fixed inset-x-0 top-0 z-40 flex items-center gap-2 border-b border-white/8 bg-[#0b0d12]/95 px-[max(12px,env(safe-area-inset-left))] pt-[env(safe-area-inset-top)] text-sm text-zinc-100 backdrop-blur-md">
        <button
          type="button"
          className="inline-flex min-h-11 min-w-11 items-center justify-center rounded-xl text-zinc-200 active:bg-white/10"
          onClick={hud.onExitToConsole}
          aria-label={t(hud.isGuest ? "remote.share.backToShare" : "remote.page.backConsole")}
        >
          <ArrowLeft className="size-5" aria-hidden="true" />
        </button>
        <span className="truncate font-medium">{hud.displayName}</span>
      </header>
    );
  }
  return (
    <>
      {dockVisible && <TouchpadDeck {...props} inert={open} onHeightChange={setDockHeight} />}
      {!hud.filesOpen && !hud.clipboardOpen && (
        <FloatingPill
          hud={hud}
          bottomInset={dockVisible ? dockHeight : 0}
          open={() => setOpen(true)}
        />
      )}
      {open && <ActionSheet {...props} close={() => setOpen(false)} />}
    </>
  );
}
