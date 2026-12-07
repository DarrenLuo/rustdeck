import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Keyboard, ShieldAlert, X } from "lucide-react";
import { getStoredToken } from "../api/client";
import {
  buildRemoteWsUrl,
  createRemoteTicket,
  type RemoteDisplayInfo,
  type RemotePeerInfo,
  type RemoteQuality,
  type RemoteServerEvent,
  type RemoteTicketResponse,
} from "../api/remote";
import { RemoteClipboardDrawer } from "../components/remote/RemoteClipboardDrawer";
import {
  RemoteHud,
  type RemoteScaleMode,
  type RemoteSessionStage,
} from "../components/remote/RemoteHud";
import { RemoteOverlays } from "../components/remote/RemoteOverlays";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import {
  parseCursorBinaryPacket,
  probeBrowserDecoder,
  RemoteVideoEngine,
  type DecodedVideoStats,
  type DecoderMode,
} from "../remote/decoder";
import {
  buildKeyEventCmd,
  buildMouseButtonCmd,
  buildMouseMoveCmd,
  buildMouseWheelCmd,
  buildReleaseAllModifiers,
  buildReleasePressedCodes,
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
} from "../remote/input";
import { cleanDeviceId, copyToClipboard, formatRustDeskId } from "../utils/format";

interface RemoteSessionPageProps {
  deviceId: string;
  onExitToConsole: () => void;
}

type KeyboardLockNav = Navigator & {
  keyboard?: { lock?: (keys?: string[]) => Promise<void>; unlock?: () => void };
};

export default function RemoteSessionPage({
  deviceId,
  onExitToConsole,
}: RemoteSessionPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();

  // Keep latest i18n/toast callbacks in refs so switching language in another tab
  // never tears down an active Web Remote session.
  const tRef = useRef(t);
  tRef.current = t;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;

  const normalizedId = useMemo(() => cleanDeviceId(deviceId), [deviceId]);
  const macClient = useMemo(() => isMacBrowser(), []);

  const [sessionNonce, setSessionNonce] = useState(0);
  const [stage, setStage] = useState<RemoteSessionStage>("probing");
  const [decoderMode, setDecoderMode] = useState<DecoderMode>("webcodecs");
  const [transport, setTransport] = useState<"direct" | "relay" | null>(null);
  const [ticketInfo, setTicketInfo] = useState<RemoteTicketResponse | null>(null);
  const [peerInfo, setPeerInfo] = useState<RemotePeerInfo | null>(null);
  const [currentDisplay, setCurrentDisplay] = useState(0);
  const [videoSize, setVideoSize] = useState({ width: 0, height: 0 });
  const [hasVideoFrame, setHasVideoFrame] = useState(false);

  // Auth prompts
  const [authReason, setAuthReason] = useState<"password_needed" | "wrong_password">(
    "password_needed",
  );
  const [authMessage, setAuthMessage] = useState("");
  const [authPassword, setAuthPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [auth2faCode, setAuth2faCode] = useState("");
  const [auth2faMessage, setAuth2faMessage] = useState("");
  const [authSubmitting, setAuthSubmitting] = useState(false);

  // End / Error state
  const [endReason, setEndReason] = useState("");

  // Controls & HUD state
  const [quality, setQuality] = useState<RemoteQuality>("balanced");
  const [scaleMode, setScaleMode] = useState<RemoteScaleMode>("fit");
  const [keyInputMode, setKeyInputMode] = useState<KeyboardInputMode>("map");
  const [rttMs, setRttMs] = useState<number | null>(null);
  const [stats, setStats] = useState<DecodedVideoStats>({
    fps: 0,
    codec: "",
    width: 0,
    height: 0,
    mode: "webcodecs",
  });
  const [uacActive, setUacActive] = useState(false);
  const [httpHintDismissed, setHttpHintDismissed] = useState(false);
  const [isFullscreen, setIsFullscreen] = useState(false);
  const [hudPinned, setHudPinned] = useState(false);
  const [hudVisible, setHudVisible] = useState(true);
  const [shortcutMenuOpen, setShortcutMenuOpen] = useState(false);
  const [qualityMenuOpen, setQualityMenuOpen] = useState(false);
  const [displayMenuOpen, setDisplayMenuOpen] = useState(false);
  const [clipboardOpen, setClipboardOpen] = useState(false);
  const [remoteClipboard, setRemoteClipboard] = useState("");
  const [localClipboardDraft, setLocalClipboardDraft] = useState("");
  const [copiedRemoteClip, setCopiedRemoteClip] = useState(false);
  const [activeCursorCss, setActiveCursorCss] = useState<string>("default");

  // Mutable refs for hot paths (zero React re-renders per frame/mouse move)
  const wsRef = useRef<WebSocket | null>(null);
  const engineRef = useRef<RemoteVideoEngine | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const imeInputRef = useRef<HTMLInputElement | null>(null);
  const pressedCodesRef = useRef<Set<string>>(new Set());
  const isComposingRef = useRef(false);
  const compositionEndAtRef = useRef(0);
  const cursorCacheRef = useRef<Map<string, string>>(new Map());
  const pendingMoveRef = useRef<{ x: number; y: number } | null>(null);
  const moveRafRef = useRef<number | null>(null);
  const wheelAccumRef = useRef<WheelAccumulator>({ x: 0, y: 0 });
  const hudHideTimerRef = useRef<number | null>(null);
  const stageRef = useRef<RemoteSessionStage>(stage);
  const qualityRef = useRef<RemoteQuality>(quality);
  const currentDisplayRef = useRef<number>(currentDisplay);
  const peerInfoRef = useRef<RemotePeerInfo | null>(peerInfo);
  const videoSizeRef = useRef(videoSize);
  const hudPinnedRef = useRef(hudPinned);
  const anyMenuOpenRef = useRef(false);

  stageRef.current = stage;
  qualityRef.current = quality;
  currentDisplayRef.current = currentDisplay;
  peerInfoRef.current = peerInfo;
  videoSizeRef.current = videoSize;
  hudPinnedRef.current = hudPinned;
  anyMenuOpenRef.current =
    shortcutMenuOpen || qualityMenuOpen || displayMenuOpen || clipboardOpen;

  const displayName =
    peerInfo?.hostname ||
    ticketInfo?.hostname ||
    formatRustDeskId(normalizedId);

  const activeDisplayInfo: RemoteDisplayInfo | undefined = useMemo(() => {
    const displays = peerInfo?.displays;
    if (!displays || displays.length === 0) return undefined;
    return displays[currentDisplay] ?? displays[0];
  }, [peerInfo, currentDisplay]);

  // Update browser tab title dynamically
  useEffect(() => {
    const prevTitle = document.title;
    document.title = `${displayName} — ${t("remote.page.title")} | RustDeck`;
    return () => {
      document.title = prevTitle;
    };
  }, [displayName, t]);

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

  const sendWsJson = useCallback((payload: unknown) => {
    const ws = wsRef.current;
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify(payload));
    }
  }, []);

  // Auto-hide HUD scheduling
  const scheduleHudHide = useCallback(() => {
    if (hudHideTimerRef.current !== null) {
      window.clearTimeout(hudHideTimerRef.current);
      hudHideTimerRef.current = null;
    }
    if (hudPinnedRef.current || anyMenuOpenRef.current || stageRef.current !== "ready") {
      setHudVisible(true);
      return;
    }
    hudHideTimerRef.current = window.setTimeout(() => {
      if (!hudPinnedRef.current && !anyMenuOpenRef.current && stageRef.current === "ready") {
        setHudVisible(false);
      }
    }, 3200);
  }, []);

  const revealHud = useCallback(() => {
    setHudVisible(true);
    scheduleHudHide();
  }, [scheduleHudHide]);

  useEffect(() => {
    if (stage === "ready") {
      scheduleHudHide();
    } else {
      setHudVisible(true);
    }
    return () => {
      if (hudHideTimerRef.current !== null) {
        window.clearTimeout(hudHideTimerRef.current);
        hudHideTimerRef.current = null;
      }
    };
  }, [
    stage,
    hudPinned,
    shortcutMenuOpen,
    qualityMenuOpen,
    displayMenuOpen,
    clipboardOpen,
    scheduleHudHide,
  ]);

  // Attach canvas/video ref whenever decoderMode or stage changes
  useEffect(() => {
    const engine = engineRef.current;
    if (!engine) return;
    engine.attachCanvas(decoderMode === "webcodecs" ? canvasRef.current : null);
    engine.attachVideo(decoderMode === "mse" ? videoRef.current : null);
  }, [decoderMode, stage]);

  // Stall recovery watchdog: if ready without a decoded frame (initial or after display switch),
  // proactively ask peer for a fresh keyframe at 2.5s and 6s.
  useEffect(() => {
    if (stage !== "ready" || hasVideoFrame) return;
    const t1 = window.setTimeout(() => {
      sendWsJson({ type: "refresh_video", display: currentDisplayRef.current });
    }, 2500);
    const t2 = window.setTimeout(() => {
      sendWsJson({ type: "refresh_video", display: currentDisplayRef.current });
    }, 6000);
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(t2);
    };
  }, [stage, hasVideoFrame, currentDisplay, sendWsJson]);

  // Refresh keyframe and live-edge sync cleanly when tab returns from background
  useEffect(() => {
    const onVisChange = () => {
      if (!document.hidden && stageRef.current === "ready") {
        engineRef.current?.notifyTabVisible();
      }
    };
    document.addEventListener("visibilitychange", onVisChange);
    return () => document.removeEventListener("visibilitychange", onVisChange);
  }, []);

  // Main WebSocket + Decoder lifecycle (intentionally independent of `t` / `showToast`)
  useEffect(() => {
    let cancelled = false;

    const cleanup = () => {
      if (moveRafRef.current !== null) {
        cancelAnimationFrame(moveRafRef.current);
        moveRafRef.current = null;
      }
      pendingMoveRef.current = null;
      if (wsRef.current) {
        const ws = wsRef.current;
        wsRef.current = null;
        if (ws.readyState === WebSocket.OPEN) {
          try {
            ws.send(JSON.stringify({ type: "disconnect" }));
          } catch {
            // Ignore
          }
        }
        try {
          ws.close(1000, "client cleanup");
        } catch {
          // Ignore
        }
      }
      if (engineRef.current) {
        engineRef.current.destroy();
        engineRef.current = null;
      }
    };

    const start = async () => {
      cleanup();
      cursorCacheRef.current.clear();
      setActiveCursorCss("default");
      setPeerInfo(null);
      setTransport(null);
      setRttMs(null);
      setHasVideoFrame(false);
      setVideoSize({ width: 0, height: 0 });
      setUacActive(false);
      setAuthMessage("");
      setAuth2faMessage("");
      setEndReason("");
      setAuthSubmitting(false);
      setStage("probing");

      if (!normalizedId) {
        setEndReason(tRef.current("remote.error.invalidDevice"));
        setStage("error");
        return;
      }

      if (!getStoredToken()) {
        setEndReason(tRef.current("remote.error.notLoggedIn"));
        setStage("error");
        return;
      }

      const probe = await probeBrowserDecoder();
      if (cancelled) return;
      setDecoderMode(probe.mode);

      if (probe.mode === "unsupported") {
        setEndReason(tRef.current("remote.error.unsupportedDecoder"));
        setStage("error");
        return;
      }

      let ticket: RemoteTicketResponse;
      try {
        ticket = await createRemoteTicket(normalizedId);
      } catch (err) {
        if (cancelled) return;
        setEndReason(
          err instanceof Error ? err.message : tRef.current("remote.error.connectionLost"),
        );
        setStage("error");
        return;
      }
      if (cancelled) return;
      setTicketInfo(ticket);
      setStage("connecting");

      const engine = new RemoteVideoEngine(probe.mode, {
        onStats: (s) => {
          if (!cancelled) setStats(s);
        },
        onResolution: (width, height) => {
          if (!cancelled) {
            setVideoSize({ width, height });
          }
        },
        onFrameDecoded: () => {
          if (!cancelled) {
            setHasVideoFrame(true);
          }
        },
        onRequestKeyframe: () => {
          sendWsJson({ type: "refresh_video", display: currentDisplayRef.current });
        },
        onError: (msg) => {
          if (!cancelled) {
            showToastRef.current(msg, "error");
          }
        },
      });
      engine.attachCanvas(probe.mode === "webcodecs" ? canvasRef.current : null);
      engine.attachVideo(probe.mode === "mse" ? videoRef.current : null);
      engineRef.current = engine;

      const ws = new WebSocket(buildRemoteWsUrl(ticket.ticket));
      ws.binaryType = "arraybuffer";
      wsRef.current = ws;

      ws.onopen = () => {
        if (cancelled) return;
        ws.send(
          JSON.stringify({
            type: "hello",
            decoding: probe.decoding,
            quality: qualityRef.current,
            use_saved_password: ticket.has_saved_password,
          }),
        );
      };

      ws.onmessage = (evt) => {
        if (cancelled) return;
        if (evt.data instanceof ArrayBuffer) {
          if (evt.data.byteLength === 0) return;
          const kind = new Uint8Array(evt.data, 0, 1)[0];
          if (kind === 0x01) {
            engine.feedVideoPacket(evt.data);
          } else if (kind === 0x02) {
            const parsed = parseCursorBinaryPacket(evt.data);
            if (parsed) {
              const cache = cursorCacheRef.current;
              if (cache.size >= 64) {
                const oldestKey = cache.keys().next().value;
                if (oldestKey !== undefined) cache.delete(oldestKey);
              }
              cache.set(parsed.id, parsed.cssCursor);
              setActiveCursorCss(parsed.cssCursor);
            }
          }
          return;
        }

        if (typeof evt.data !== "string") return;
        let msg: RemoteServerEvent;
        try {
          msg = JSON.parse(evt.data) as RemoteServerEvent;
        } catch {
          return;
        }

        switch (msg.type) {
          case "status":
            if (msg.transport) setTransport(msg.transport);
            setStage(msg.stage === "handshaking" ? "handshaking" : "connecting");
            break;
          case "auth_required":
            setAuthSubmitting(false);
            setAuthReason(msg.reason);
            setAuthMessage(msg.message ?? "");
            setStage("auth_required");
            break;
          case "auth_waiting_accept":
            setAuthSubmitting(false);
            setStage("auth_waiting_accept");
            break;
          case "auth_2fa_required":
            setAuthSubmitting(false);
            setAuth2faMessage(msg.message ?? "");
            setStage("auth_2fa_required");
            break;
          case "ready": {
            setAuthSubmitting(false);
            setTransport(msg.transport);
            setPeerInfo(msg.peer_info);
            const cur = msg.peer_info.current_display ?? 0;
            setCurrentDisplay(cur);
            engine.setExpectedDisplay(cur);
            const d = msg.peer_info.displays?.[cur] ?? msg.peer_info.displays?.[0];
            if (d && d.width > 0 && d.height > 0) {
              engine.setExpectedDisplaySize(d.width, d.height);
              setVideoSize({ width: d.width, height: d.height });
            }
            setStage("ready");
            break;
          }
          case "peer_info":
            setPeerInfo(msg.peer_info);
            break;
          case "display_changed": {
            const nextIdx = msg.display.display;
            const changed = nextIdx !== currentDisplayRef.current;
            setCurrentDisplay(nextIdx);
            engine.setExpectedDisplay(nextIdx);
            if (msg.display.width > 0 && msg.display.height > 0) {
              engine.setExpectedDisplaySize(msg.display.width, msg.display.height);
              setVideoSize({ width: msg.display.width, height: msg.display.height });
            }
            // Keep peerInfo.displays[idx] geometry in sync so pointer coordinates stay exact
            setPeerInfo((prev) => {
              if (!prev) return prev;
              const nextDisplays = prev.displays.slice();
              const existing = nextDisplays[nextIdx];
              if (existing) {
                nextDisplays[nextIdx] = {
                  ...existing,
                  x: msg.display.x,
                  y: msg.display.y,
                  width: msg.display.width > 0 ? msg.display.width : existing.width,
                  height: msg.display.height > 0 ? msg.display.height : existing.height,
                  cursor_embedded: msg.display.cursor_embedded,
                };
              }
              return { ...prev, current_display: nextIdx, displays: nextDisplays };
            });
            if (changed) {
              setHasVideoFrame(false);
              engine.resetForDisplaySwitch();
            }
            break;
          }
          case "clipboard":
            setRemoteClipboard(msg.text);
            if (window.isSecureContext && navigator.clipboard?.writeText) {
              void navigator.clipboard.writeText(msg.text).catch(() => {});
            }
            break;
          case "cursor_id": {
            const cached = cursorCacheRef.current.get(msg.id);
            if (cached) setActiveCursorCss(cached);
            break;
          }
          case "rtt":
            setRttMs(msg.rtt_ms);
            break;
          case "uac":
            setUacActive(msg.active);
            break;
          case "privacy_mode":
            if (msg.state === 4 || msg.state === 2) {
              showToastRef.current(tRef.current("remote.notice.privacyOn"), "info");
            } else if (msg.state === 8 || msg.state === 9) {
              showToastRef.current(tRef.current("remote.notice.privacyOff"), "info");
            }
            break;
          case "notice":
            if (msg.text || msg.title) {
              showToastRef.current(
                msg.title ? `${msg.title}: ${msg.text}` : msg.text,
                msg.msgtype === "error" ? "error" : "info",
              );
            }
            break;
          case "closed":
            setEndReason(msg.reason || tRef.current("remote.closed.defaultReason"));
            setStage("closed");
            break;
          case "error":
            setEndReason(msg.message || tRef.current("remote.error.connectionLost"));
            setStage("error");
            break;
        }
      };

      ws.onerror = () => {
        if (cancelled) return;
        if (stageRef.current !== "closed" && stageRef.current !== "error") {
          setEndReason(tRef.current("remote.error.connectionLost"));
          setStage("error");
        }
      };

      ws.onclose = () => {
        if (cancelled) return;
        if (stageRef.current !== "closed" && stageRef.current !== "error") {
          setEndReason(tRef.current("remote.closed.defaultReason"));
          setStage("closed");
        }
      };
    };

    void start();

    const onBeforeUnload = () => {
      if (wsRef.current && wsRef.current.readyState === WebSocket.OPEN) {
        try {
          wsRef.current.send(JSON.stringify({ type: "disconnect" }));
          wsRef.current.close(1000, "tab closed");
        } catch {
          // Ignore
        }
      }
    };
    window.addEventListener("beforeunload", onBeforeUnload);

    return () => {
      cancelled = true;
      window.removeEventListener("beforeunload", onBeforeUnload);
      cleanup();
    };
  }, [normalizedId, sessionNonce, sendWsJson]);

  const targetPlatform = useMemo(
    () => normalizeTargetPlatform(peerInfo?.platform || ticketInfo?.platform),
    [peerInfo?.platform, ticketInfo?.platform],
  );

  // Global keyboard & window-blur forwarding while streaming
  useEffect(() => {
    if (stage !== "ready") return;

    const shouldSkipKeyCapture = (target: EventTarget | null): boolean => {
      if (clipboardOpen) return true;
      if (!(target instanceof HTMLElement)) return false;
      if (target === imeInputRef.current) return false;
      const tag = target.tagName;
      return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || target.isContentEditable;
    };

    const onKeyDown = (e: KeyboardEvent) => {
      // Close open local HUD menus / clipboard drawer on Escape before forwarding to remote
      if (e.key === "Escape") {
        if (shortcutMenuOpen || qualityMenuOpen || displayMenuOpen || clipboardOpen) {
          e.preventDefault();
          e.stopPropagation();
          setShortcutMenuOpen(false);
          setQualityMenuOpen(false);
          setDisplayMenuOpen(false);
          setClipboardOpen(false);
          return;
        }
      }

      if (shouldSkipKeyCapture(e.target)) return;
      if (
        keyInputMode === "text" &&
        (isComposingRef.current ||
          e.isComposing ||
          performance.now() - compositionEndAtRef.current < 50)
      ) {
        return;
      }
      const cmd = buildKeyEventCmd(e, true, keyInputMode, targetPlatform);
      if (!cmd) return;
      e.preventDefault();
      e.stopPropagation();
      if (e.code) pressedCodesRef.current.add(e.code);
      sendWsJson(cmd);

      // macOS browsers omit keyup on CapsLock toggle — send synthetic keyup immediately
      if (macClient && e.code === "CapsLock") {
        pressedCodesRef.current.delete("CapsLock");
        const upCmd = buildKeyEventCmd(e, false, keyInputMode, targetPlatform);
        if (upCmd) sendWsJson(upCmd);
      }
    };

    const onKeyUp = (e: KeyboardEvent) => {
      if (shouldSkipKeyCapture(e.target)) return;
      if (
        keyInputMode === "text" &&
        (isComposingRef.current ||
          e.isComposing ||
          performance.now() - compositionEndAtRef.current < 60)
      ) {
        return;
      }
      if (e.code) pressedCodesRef.current.delete(e.code);
      const cmd = buildKeyEventCmd(e, false, keyInputMode, targetPlatform);
      if (cmd) {
        e.preventDefault();
        e.stopPropagation();
        sendWsJson(cmd);
      }

      // macOS swallows keyup for non-modifier keys pressed while Meta (Cmd) was held
      if (macClient && (e.code === "MetaLeft" || e.code === "MetaRight")) {
        const stuckNonMods: string[] = [];
        for (const code of pressedCodesRef.current) {
          if (!isModifierCode(code)) {
            stuckNonMods.push(code);
          }
        }
        for (const code of stuckNonMods) {
          pressedCodesRef.current.delete(code);
        }
        for (const rel of buildReleasePressedCodes(stuckNonMods, targetPlatform)) {
          sendWsJson(rel);
        }
      }
    };

    const onBlur = () => {
      const held = Array.from(pressedCodesRef.current);
      pressedCodesRef.current.clear();
      for (const cmd of buildReleasePressedCodes(held, targetPlatform)) {
        sendWsJson(cmd);
      }
      for (const cmd of buildReleaseAllModifiers()) {
        sendWsJson(cmd);
      }
    };

    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("keyup", onKeyUp, true);
    window.addEventListener("blur", onBlur);
    return () => {
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("keyup", onKeyUp, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [
    stage,
    clipboardOpen,
    shortcutMenuOpen,
    qualityMenuOpen,
    displayMenuOpen,
    keyInputMode,
    targetPlatform,
    macClient,
    sendWsJson,
  ]);

  // Native non-passive wheel listener on active video surface (fixes passive-listener preventDefault)
  useEffect(() => {
    const el: HTMLElement | null =
      decoderMode === "webcodecs" ? canvasRef.current : videoRef.current;
    if (!el) return;

    const onWheel = (e: WheelEvent) => {
      if (stageRef.current !== "ready") return;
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
  }, [decoderMode, stage, sendWsJson]);

  // Pointer handlers on the video surface
  const resolvePointerCoords = useCallback(
    (clientX: number, clientY: number, el: HTMLElement): { x: number; y: number } | null => {
      const rect = el.getBoundingClientRect();
      const displays = peerInfoRef.current?.displays;
      const disp = displays?.[currentDisplayRef.current] ?? displays?.[0];
      return mapClientPointToRemote(
        clientX,
        clientY,
        rect,
        videoSizeRef.current.width,
        videoSizeRef.current.height,
        disp,
      );
    },
    [],
  );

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

  const handleSurfacePointerMove = useCallback(
    (e: ReactPointerEvent<HTMLElement>) => {
      if (!e.isPrimary) return;
      if (e.clientY <= 18 && !hudVisible) {
        revealHud();
      }
      if (stageRef.current !== "ready") return;
      const pt = resolvePointerCoords(e.clientX, e.clientY, e.currentTarget);
      if (!pt) return;
      pendingMoveRef.current = pt;
      if (moveRafRef.current === null) {
        moveRafRef.current = requestAnimationFrame(flushPendingMouseMove);
      }
    },
    [hudVisible, revealHud, resolvePointerCoords, flushPendingMouseMove],
  );

  const handleSurfacePointerDown = useCallback(
    (e: ReactPointerEvent<HTMLElement>) => {
      if (!e.isPrimary || stageRef.current !== "ready") return;
      e.preventDefault();
      setShortcutMenuOpen(false);
      setQualityMenuOpen(false);
      setDisplayMenuOpen(false);

      if (!clipboardOpen) {
        if (keyInputMode === "text") {
          imeInputRef.current?.focus({ preventScroll: true });
        } else if (document.activeElement instanceof HTMLElement) {
          document.activeElement.blur();
        }
      }

      try {
        e.currentTarget.setPointerCapture(e.pointerId);
      } catch {
        // Ignore
      }

      cancelPendingMouseMove();
      const pt = resolvePointerCoords(e.clientX, e.clientY, e.currentTarget);
      if (!pt) return;
      sendWsJson(buildMouseMoveCmd(pt.x, pt.y));
      const cmd = buildMouseButtonCmd(
        e.button,
        true,
        pt.x,
        pt.y,
        extractEventModifiers(e),
      );
      if (cmd) sendWsJson(cmd);
    },
    [clipboardOpen, keyInputMode, cancelPendingMouseMove, resolvePointerCoords, sendWsJson],
  );

  const releasePointerButton = useCallback(
    (e: ReactPointerEvent<HTMLElement>) => {
      if (!e.isPrimary || stageRef.current !== "ready") return;
      e.preventDefault();
      try {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId);
        }
      } catch {
        // Ignore
      }
      cancelPendingMouseMove();
      const pt = resolvePointerCoords(e.clientX, e.clientY, e.currentTarget);
      if (!pt) return;
      const cmd = buildMouseButtonCmd(
        e.button,
        false,
        pt.x,
        pt.y,
        extractEventModifiers(e),
      );
      if (cmd) sendWsJson(cmd);
    },
    [cancelPendingMouseMove, resolvePointerCoords, sendWsJson],
  );

  // Auth form handlers
  const handlePasswordSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!authPassword || authSubmitting) return;
    setAuthSubmitting(true);
    sendWsJson({ type: "auth", password: authPassword, request_approval: false });
  };

  const handleRequestApproval = () => {
    if (authSubmitting) return;
    setAuthSubmitting(true);
    sendWsJson({ type: "auth", request_approval: true });
  };

  const handle2faSubmit = (e: FormEvent) => {
    e.preventDefault();
    const code = auth2faCode.trim();
    if (!code || authSubmitting) return;
    setAuthSubmitting(true);
    sendWsJson({ type: "auth_2fa", code });
  };

  // Toolbar actions
  const handleQualityChange = (next: RemoteQuality) => {
    setQuality(next);
    setQualityMenuOpen(false);
    sendWsJson({ type: "set_quality", quality: next });
  };

  const handleSwitchDisplay = (idx: number) => {
    setDisplayMenuOpen(false);
    if (idx === currentDisplayRef.current) return;
    setCurrentDisplay(idx);
    setHasVideoFrame(false);
    const disp = peerInfoRef.current?.displays?.[idx];
    if (disp && disp.width > 0 && disp.height > 0) {
      engineRef.current?.setExpectedDisplaySize(disp.width, disp.height);
      setVideoSize({ width: disp.width, height: disp.height });
    }
    engineRef.current?.setExpectedDisplay(idx);
    engineRef.current?.resetForDisplaySwitch();
    sendWsJson({ type: "switch_display", display: idx });
  };

  const handleSendShortcut = (id: RemoteShortcutId) => {
    setShortcutMenuOpen(false);
    for (const cmd of buildShortcutSequence(id)) {
      sendWsJson(cmd);
    }
    if (keyInputMode === "text") {
      imeInputRef.current?.focus({ preventScroll: true });
    } else if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  };

  const handleRefreshVideo = () => {
    setShortcutMenuOpen(false);
    sendWsJson({ type: "refresh_video", display: currentDisplay });
  };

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
    const held = Array.from(pressedCodesRef.current);
    pressedCodesRef.current.clear();
    for (const cmd of buildReleasePressedCodes(held, targetPlatform)) {
      sendWsJson(cmd);
    }
    for (const cmd of buildReleaseAllModifiers()) {
      sendWsJson(cmd);
    }
    setKeyInputMode(next);
    if (next === "text") {
      window.setTimeout(() => imeInputRef.current?.focus({ preventScroll: true }), 20);
    } else if (document.activeElement instanceof HTMLElement) {
      document.activeElement.blur();
    }
  };

  const handleDisconnect = () => {
    sendWsJson({ type: "disconnect" });
    setEndReason(t("remote.closed.defaultReason"));
    setStage("closed");
    try {
      wsRef.current?.close(1000, "user disconnect");
    } catch {
      // Ignore
    }
  };

  const handleCopyRemoteClipboard = async () => {
    if (!remoteClipboard) return;
    const ok = await copyToClipboard(remoteClipboard);
    if (ok) {
      setCopiedRemoteClip(true);
      showToast(t("remote.clipboard.copiedLocal"), "success");
      window.setTimeout(() => setCopiedRemoteClip(false), 1600);
    }
  };

  const handlePushClipboard = () => {
    if (!localClipboardDraft) return;
    sendWsJson({ type: "clipboard", text: localClipboardDraft });
    showToast(t("remote.clipboard.sentToast"), "success");
  };

  const handleReadLocalClipboard = async () => {
    if (!navigator.clipboard?.readText) return;
    try {
      const txt = await navigator.clipboard.readText();
      if (txt) {
        setLocalClipboardDraft(txt);
      }
    } catch {
      // Ignore permission denial
    }
  };

  const displays = peerInfo?.displays ?? [];
  const surfaceStyle =
    scaleMode === "actual" && videoSize.width > 0 && videoSize.height > 0
      ? {
          width: `${videoSize.width}px`,
          height: `${videoSize.height}px`,
          cursor: activeCursorCss,
        }
      : { cursor: activeCursorCss };

  const surfaceClass =
    scaleMode === "fit"
      ? "h-full w-full object-contain touch-none select-none"
      : "block max-w-none touch-none select-none";

  const showImeBar = stage === "ready" && keyInputMode === "text" && !clipboardOpen;
  const showUacBanner = stage === "ready" && uacActive;

  return (
    <div className="fixed inset-0 flex flex-col overflow-hidden bg-slate-950 text-slate-100 select-none">
      <RemoteHud
        stage={stage}
        displayName={displayName}
        normalizedId={normalizedId}
        transport={transport}
        decoderMode={decoderMode}
        stats={stats}
        rttMs={rttMs}
        displays={displays}
        currentDisplay={currentDisplay}
        quality={quality}
        scaleMode={scaleMode}
        keyInputMode={keyInputMode}
        isFullscreen={isFullscreen}
        hudPinned={hudPinned}
        hudVisible={hudVisible}
        shortcutMenuOpen={shortcutMenuOpen}
        qualityMenuOpen={qualityMenuOpen}
        displayMenuOpen={displayMenuOpen}
        clipboardOpen={clipboardOpen}
        onRevealHud={revealHud}
        onHudMouseEnter={() => {
          if (hudHideTimerRef.current !== null) {
            window.clearTimeout(hudHideTimerRef.current);
            hudHideTimerRef.current = null;
          }
          setHudVisible(true);
        }}
        onHudMouseLeave={scheduleHudHide}
        onToggleDisplayMenu={() => {
          setDisplayMenuOpen((v) => !v);
          setQualityMenuOpen(false);
          setShortcutMenuOpen(false);
        }}
        onSwitchDisplay={handleSwitchDisplay}
        onToggleQualityMenu={() => {
          setQualityMenuOpen((v) => !v);
          setDisplayMenuOpen(false);
          setShortcutMenuOpen(false);
        }}
        onQualityChange={handleQualityChange}
        onToggleKeyInputMode={handleToggleKeyInputMode}
        onToggleScaleMode={() => setScaleMode((m) => (m === "fit" ? "actual" : "fit"))}
        onToggleShortcutMenu={() => {
          setShortcutMenuOpen((v) => !v);
          setQualityMenuOpen(false);
          setDisplayMenuOpen(false);
        }}
        onSendShortcut={handleSendShortcut}
        onRefreshVideo={handleRefreshVideo}
        onToggleClipboard={() => setClipboardOpen((v) => !v)}
        onToggleFullscreen={() => void handleToggleFullscreen()}
        onToggleHudPinned={() => setHudPinned((v) => !v)}
        onDisconnect={handleDisconnect}
        onExitToConsole={onExitToConsole}
      />

      {/* Shared bottom-center stack so UAC banner & Local IME bar never overlap */}
      {(showUacBanner || showImeBar) && (
        <div className="pointer-events-none fixed bottom-4 left-1/2 z-30 flex max-w-[92vw] -translate-x-1/2 flex-col items-center gap-2">
          {showUacBanner && (
            <div className="pointer-events-auto flex items-center gap-2 rounded-xl border border-amber-500/45 bg-slate-900/95 px-3.5 py-2 text-xs text-amber-200 shadow-xl backdrop-blur">
              <ShieldAlert className="h-4 w-4 shrink-0 text-amber-400" />
              <span>{t("remote.hud.uacBanner")}</span>
            </div>
          )}
          {showImeBar && (
            <div className="pointer-events-auto flex w-[420px] max-w-[90vw] items-center gap-2 rounded-xl border border-blue-500/40 bg-slate-900/95 px-3 py-2 text-xs shadow-2xl backdrop-blur-xl">
              <Keyboard className="h-4 w-4 shrink-0 text-blue-400" />
              <input
                ref={imeInputRef}
                type="text"
                autoComplete="off"
                autoCorrect="off"
                autoCapitalize="off"
                spellCheck={false}
                placeholder={t("remote.hud.imeBarPlaceholder")}
                className="w-full bg-transparent text-xs text-slate-100 placeholder-slate-400 focus:outline-none"
                onCompositionStart={() => {
                  isComposingRef.current = true;
                }}
                onCompositionEnd={(e) => {
                  isComposingRef.current = false;
                  compositionEndAtRef.current = performance.now();
                  const text = e.data || e.currentTarget.value;
                  e.currentTarget.value = "";
                  const cmd = buildTextSequenceCmd(text);
                  if (cmd) sendWsJson(cmd);
                }}
                onInput={(e) => {
                  if (!(e.nativeEvent as InputEvent).isComposing) {
                    e.currentTarget.value = "";
                  }
                }}
              />
            </div>
          )}
        </div>
      )}

      {/* Subtle HTTP MSE Compatibility Hint */}
      {stage === "ready" && decoderMode === "mse" && !httpHintDismissed && (
        <div className="fixed right-4 bottom-4 z-30 flex max-w-md items-center gap-2 rounded-xl border border-slate-700/80 bg-slate-900/92 px-3 py-2 text-xs text-slate-300 shadow-xl backdrop-blur">
          <span>{t("remote.hud.httpMseHint")}</span>
          <button
            type="button"
            onClick={() => setHttpHintDismissed(true)}
            aria-label={t("common.close")}
            className="rounded p-0.5 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {/* Bidirectional Text Clipboard Drawer */}
      {stage === "ready" && clipboardOpen && (
        <RemoteClipboardDrawer
          remoteClipboard={remoteClipboard}
          localClipboardDraft={localClipboardDraft}
          copiedRemoteClip={copiedRemoteClip}
          onChangeLocalDraft={setLocalClipboardDraft}
          onCopyRemote={() => void handleCopyRemoteClipboard()}
          onReadLocal={() => void handleReadLocalClipboard()}
          onPush={handlePushClipboard}
          onClose={() => setClipboardOpen(false)}
        />
      )}

      {/* Video Render Surface + Overlays */}
      <main
        className={`relative flex flex-1 ${
          scaleMode === "actual"
            ? "overflow-auto bg-black"
            : "items-center justify-center overflow-hidden bg-black"
        }`}
      >
        {decoderMode === "webcodecs" ? (
          <canvas
            ref={canvasRef}
            style={surfaceStyle}
            className={`${surfaceClass} ${stage === "ready" ? "opacity-100" : "opacity-0"}`}
            onContextMenu={(e) => e.preventDefault()}
            onPointerMove={handleSurfacePointerMove}
            onPointerDown={handleSurfacePointerDown}
            onPointerUp={releasePointerButton}
            onPointerCancel={releasePointerButton}
          />
        ) : (
          <video
            ref={videoRef}
            autoPlay
            muted
            playsInline
            style={surfaceStyle}
            className={`${surfaceClass} ${stage === "ready" ? "opacity-100" : "opacity-0"}`}
            onContextMenu={(e) => e.preventDefault()}
            onPointerMove={handleSurfacePointerMove}
            onPointerDown={handleSurfacePointerDown}
            onPointerUp={releasePointerButton}
            onPointerCancel={releasePointerButton}
          />
        )}

        <RemoteOverlays
          stage={stage}
          displayName={displayName}
          normalizedId={normalizedId}
          hasVideoFrame={hasVideoFrame}
          activeDisplayInfo={activeDisplayInfo}
          authReason={authReason}
          authMessage={authMessage}
          authPassword={authPassword}
          showPassword={showPassword}
          auth2faCode={auth2faCode}
          auth2faMessage={auth2faMessage}
          authSubmitting={authSubmitting}
          endReason={endReason}
          onAuthPasswordChange={setAuthPassword}
          onToggleShowPassword={() => setShowPassword((v) => !v)}
          onPasswordSubmit={handlePasswordSubmit}
          onRequestApproval={handleRequestApproval}
          onAuth2faCodeChange={setAuth2faCode}
          on2faSubmit={handle2faSubmit}
          onReconnect={() => setSessionNonce((n) => n + 1)}
          onDisconnect={handleDisconnect}
          onExitToConsole={onExitToConsole}
        />
      </main>
    </div>
  );
}
