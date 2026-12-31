import {
  useCallback,
  useEffect,
  useEffectEvent,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
} from "react";
import type { RemoteDisplayInfo, RemoteServerEvent } from "../api/remote";
import type { RemoteSessionStage } from "../components/remote/RemoteHud";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { readStorage, writeStorage } from "../utils/storage";
import { parseCursorBinaryPacket, type DecoderMode } from "./decoder";
import {
  buildKeyEventCmd,
  buildMouseButtonCmd,
  buildMouseMoveCmd,
  buildMouseWheelCmd,
  containedVideoRect,
  releaseKey,
  type KeyCmdPayload,
  buildShortcutSequence,
  buildTextSequenceCmd,
  extractEventModifiers,
  isMacBrowser,
  isModifierCode,
  mapClientPointToRemote,
  normalizeTargetPlatform,
  type KeyboardInputMode,
  type RemoteShortcutId,
  type WheelAccumulator,
} from "./input";
import { TouchpadController } from "./touchpad";

type KeyboardLockNav = Navigator & {
  keyboard?: { lock?: (keys?: string[]) => Promise<void>; unlock?: () => void };
};

interface InputOptions {
  stage: RemoteSessionStage;
  stageRef: RefObject<RemoteSessionStage>;
  readOnlyRef: RefObject<boolean>;
  sendWsJson: (payload: unknown) => void;
  platform: string;
  currentDisplay: number;
  activeDisplayInfo?: RemoteDisplayInfo;
  surface: {
    decoderMode: DecoderMode;
    videoCanvasRef: RefObject<HTMLCanvasElement | null>;
    videoElementRef: RefObject<HTMLVideoElement | null>;
    videoSize: { width: number; height: number };
  };
  overlays: {
    menu: string | null;
    drawerOpen: boolean;
    closeMenus: () => void;
    dismiss: () => void;
  };
}

function detectCoarsePointer(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(pointer: coarse)").matches;
}

export function useRemoteInput({
  stage, stageRef, readOnlyRef, sendWsJson, platform, currentDisplay, activeDisplayInfo,
  surface: { decoderMode, videoCanvasRef, videoElementRef, videoSize },
  overlays: { menu, drawerOpen, closeMenus, dismiss },
}: InputOptions) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const macClient = useMemo(() => isMacBrowser(), []);
  const targetPlatform = normalizeTargetPlatform(platform);
  const [keyInputMode, setKeyInputMode] = useState<KeyboardInputMode>("map");
  const [swapCmdCtrl, setSwapCmdCtrl] = useState<boolean>(
    () => readStorage<string>("rustdeck_swap_cmd_ctrl", "0") === "1",
  );
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [touchpadMode, setTouchpadMode] = useState<boolean>(() => detectCoarsePointer());
  const [mobileBarOpen, setMobileBarOpen] = useState<boolean>(() => detectCoarsePointer());
  const [virtualCursor, setVirtualCursor] = useState<{ x: number; y: number } | null>(null);
  const [zoomScale, setZoomScale] = useState(1);
  const [activeCursorCss, setActiveCursorCss] = useState<string>("default");
  const [touchpad] = useState(() => new TouchpadController());
  const touchpadModeRef = useRef(touchpadMode);
  const remoteCursorPosRef = useRef<{ x: number; y: number } | null>(null);
  const cursorRafRef = useRef<number | null>(null);
  const imeInputRef = useRef<HTMLInputElement | null>(null);
  const pressedCodesRef = useRef(new Map<string, KeyCmdPayload>());
  const pressedMouseButtonsRef = useRef(new Map<number, number>());
  const lastRemotePointRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const isComposingRef = useRef(false);
  const cursorCacheRef = useRef<Map<string, string>>(new Map());
  const pendingMoveRef = useRef<{ x: number; y: number } | null>(null);
  const moveRafRef = useRef<number | null>(null);
  const wheelAccumRef = useRef<WheelAccumulator>({ x: 0, y: 0 });
  const viewOnlyToastShownRef = useRef(false);
  touchpadModeRef.current = touchpadMode;

  const releaseHeldKeys = useCallback((nonModifiersOnly = false) => {
    for (const [code, cmd] of pressedCodesRef.current) {
      if (nonModifiersOnly && isModifierCode(code)) continue;
      sendWsJson(releaseKey(cmd));
      pressedCodesRef.current.delete(code);
    }
  }, [sendWsJson]);

  const cancelPendingMouseMove = useCallback(() => {
    if (moveRafRef.current !== null) {
      cancelAnimationFrame(moveRafRef.current);
      moveRafRef.current = null;
    }
    pendingMoveRef.current = null;
  }, []);

  const flushPendingMouseMove = useCallback(() => {
    moveRafRef.current = null;
    const pt = pendingMoveRef.current;
    if (pt) {
      pendingMoveRef.current = null;
      sendWsJson(buildMouseMoveCmd(pt.x, pt.y));
    }
  }, [sendWsJson]);

  const disconnect = useCallback(() => {
    cancelPendingMouseMove();
    releaseHeldKeys();
    pressedMouseButtonsRef.current.clear();
    touchpad.reset();
    if (cursorRafRef.current !== null) {
      cancelAnimationFrame(cursorRafRef.current);
      cursorRafRef.current = null;
    }
    remoteCursorPosRef.current = null;
  }, [cancelPendingMouseMove, releaseHeldKeys, touchpad]);

  function resetCursor() {
    cursorCacheRef.current.clear();
    setActiveCursorCss("default");
  }

  function disableTouchpad() {
    setTouchpadMode(false);
    setMobileBarOpen(false);
  }

  function handleCursorPacket(data: ArrayBuffer) {
    const parsed = parseCursorBinaryPacket(data);
    if (!parsed) return;
    const cache = cursorCacheRef.current;
    if (cache.size >= 64) {
      const oldestKey = cache.keys().next().value;
      if (oldestKey !== undefined) cache.delete(oldestKey);
    }
    cache.set(parsed.id, parsed.cssCursor);
    setActiveCursorCss(parsed.cssCursor);
  }

  function handleCursor(msg: Extract<RemoteServerEvent, { type: "cursor_id" | "cursor_pos" }>) {
    if (msg.type === "cursor_id") {
      const cached = cursorCacheRef.current.get(msg.id);
      if (cached) setActiveCursorCss(cached);
      return;
    }
    touchpad.syncCursor(msg.x, msg.y);
    remoteCursorPosRef.current = { x: msg.x, y: msg.y };
    if (touchpadModeRef.current && cursorRafRef.current === null) {
      cursorRafRef.current = requestAnimationFrame(() => {
        cursorRafRef.current = null;
        if (touchpadModeRef.current) setVirtualCursor(remoteCursorPosRef.current);
      });
    }
  }

  // Track fullscreen changes & always release navigator.keyboard lock on exit / unmount
  useEffect(() => {
    const onFsChange = () => {
      const fs = Boolean(document.fullscreenElement);
      setIsFullscreen(fs);
      if (!fs) {
        (navigator as KeyboardLockNav).keyboard?.unlock?.();
      }
    };
    document.addEventListener("fullscreenchange", onFsChange);
    return () => {
      document.removeEventListener("fullscreenchange", onFsChange);
      (navigator as KeyboardLockNav).keyboard?.unlock?.();
    };
  }, []);

  // Global keyboard & window-blur forwarding while streaming
  useEffect(() => {
    if (stage !== "ready") return;

    const shouldSkipKeyCapture = (target: EventTarget | null): boolean => {
      if (drawerOpen) return true;
      if (!(target instanceof HTMLElement)) return false;
      if (target === imeInputRef.current) return false;
      const tag = target.tagName;
      return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
    };

    const onKeyDown = (e: KeyboardEvent) => {
      // Close open local HUD menus / drawers on Escape before forwarding to remote,
      // but let inline inputs (e.g. file rename/new folder/path edit) cancel themselves first.
      if (e.key === "Escape") {
        const targetEl = e.target instanceof HTMLElement ? e.target : null;
        const isDrawerInput =
          targetEl !== null &&
          targetEl !== imeInputRef.current &&
          (targetEl.tagName === "INPUT" || targetEl.tagName === "TEXTAREA");
        if (!isDrawerInput && (menu || drawerOpen)) {
          e.preventDefault();
          e.stopPropagation();
          dismiss();
          return;
        }
      }

      if (readOnlyRef.current) return;
      if (shouldSkipKeyCapture(e.target)) return;
      // Keep native button activation and tab navigation inside the local HUD.
      if (
        e.target instanceof HTMLButtonElement && e.target.closest("header") &&
        !e.altKey && !e.ctrlKey && !e.metaKey &&
        (e.key === "Tab" || e.key === "Enter" || e.key === " ")
      ) return;
      if (
        keyInputMode === "text" &&
        (isComposingRef.current || e.isComposing || e.key === "Process" || e.keyCode === 229)
      ) {
        return;
      }
      const cmd = buildKeyEventCmd(e, true, keyInputMode, targetPlatform, swapCmdCtrl);
      if (!cmd) return;
      e.preventDefault();
      e.stopPropagation();
      const code = e.code || e.key;
      const held = pressedCodesRef.current.get(code);
      if (held) {
        sendWsJson(held);
        return;
      }
      if (cmd.down) pressedCodesRef.current.set(code, cmd);
      sendWsJson(cmd);

      // macOS browsers omit keyup on CapsLock toggle — send synthetic keyup immediately
      if (macClient && e.code === "CapsLock") {
        pressedCodesRef.current.delete("CapsLock");
        sendWsJson(releaseKey(cmd));
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      const code = e.code || e.key;
      const held = pressedCodesRef.current.get(code);
      if (held) {
        if (!shouldSkipKeyCapture(e.target)) {
          e.preventDefault();
          e.stopPropagation();
        }
        pressedCodesRef.current.delete(code);
        sendWsJson(releaseKey(held));
      }
      // macOS can swallow keyup for keys pressed while Cmd was held.
      if (macClient && (code === "MetaLeft" || code === "MetaRight")) releaseHeldKeys(true);
    };

    const onFocusIn = (e: FocusEvent) => {
      if (shouldSkipKeyCapture(e.target)) releaseHeldKeys();
    };
    const onBlur = () => {
      releaseHeldKeys();
      // Release held mouse buttons and the touchpad drag lock on focus loss.
      const heldButtons = Array.from(pressedMouseButtonsRef.current.values());
      pressedMouseButtonsRef.current.clear();
      const pt = lastRemotePointRef.current;
      for (const btn of heldButtons) {
        const upCmd = buildMouseButtonCmd(btn, false, pt.x, pt.y, []);
        if (upCmd) sendWsJson(upCmd);
      }
      touchpad.reset(sendWsJson);
    };

    window.addEventListener("focusin", onFocusIn, true);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    window.addEventListener("blur", onBlur);
    return () => {
      releaseHeldKeys();
      window.removeEventListener("focusin", onFocusIn, true);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [
    stage,
    menu,
    drawerOpen,
    dismiss,
    readOnlyRef,
    touchpad,
    keyInputMode,
    swapCmdCtrl,
    targetPlatform,
    macClient,
    releaseHeldKeys,
    sendWsJson,
  ]);

  // Native non-passive wheel listener on active video surface (fixes passive-listener preventDefault)
  useEffect(() => {
    const el: HTMLElement | null =
      decoderMode === "webcodecs" ? videoCanvasRef.current : videoElementRef.current;
    if (!el) return;

    const onWheel = (e: WheelEvent) => {
      if (stageRef.current !== "ready" || readOnlyRef.current) return;
      e.preventDefault();
      const cmd = buildMouseWheelCmd(
        e.deltaX,
        e.deltaY,
        e.deltaMode,
        extractEventModifiers(e),
        wheelAccumRef.current,
      );
      if (cmd) sendWsJson(cmd);
    };

    el.addEventListener("wheel", onWheel, { passive: false });
    return () => el.removeEventListener("wheel", onWheel);
  }, [decoderMode, stage, stageRef, readOnlyRef, sendWsJson, videoCanvasRef, videoElementRef]);

  function focusSurface() {
    if (keyInputMode === "text") {
      imeInputRef.current?.focus({ preventScroll: true });
    } else if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  }

  function sendShortcut(id: RemoteShortcutId) {
    for (const cmd of buildShortcutSequence(id)) {
      sendWsJson(cmd);
    }
    focusSurface();
  }

  const handleToggleFullscreen = async () => {
    const kb = (navigator as KeyboardLockNav).keyboard;
    try {
      if (document.fullscreenElement) {
        kb?.unlock?.();
        await document.exitFullscreen();
      } else {
        await document.documentElement.requestFullscreen();
        void kb
          ?.lock?.(["Escape", "AltLeft", "AltRight", "Tab", "MetaLeft", "MetaRight"])
          ?.catch(() => {});
      }
    } catch {
      // Ignore fullscreen rejection
    }
  };

  const handleToggleKeyInputMode = () => {
    const next: KeyboardInputMode = keyInputMode === "map" ? "text" : "map";
    releaseHeldKeys();
    setKeyInputMode(next);
    if (next === "text") {
      window.setTimeout(() => imeInputRef.current?.focus({ preventScroll: true }), 20);
    } else if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  };

  const handleToggleSwapCmdCtrl = () => {
    releaseHeldKeys();
    setSwapCmdCtrl((prev) => {
      const next = !prev;
      writeStorage("rustdeck_swap_cmd_ctrl", next ? "1" : "0");
      return next;
    });
  };

  const imeInputProps = {
    ref: imeInputRef,
    onCompositionStart() {
      isComposingRef.current = true;
    },
    onCompositionEnd(e) {
      isComposingRef.current = false;
      const text = e.data || e.currentTarget.value;
      e.currentTarget.value = "";
      const cmd = buildTextSequenceCmd(text);
      if (cmd) sendWsJson(cmd);
    },
    onInput(e) {
      const native = e.nativeEvent as InputEvent;
      if (!native.isComposing && !isComposingRef.current) {
        const val = e.currentTarget.value;
        e.currentTarget.value = "";
        // Forward pasted text, emoji pickers, or voice dictation inserted directly without keydown
        if (
          val &&
          (native.inputType === "insertFromPaste" ||
            native.inputType === "insertReplacementText" ||
            val.length > 1 ||
            val.charCodeAt(0) > 0x7e)
        ) {
          const cmd = buildTextSequenceCmd(val);
          if (cmd) sendWsJson(cmd);
        }
      }
    },
  } satisfies ComponentProps<"input">;

  // Both canvas and MSE video surfaces use the same remote coordinate system.
  function resolvePointerCoords(e: ReactPointerEvent<HTMLElement>) {
    return mapClientPointToRemote(
      e.clientX,
      e.clientY,
      e.currentTarget.getBoundingClientRect(),
      videoSize.width,
      videoSize.height,
      activeDisplayInfo,
    );
  }

  function handleSurfacePointerMove(e: ReactPointerEvent<HTMLElement>) {
    if (readOnlyRef.current || stageRef.current !== "ready") return;
    if (touchpadMode && e.pointerType === "touch") {
      e.preventDefault();
      const moved = touchpad.onPointerMove(
        e.pointerId,
        e.clientX,
        e.clientY,
        activeDisplayInfo,
        videoSize.width,
        videoSize.height,
        sendWsJson,
        (ratio) => {
          setZoomScale((prev) => Math.max(1, Math.min(3, prev * ratio)));
        },
      );
      if (moved) {
        lastRemotePointRef.current = moved;
        remoteCursorPosRef.current = moved;
        setVirtualCursor(moved);
      }
      return;
    }
    if (!e.isPrimary) return;
    const pt = resolvePointerCoords(e);
    if (!pt) return;
    lastRemotePointRef.current = pt;
    pendingMoveRef.current = pt;
    if (moveRafRef.current === null) {
      moveRafRef.current = requestAnimationFrame(flushPendingMouseMove);
    }
  }

  function handleSurfacePointerDown(e: ReactPointerEvent<HTMLElement>) {
    if (stageRef.current !== "ready") return;
    if (readOnlyRef.current) {
      closeMenus();
      if (!viewOnlyToastShownRef.current) {
        viewOnlyToastShownRef.current = true;
        showToast(t("remote.notice.viewOnlyClick"), "info");
      }
      return;
    }
    const touch = touchpadMode && e.pointerType === "touch";
    if (!touch && !e.isPrimary) return;
    e.preventDefault();
    closeMenus();
    if (!touch && !drawerOpen) focusSurface();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // The pointer may already have left the active document.
    }
    if (touch) {
      touchpad.onPointerDown(
        e.pointerId,
        e.clientX,
        e.clientY,
        activeDisplayInfo,
        videoSize.width,
        videoSize.height,
        sendWsJson,
      );
      const pos = touchpad.getCursorPosition();
      if (pos) setVirtualCursor({ x: pos.x, y: pos.y });
      return;
    }

    cancelPendingMouseMove();
    const pt = resolvePointerCoords(e);
    if (!pt) return;
    lastRemotePointRef.current = pt;
    sendWsJson(buildMouseMoveCmd(pt.x, pt.y));
    const cmd = buildMouseButtonCmd(
      e.button,
      true,
      pt.x,
      pt.y,
      extractEventModifiers(e, swapCmdCtrl),
    );
    if (cmd) {
      pressedMouseButtonsRef.current.set(e.pointerId, e.button);
      sendWsJson(cmd);
    }
  }

  function releaseCapture(e: ReactPointerEvent<HTMLElement>) {
    e.preventDefault();
    try {
      if (e.currentTarget.hasPointerCapture(e.pointerId)) {
        e.currentTarget.releasePointerCapture(e.pointerId);
      }
    } catch {
      // Capture may already be lost on cancellation.
    }
  }

  function releasePointerButton(e: ReactPointerEvent<HTMLElement>) {
    if (stageRef.current !== "ready" || readOnlyRef.current) return;
    if (touchpadMode && e.pointerType === "touch") {
      releaseCapture(e);
      touchpad.onPointerUpOrCancel(e.pointerId, e.type !== "pointerup", sendWsJson);
      return;
    }
    const button = pressedMouseButtonsRef.current.get(e.pointerId);
    if (button === undefined) return;
    pressedMouseButtonsRef.current.delete(e.pointerId);
    releaseCapture(e);
    cancelPendingMouseMove();
    const pt = (e.type === "pointerup" && resolvePointerCoords(e))
      || lastRemotePointRef.current;
    lastRemotePointRef.current = pt;
    const cmd = buildMouseButtonCmd(
      button,
      false,
      pt.x,
      pt.y,
      extractEventModifiers(e, swapCmdCtrl),
    );
    if (cmd) sendWsJson(cmd);
  }

  const handleToggleTouchpadMode = () => {
    touchpad.reset(sendWsJson);
    setTouchpadMode(!touchpadMode);
    if (touchpadMode) setZoomScale(1);
    else setMobileBarOpen(true);
  };

  // Touchpad cursor projection
  const cursorEmbedded = Boolean(activeDisplayInfo?.cursor_embedded);
  const [surfaceSize, setSurfaceSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const surface = videoCanvasRef.current ?? videoElementRef.current;
    if (!surface || !touchpadMode) return;
    const observer = new ResizeObserver(([entry]) => {
      setSurfaceSize({ width: entry.contentRect.width, height: entry.contentRect.height });
    });
    observer.observe(surface);
    return () => observer.disconnect();
  }, [decoderMode, touchpadMode, videoCanvasRef, videoElementRef]);

  const displayWidth = activeDisplayInfo?.width || videoSize.width;
  const displayHeight = activeDisplayInfo?.height || videoSize.height;
  const originX = activeDisplayInfo?.x ?? 0;
  const originY = activeDisplayInfo?.y ?? 0;
  // Peer info updates can replace the display object without changing its geometry.
  const recenterCursor = useEffectEvent(() => {
    setZoomScale(1);
    setVirtualCursor(remoteCursorPosRef.current ??
      touchpad.recenter(activeDisplayInfo, displayWidth, displayHeight, sendWsJson));
  });
  useEffect(() => {
    if (!touchpadMode || stage !== "ready" || !displayWidth || !displayHeight) return;
    recenterCursor();
  }, [currentDisplay, displayWidth, displayHeight, originX, originY, stage, touchpadMode]);

  // Project through the same contained video box as pointer input. The fit
  // surface fills its parent, with zoom applied around its center.
  const virtualCursorPosition = useMemo(() => {
    const { width, height } = surfaceSize;
    if (!touchpadMode || cursorEmbedded || !virtualCursor || stage !== "ready" ||
        !width || !height || !displayWidth || !displayHeight) return null;
    const zoom = zoomScale > 1.01 ? zoomScale : 1;
    const box = containedVideoRect({
      width: width * zoom, height: height * zoom,
      left: width * (1 - zoom) / 2, top: height * (1 - zoom) / 2,
    }, videoSize.width || displayWidth, videoSize.height || displayHeight);
    const u = Math.max(0, Math.min(1, (virtualCursor.x - originX) / Math.max(1, displayWidth - 1)));
    const v = Math.max(0, Math.min(1, (virtualCursor.y - originY) / Math.max(1, displayHeight - 1)));
    return { left: box.left + u * box.width, top: box.top + v * box.height };
  }, [touchpadMode, cursorEmbedded, virtualCursor, stage, displayWidth, displayHeight,
      originX, originY, videoSize, zoomScale, surfaceSize]);

  return {
    disconnect,
    resetCursor,
    clearCursorPosition: () => { remoteCursorPosRef.current = null; },
    disableTouchpad,
    handleCursor,
    handleCursorPacket,
    cursor: cursorEmbedded ? "none" : activeCursorCss,
    virtualCursorPosition,
    imeInputProps,
    sendShortcut,
    closeMobileBar: () => setMobileBarOpen(false),
    pointerHandlers: {
      onPointerMove: handleSurfacePointerMove,
      onPointerDown: handleSurfacePointerDown,
      onPointerUp: releasePointerButton,
      onPointerCancel: releasePointerButton,
      onLostPointerCapture: releasePointerButton,
    },
    hud: {
      targetPlatform,
      keyInputMode,
      swapCmdCtrl,
      isFullscreen,
      touchpadMode,
      mobileBarOpen,
      zoomScale,
      onToggleKeyInputMode: handleToggleKeyInputMode,
      onToggleSwapCmdCtrl: handleToggleSwapCmdCtrl,
      onToggleTouchpadMode: handleToggleTouchpadMode,
      onToggleFullscreen: handleToggleFullscreen,
      onToggleMobileBar: () => setMobileBarOpen((v) => !v),
      onResetZoom: () => setZoomScale(1),
    },
  };
}
