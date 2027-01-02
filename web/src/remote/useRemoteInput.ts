import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type ComponentProps,
  type PointerEvent as ReactPointerEvent,
  type RefObject,
} from "react";
import type { RemoteDisplayInfo, RemoteServerEvent } from "../api/remote";
import type { RemoteScaleMode, RemoteSessionStage } from "../components/remote/RemoteHud";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { readStorage, writeStorage } from "../utils/storage";
import { parseCursorBinaryPacket, type DecoderMode, type ParsedCursorData } from "./decoder";
import {
  buildKeyDownCmd,
  buildMouseButtonCmd,
  buildMouseMoveCmd,
  buildMouseWheelCmd,
  MOUSE_TYPE_MOVE,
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
import { TouchpadController, type Gesture } from "./touchpad";
import {
  clampViewport, followCursor, initialViewport, remoteToStagePx, resolveRemoteCoordSpace,
  stageOrigin, stageSize, transformViewport, type Point, type Viewport,
} from "./viewport";

type KeyboardLockNav = Navigator & {
  keyboard?: { lock?: (keys?: string[]) => Promise<void>; unlock?: () => void };
};

interface InputOptions {
  mobile: boolean;
  scaleMode: RemoteScaleMode;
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

export function useRemoteInput({
  mobile, scaleMode, stage, stageRef, readOnlyRef, sendWsJson, platform, currentDisplay, activeDisplayInfo,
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
  const [touchpadMode, setTouchpadMode] = useState(mobile);
  const [mobileBarOpen, setMobileBarOpen] = useState(false);
  const [dragLocked, setDragLocked] = useState(false);
  const [zoomScale, setZoomScale] = useState(1);
  const [activeCursor, setActiveCursor] = useState<ParsedCursorData>();
  const [touchpad] = useState(() => new TouchpadController());
  const mainRef = useRef<HTMLElement>(null);
  const stageBoxRef = useRef<HTMLDivElement>(null);
  const cursorRef = useRef<HTMLDivElement>(null);
  const rippleRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef(initialViewport);
  const remoteCursorPosRef = useRef<Point | null>(null);
  const cursorRafRef = useRef<number | null>(null);
  const imeInputRef = useRef<HTMLInputElement | null>(null);
  const pressedCodesRef = useRef(new Map<string, KeyCmdPayload>());
  const pressedMouseButtonsRef = useRef(new Map<number, number>());
  const lastRemotePointRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const isComposingRef = useRef(false);
  const cursorCacheRef = useRef(new Map<string, ParsedCursorData>());
  const pendingMoveRef = useRef<{ x: number; y: number } | null>(null);
  const moveRafRef = useRef<number | null>(null);
  const wheelAccumRef = useRef<WheelAccumulator>({ x: 0, y: 0 });
  const viewOnlyToastShownRef = useRef(false);
  const space = resolveRemoteCoordSpace(activeDisplayInfo, videoSize, targetPlatform);
  const cursorEmbedded = Boolean(activeDisplayInfo?.cursor_embedded);
  const nativeScroll = !mobile && scaleMode === "actual";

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
    setActiveCursor(undefined);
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
    cache.set(parsed.id, parsed);
    setActiveCursor(parsed);
  }

  function handleCursor(msg: Extract<RemoteServerEvent, { type: "cursor_id" | "cursor_pos" }>) {
    if (msg.type === "cursor_id") {
      setActiveCursor(cursorCacheRef.current.get(msg.id));
      return;
    }
    touchpad.syncCursor(msg);
    remoteCursorPosRef.current = { x: msg.x, y: msg.y };
    if (touchpadMode) scheduleCursor();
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
      if (target.closest("[data-remote-controls]")) return true;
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
      const cmd = buildKeyDownCmd(e, keyInputMode, targetPlatform, swapCmdCtrl);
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
      touchpad.reset();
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

  const { width: videoWidth, height: videoHeight } = videoSize;
  const video = useMemo(() => ({ width: videoWidth, height: videoHeight }), [videoWidth, videoHeight]);

  // The wrapper owns both the bitmap and the cursor. Keep frame-rate updates
  // local to these elements; only the zoom badge needs React state.
  const applyView = useCallback((next: Viewport) => {
    const container = mainRef.current!.getBoundingClientRect();
    const size = stageSize(container, video, scaleMode, window.devicePixelRatio);
    const view = clampViewport(next, container, size);
    const origin = stageOrigin(view, container, size);
    const style = stageBoxRef.current!.style;
    style.width = `${size.width}px`;
    style.height = `${size.height}px`;
    style.transform = nativeScroll ? "none"
      : `translate3d(${origin.x}px, ${origin.y}px, 0) scale(${view.scale})`;
    if (cursorRef.current) cursorRef.current.style.transform = `scale(${1 / view.scale})`;
    const previous = viewRef.current.scale;
    if (
      Math.round(previous * 100) !== Math.round(view.scale * 100) ||
      (previous > 1.02) !== (view.scale > 1.02)
    ) {
      setZoomScale(view.scale);
    }
    viewRef.current = view;
  }, [video, scaleMode, nativeScroll]);

  const project = useCallback((point: Point) => {
    const rect = stageBoxRef.current!.getBoundingClientRect();
    const px = remoteToStagePx(point, rect, space);
    const { scale } = viewRef.current;
    return { x: px.x / scale, y: px.y / scale };
  }, [space.x, space.y, space.width, space.height]);

  const paintCursor = useCallback((follow: boolean) => {
    const pos = project(touchpad.position);
    const view = viewRef.current;
    if (follow && !nativeScroll && (view.scale > 1 || scaleMode === "actual")) {
      const container = mainRef.current!.getBoundingClientRect();
      const size = stageSize(container, video, scaleMode, window.devicePixelRatio);
      const next = followCursor(view, container, size, pos);
      if (view.panX !== next.panX || view.panY !== next.panY) applyView(next);
    }
    const el = cursorRef.current;
    if (el) {
      el.style.left = `${pos.x}px`;
      el.style.top = `${pos.y}px`;
    }
  }, [project, touchpad, nativeScroll, scaleMode, video, applyView]);

  function scheduleCursor() {
    if (cursorRafRef.current !== null) return;
    cursorRafRef.current = requestAnimationFrame(() => {
      cursorRafRef.current = null;
      paintCursor(true);
    });
  }

  useLayoutEffect(() => {
    const resize = () => {
      applyView(viewRef.current);
      paintCursor(false);
    };
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(mainRef.current!);
    window.addEventListener("resize", resize);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", resize);
      if (cursorRafRef.current !== null) cancelAnimationFrame(cursorRafRef.current);
      cursorRafRef.current = null;
    };
  }, [applyView, paintCursor, cursorEmbedded, touchpadMode]);

  useLayoutEffect(() => {
    applyView(initialViewport);
    return () => {
      cancelPendingMouseMove();
      touchpad.reset();
    };
  }, [stage, currentDisplay, scaleMode]);

  useLayoutEffect(() => {
    touchpad.updateGesture(gesture());
    if (stage === "ready" && space.width && space.height) {
      touchpad.syncCursor(remoteCursorPosRef.current ?? {
        x: space.x + Math.round((space.width - 1) / 2),
        y: space.y + Math.round((space.height - 1) / 2),
      });
      paintCursor(false);
    }
  }, [stage, currentDisplay, touchpad, paintCursor]);

  function transform(from: Point, to: Point, factor: number) {
    if (nativeScroll) return;
    const container = mainRef.current!.getBoundingClientRect();
    const size = stageSize(container, video, scaleMode, window.devicePixelRatio);
    const local = (p: Point) => ({ x: p.x - container.left, y: p.y - container.top });
    applyView(transformViewport(viewRef.current, container, size, local(from), local(to), factor));
  }

  function resolvePointerCoords(x: number, y: number) {
    return mapClientPointToRemote(
      x, y, stageBoxRef.current!.getBoundingClientRect(),
      videoWidth, videoHeight, activeDisplayInfo, targetPlatform,
    );
  }

  function queueMouseMove(point: Point) {
    lastRemotePointRef.current = point;
    pendingMoveRef.current = point;
    if (moveRafRef.current === null) {
      moveRafRef.current = requestAnimationFrame(flushPendingMouseMove);
    }
  }

  function gesture(viewOnly = false): Gesture {
    return {
      mode: viewOnly || readOnlyRef.current ? "view" : touchpadMode ? "touchpad" : "direct",
      space,
      transform,
      panWithTwo: () => scaleMode === "actual" || viewRef.current.scale > 1,
      mapPoint: ({ x, y }) => resolvePointerCoords(x, y),
      send(cmd) {
        if (cmd.mask === MOUSE_TYPE_MOVE) {
          const point = { x: cmd.x, y: cmd.y };
          remoteCursorPosRef.current = point;
          if (touchpadMode) scheduleCursor();
          queueMouseMove(point);
          return;
        }
        // Preserve move/down/up ordering even for a tap inside one frame.
        if (moveRafRef.current !== null) {
          cancelAnimationFrame(moveRafRef.current);
          flushPendingMouseMove();
        }
        sendWsJson(cmd);
      },
      feedback(point, kind) {
        if (kind === "lock" || kind === "context") navigator.vibrate?.(15);
        if (kind === "lock" || kind === "unlock") {
          setDragLocked(kind === "lock");
          return;
        }
        const ripple = rippleRef.current!;
        const pos = project(point);
        ripple.style.left = `${pos.x}px`;
        ripple.style.top = `${pos.y}px`;
        const scale = 1 / viewRef.current.scale;
        ripple.animate([
          { transform: `scale(${scale * 0.35})`, opacity: 1 },
          { transform: `scale(${scale * 1.5})`, opacity: 0 },
        ], { duration: 320, easing: "ease-out" });
      },
    };
  }

  function usesTouchGestures(e: ReactPointerEvent<HTMLElement>) {
    return e.pointerType === "touch" || e.currentTarget.hasAttribute("data-touchpad");
  }

  function handleSurfacePointerMove(e: ReactPointerEvent<HTMLElement>) {
    if (stageRef.current !== "ready") return;
    if (usesTouchGestures(e)) {
      e.preventDefault();
      touchpad.onPointerMove(e.pointerId, { x: e.clientX, y: e.clientY });
      return;
    }
    if (readOnlyRef.current || !e.isPrimary) return;
    const pt = resolvePointerCoords(e.clientX, e.clientY);
    if (pt) queueMouseMove(pt);
  }

  function handleSurfacePointerDown(e: ReactPointerEvent<HTMLElement>) {
    if (stageRef.current !== "ready") return;
    const touch = usesTouchGestures(e);
    if (readOnlyRef.current && !touch) {
      closeMenus();
      if (!viewOnlyToastShownRef.current) {
        viewOnlyToastShownRef.current = true;
        showToast(t("remote.notice.viewOnlyClick"), "info");
      }
      return;
    }
    if (!touch && !e.isPrimary) return;
    const pt = resolvePointerCoords(e.clientX, e.clientY);
    if (!pt) return;
    e.preventDefault();
    closeMenus();
    if (!touch && !drawerOpen) focusSurface();
    try {
      e.currentTarget.setPointerCapture(e.pointerId);
    } catch {
      // The pointer may already have left the active document.
    }
    if (touch) {
      const letterbox = !touchpadMode && e.currentTarget === mainRef.current;
      touchpad.onPointerDown(e.pointerId, { x: e.clientX, y: e.clientY }, gesture(letterbox));
      return;
    }

    cancelPendingMouseMove();
    lastRemotePointRef.current = pt;
    sendWsJson(buildMouseMoveCmd(pt.x, pt.y));
    const cmd = buildMouseButtonCmd(e.button, true, pt.x, pt.y, extractEventModifiers(e, swapCmdCtrl));
    if (cmd) {
      pressedMouseButtonsRef.current.set(e.pointerId, e.button);
      sendWsJson(cmd);
    }
  }

  function releasePointerButton(e: ReactPointerEvent<HTMLElement>) {
    if (stageRef.current !== "ready") return;
    if (usesTouchGestures(e)) {
      touchpad.onPointerUpOrCancel(e.pointerId, e.type !== "pointerup");
      return;
    }
    const button = pressedMouseButtonsRef.current.get(e.pointerId);
    if (button === undefined) return;
    pressedMouseButtonsRef.current.delete(e.pointerId);
    e.preventDefault();
    cancelPendingMouseMove();
    const pt = (e.type === "pointerup" && resolvePointerCoords(e.clientX, e.clientY))
      || lastRemotePointRef.current;
    lastRemotePointRef.current = pt;
    const cmd = buildMouseButtonCmd(button, false, pt.x, pt.y, extractEventModifiers(e, swapCmdCtrl));
    if (cmd) sendWsJson(cmd);
  }

  const cancelGesture = useCallback(() => touchpad.reset(), [touchpad]);

  const handleToggleTouchpadMode = () => {
    touchpad.reset();
    setTouchpadMode(!touchpadMode);
    if (!mobile && !touchpadMode) setMobileBarOpen(true);
  };

  return {
    disconnect,
    resetCursor,
    clearCursorPosition: () => { remoteCursorPosRef.current = null; },
    disableTouchpad,
    handleCursor,
    handleCursorPacket,
    cursor: cursorEmbedded ? "none" : activeCursor?.cssCursor ?? "default",
    showCursor: touchpadMode && !cursorEmbedded && stage === "ready" && space.width > 0 && space.height > 0,
    activeCursor,
    dragLocked,
    cancelGesture,
    nativeScroll,
    mainRef,
    stageBoxRef,
    cursorRef,
    rippleRef,
    click: (button: 0 | 2) => touchpad.click(button, gesture()),
    scroll: (dy: number) => {
      const cmd = buildMouseWheelCmd(0, dy * 3, 0, [], wheelAccumRef.current);
      if (cmd) sendWsJson(cmd);
    },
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
      onResetZoom: () => applyView(initialViewport),
    },
  };
}
