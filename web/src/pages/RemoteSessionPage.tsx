import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type FormEvent,
  type PointerEvent as ReactPointerEvent,
  type WheelEvent as ReactWheelEvent,
} from "react";
import {
  AlertTriangle,
  ArrowLeft,
  Check,
  ChevronDown,
  Clipboard as ClipboardIcon,
  Command,
  Copy,
  Eye,
  EyeOff,
  Gauge,
  KeyRound,
  Keyboard,
  Loader2,
  Maximize2,
  Minimize2,
  Monitor,
  Pin,
  PinOff,
  PowerOff,
  RefreshCw,
  Send,
  ShieldAlert,
  SlidersHorizontal,
  Wifi,
  X,
} from "lucide-react";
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
  mapClientPointToRemote,
  normalizeTargetPlatform,
  type KeyboardInputMode,
  type RemoteShortcutId,
} from "../remote/input";
import { cleanDeviceId, copyToClipboard, formatRustDeskId } from "../utils/format";

type SessionStage =
  | "probing"
  | "connecting"
  | "handshaking"
  | "auth_required"
  | "auth_waiting_accept"
  | "auth_2fa_required"
  | "ready"
  | "closed"
  | "error";

type ScaleMode = "fit" | "actual";

interface RemoteSessionPageProps {
  deviceId: string;
  onExitToConsole: () => void;
}

export default function RemoteSessionPage({
  deviceId,
  onExitToConsole,
}: RemoteSessionPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();

  const normalizedId = useMemo(() => cleanDeviceId(deviceId), [deviceId]);

  const [sessionNonce, setSessionNonce] = useState(0);
  const [stage, setStage] = useState<SessionStage>("probing");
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
  const [authPassword, setAuthPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [auth2faCode, setAuth2faCode] = useState("");
  const [authSubmitting, setAuthSubmitting] = useState(false);

  // End / Error state
  const [endReason, setEndReason] = useState("");

  // Controls & HUD state
  const [quality, setQuality] = useState<RemoteQuality>("balanced");
  const [scaleMode, setScaleMode] = useState<ScaleMode>("fit");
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
  const hudHideTimerRef = useRef<number | null>(null);
  const stageRef = useRef<SessionStage>(stage);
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

  // Track fullscreen changes
  useEffect(() => {
    const onFsChange = () => {
      setIsFullscreen(Boolean(document.fullscreenElement));
    };
    document.addEventListener("fullscreenchange", onFsChange);
    return () => document.removeEventListener("fullscreenchange", onFsChange);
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
  }, [stage, hudPinned, shortcutMenuOpen, qualityMenuOpen, displayMenuOpen, clipboardOpen, scheduleHudHide]);

  // Attach canvas/video ref whenever decoderMode or stage changes
  useEffect(() => {
    const engine = engineRef.current;
    if (!engine) return;
    engine.attachCanvas(decoderMode === "webcodecs" ? canvasRef.current : null);
    engine.attachVideo(decoderMode === "mse" ? videoRef.current : null);
  }, [decoderMode, stage]);

  // Main WebSocket + Decoder lifecycle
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
      setEndReason("");
      setAuthSubmitting(false);
      setStage("probing");

      if (!normalizedId) {
        setEndReason(t("remote.error.invalidDevice"));
        setStage("error");
        return;
      }

      if (!getStoredToken()) {
        setEndReason(t("remote.error.notLoggedIn"));
        setStage("error");
        return;
      }

      const probe = await probeBrowserDecoder();
      if (cancelled) return;
      setDecoderMode(probe.mode);

      if (probe.mode === "unsupported") {
        setEndReason(t("remote.error.unsupportedDecoder"));
        setStage("error");
        return;
      }

      let ticket: RemoteTicketResponse;
      try {
        ticket = await createRemoteTicket(normalizedId);
      } catch (err) {
        if (cancelled) return;
        setEndReason(err instanceof Error ? err.message : t("remote.error.connectionLost"));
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
            setHasVideoFrame(true);
          }
        },
        onRequestKeyframe: () => {
          sendWsJson({ type: "refresh_video", display: currentDisplayRef.current });
        },
        onError: (msg) => {
          if (!cancelled) {
            showToast(msg, "error");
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
            setHasVideoFrame(true);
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
            setStage("auth_required");
            break;
          case "auth_waiting_accept":
            setAuthSubmitting(false);
            setStage("auth_waiting_accept");
            break;
          case "auth_2fa_required":
            setAuthSubmitting(false);
            setStage("auth_2fa_required");
            break;
          case "ready": {
            setAuthSubmitting(false);
            setTransport(msg.transport);
            setPeerInfo(msg.peer_info);
            const cur = msg.peer_info.current_display ?? 0;
            setCurrentDisplay(cur);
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
            setCurrentDisplay(msg.display.display);
            if (msg.display.width > 0 && msg.display.height > 0) {
              engine.setExpectedDisplaySize(msg.display.width, msg.display.height);
              setVideoSize({ width: msg.display.width, height: msg.display.height });
            }
            engine.resetForDisplaySwitch();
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
              showToast(t("remote.notice.privacyOn"), "info");
            } else if (msg.state === 8 || msg.state === 9) {
              showToast(t("remote.notice.privacyOff"), "info");
            }
            break;
          case "notice":
            if (msg.text || msg.title) {
              showToast(
                msg.title ? `${msg.title}: ${msg.text}` : msg.text,
                msg.msgtype === "error" ? "error" : "info",
              );
            }
            break;
          case "closed":
            setEndReason(msg.reason || t("remote.closed.defaultReason"));
            setStage("closed");
            break;
          case "error":
            setEndReason(msg.message || t("remote.error.connectionLost"));
            setStage("error");
            break;
        }
      };

      ws.onerror = () => {
        if (cancelled) return;
        if (stageRef.current !== "closed" && stageRef.current !== "error") {
          setEndReason(t("remote.error.connectionLost"));
          setStage("error");
        }
      };

      ws.onclose = () => {
        if (cancelled) return;
        if (stageRef.current !== "closed" && stageRef.current !== "error") {
          setEndReason(t("remote.closed.defaultReason"));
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
  }, [normalizedId, sessionNonce, sendWsJson, showToast, t]);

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
      if (!cmd) return;
      e.preventDefault();
      e.stopPropagation();
      sendWsJson(cmd);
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
  }, [stage, clipboardOpen, keyInputMode, targetPlatform, sendWsJson]);

  // Pointer & wheel handlers on the video surface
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
      if (stageRef.current !== "ready") return;
      e.preventDefault();
      setShortcutMenuOpen(false);
      setQualityMenuOpen(false);
      setDisplayMenuOpen(false);

      // In physical scancode (`map`) mode, blur any focused input/button so the
      // local OS IME stays disengaged and raw physical scancodes flow straight to the remote PC.
      // In `text` mode, focus the bottom-center IME input bar.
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

      const pt = resolvePointerCoords(e.clientX, e.clientY, e.currentTarget);
      if (!pt) return;
      // Ensure remote cursor is at click coordinates before pressing button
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
    [clipboardOpen, keyInputMode, resolvePointerCoords, sendWsJson],
  );

  const handleSurfacePointerUp = useCallback(
    (e: ReactPointerEvent<HTMLElement>) => {
      if (stageRef.current !== "ready") return;
      e.preventDefault();
      try {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId);
        }
      } catch {
        // Ignore
      }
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
    [resolvePointerCoords, sendWsJson],
  );

  const handleSurfaceWheel = useCallback(
    (e: ReactWheelEvent<HTMLElement>) => {
      if (stageRef.current !== "ready") return;
      e.preventDefault();
      const cmd = buildMouseWheelCmd(e.deltaX, e.deltaY);
      if (cmd) sendWsJson(cmd);
    },
    [sendWsJson],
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
    setCurrentDisplay(idx);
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
    const kb = (navigator as Navigator & {
      keyboard?: { lock?: (keys?: string[]) => Promise<void>; unlock?: () => void };
    }).keyboard;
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
    // Release any held keys cleanly before switching mode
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

  return (
    <div className="fixed inset-0 flex flex-col overflow-hidden bg-slate-950 text-slate-100 select-none">
      {/* Floating bottom-center Local IME bar — mounted ONLY in Local IME (`text`) mode */}
      {stage === "ready" && keyInputMode === "text" && !clipboardOpen && (
        <div className="fixed bottom-4 left-1/2 z-30 flex w-[420px] max-w-[90vw] -translate-x-1/2 items-center gap-2 rounded-xl border border-blue-500/40 bg-slate-900/92 px-3 py-2 text-xs shadow-2xl backdrop-blur-xl">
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

      {/* Top hover reveal strip when HUD is hidden */}
      {stage === "ready" && !hudVisible && (
        <div
          onMouseEnter={revealHud}
          onClick={revealHud}
          className="fixed top-0 left-1/2 z-40 flex h-5 w-40 -translate-x-1/2 cursor-pointer items-center justify-center rounded-b-lg border-x border-b border-slate-700/80 bg-slate-900/85 text-slate-400 shadow-lg backdrop-blur-md transition hover:h-6 hover:text-slate-100"
        >
          <ChevronDown className="h-3.5 w-3.5" />
        </div>
      )}

      {/* Floating Auto-Hiding Single-Line Top HUD */}
      <header
        onMouseEnter={() => {
          if (hudHideTimerRef.current !== null) {
            window.clearTimeout(hudHideTimerRef.current);
            hudHideTimerRef.current = null;
          }
          setHudVisible(true);
        }}
        onMouseLeave={scheduleHudHide}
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
              onClick={() => {
                setDisplayMenuOpen((v) => !v);
                setQualityMenuOpen(false);
                setShortcutMenuOpen(false);
              }}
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
                    onClick={() => handleSwitchDisplay(idx)}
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
              onClick={() => {
                setQualityMenuOpen((v) => !v);
                setDisplayMenuOpen(false);
                setShortcutMenuOpen(false);
              }}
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
                    onClick={() => handleQualityChange(q)}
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
        {stage === "ready" && (
          <button
            type="button"
            onClick={handleToggleKeyInputMode}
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
            onClick={() => setScaleMode((m) => (m === "fit" ? "actual" : "fit"))}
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
        {stage === "ready" && (
          <div className="relative shrink-0">
            <button
              type="button"
              onClick={() => {
                setShortcutMenuOpen((v) => !v);
                setQualityMenuOpen(false);
                setDisplayMenuOpen(false);
              }}
              className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 transition hover:bg-slate-700"
              title={t("remote.hud.shortcuts")}
            >
              <Command className="h-3.5 w-3.5 text-amber-300" />
              <span className="hidden xl:inline">{t("remote.hud.shortcuts")}</span>
            </button>
            {shortcutMenuOpen && (
              <div className="absolute top-full right-0 mt-1.5 w-56 rounded-xl border border-slate-700 bg-slate-900 p-1 shadow-2xl">
                <button
                  type="button"
                  onClick={() => handleSendShortcut("ctrl_alt_del")}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                >
                  {t("remote.hud.shortcutCtrlAltDel")}
                </button>
                <button
                  type="button"
                  onClick={() => handleSendShortcut("ctrl_shift_esc")}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                >
                  {t("remote.hud.shortcutTaskMgr")}
                </button>
                <button
                  type="button"
                  onClick={() => handleSendShortcut("win")}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                >
                  {t("remote.hud.shortcutWin")}
                </button>
                <button
                  type="button"
                  onClick={() => handleSendShortcut("alt_tab")}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                >
                  {t("remote.hud.shortcutAltTab")}
                </button>
                <button
                  type="button"
                  onClick={() => handleSendShortcut("lock_screen")}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-slate-200 hover:bg-slate-800"
                >
                  {t("remote.hud.shortcutLock")}
                </button>
                <div className="my-1 h-px bg-slate-800" />
                <button
                  type="button"
                  onClick={handleRefreshVideo}
                  className="flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-xs text-blue-300 hover:bg-slate-800"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  <span>{t("remote.hud.refreshVideo")}</span>
                </button>
              </div>
            )}
          </div>
        )}

        {/* Clipboard Drawer Toggle */}
        {stage === "ready" && (
          <button
            type="button"
            onClick={() => setClipboardOpen((v) => !v)}
            className={`inline-flex shrink-0 items-center gap-1 rounded-lg border px-2 py-1 transition ${
              clipboardOpen
                ? "border-blue-500/50 bg-blue-600/25 text-blue-200"
                : "border-slate-700 bg-slate-800/80 text-slate-200 hover:bg-slate-700"
            }`}
            title={t("remote.hud.clipboard")}
          >
            <ClipboardIcon className="h-3.5 w-3.5" />
            <span className="hidden xl:inline">{t("remote.hud.clipboard")}</span>
          </button>
        )}

        {/* Fullscreen Toggle */}
        <button
          type="button"
          onClick={() => void handleToggleFullscreen()}
          className="shrink-0 rounded-lg border border-slate-700 bg-slate-800/80 p-1.5 text-slate-300 transition hover:bg-slate-700 hover:text-white"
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
            onClick={() => setHudPinned((v) => !v)}
            className={`shrink-0 rounded-lg border p-1.5 transition ${
              hudPinned
                ? "border-blue-500/50 bg-blue-600/25 text-blue-200"
                : "border-slate-700 bg-slate-800/80 text-slate-300 hover:bg-slate-700"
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
            onClick={handleDisconnect}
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
            <span>{t("remote.page.backConsole")}</span>
          </button>
        )}
      </header>

      {/* UAC Elevation Banner */}
      {stage === "ready" && uacActive && (
        <div className="fixed bottom-4 left-1/2 z-30 flex -translate-x-1/2 items-center gap-2 rounded-xl border border-amber-500/40 bg-amber-950/90 px-3.5 py-2 text-xs text-amber-200 shadow-xl backdrop-blur">
          <ShieldAlert className="h-4 w-4 shrink-0 text-amber-400" />
          <span>{t("remote.hud.uacBanner")}</span>
        </div>
      )}

      {/* Subtle HTTP MSE Compatibility Hint */}
      {stage === "ready" && decoderMode === "mse" && !httpHintDismissed && (
        <div className="fixed right-4 bottom-4 z-30 flex max-w-md items-center gap-2 rounded-xl border border-slate-700/80 bg-slate-900/90 px-3 py-2 text-xs text-slate-300 shadow-xl backdrop-blur">
          <span>{t("remote.hud.httpMseHint")}</span>
          <button
            type="button"
            onClick={() => setHttpHintDismissed(true)}
            className="rounded p-0.5 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      )}

      {/* Bidirectional Text Clipboard Drawer */}
      {stage === "ready" && clipboardOpen && (
        <aside className="fixed top-16 right-4 z-40 w-[340px] max-w-[92vw] rounded-2xl border border-slate-700/80 bg-slate-900/95 p-4 shadow-2xl backdrop-blur-xl select-text">
          <div className="mb-3 flex items-center justify-between">
            <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
              <ClipboardIcon className="h-4 w-4 text-blue-400" />
              <span>{t("remote.clipboard.title")}</span>
            </div>
            <button
              type="button"
              onClick={() => setClipboardOpen(false)}
              className="rounded-lg p-1 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
            >
              <X className="h-4 w-4" />
            </button>
          </div>

          <div className="space-y-3">
            <div>
              <div className="mb-1 flex items-center justify-between text-xs text-slate-400">
                <span>{t("remote.clipboard.remoteLabel")}</span>
                <button
                  type="button"
                  disabled={!remoteClipboard}
                  onClick={() => void handleCopyRemoteClipboard()}
                  className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-blue-300 hover:bg-slate-800 disabled:opacity-40"
                >
                  {copiedRemoteClip ? (
                    <Check className="h-3 w-3 text-emerald-400" />
                  ) : (
                    <Copy className="h-3 w-3" />
                  )}
                  <span>{t("remote.clipboard.copyLocal")}</span>
                </button>
              </div>
              <div className="max-h-24 overflow-y-auto rounded-lg border border-slate-800 bg-slate-950/80 p-2 font-mono text-xs whitespace-pre-wrap break-all text-slate-300">
                {remoteClipboard || (
                  <span className="text-slate-500">{t("remote.clipboard.remoteEmpty")}</span>
                )}
              </div>
            </div>

            <div>
              <div className="mb-1 flex items-center justify-between text-xs text-slate-400">
                <span>{t("remote.clipboard.sendLabel")}</span>
                {typeof navigator !== "undefined" && Boolean(navigator.clipboard?.readText) && (
                  <button
                    type="button"
                    onClick={() => void handleReadLocalClipboard()}
                    className="rounded-md px-1.5 py-0.5 text-slate-300 hover:bg-slate-800"
                  >
                    {t("remote.clipboard.readLocal")}
                  </button>
                )}
              </div>
              <textarea
                rows={3}
                value={localClipboardDraft}
                onChange={(e) => setLocalClipboardDraft(e.target.value)}
                placeholder={t("remote.clipboard.sendPlaceholder")}
                className="w-full rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-2 text-xs text-slate-100 placeholder-slate-500 focus:border-blue-500 focus:outline-none"
              />
              <button
                type="button"
                disabled={!localClipboardDraft}
                onClick={handlePushClipboard}
                className="mt-2 inline-flex w-full items-center justify-center gap-1.5 rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white transition hover:bg-blue-500 disabled:opacity-40"
              >
                <Send className="h-3.5 w-3.5" />
                <span>{t("remote.clipboard.sendBtn")}</span>
              </button>
            </div>
          </div>
        </aside>
      )}

      {/* Video Render Surface */}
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
            onPointerUp={handleSurfacePointerUp}
            onWheel={handleSurfaceWheel}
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
            onPointerUp={handleSurfacePointerUp}
            onWheel={handleSurfaceWheel}
          />
        )}

        {/* Waiting for initial keyframe overlay */}
        {stage === "ready" && !hasVideoFrame && (
          <div className="pointer-events-none absolute inset-0 flex flex-col items-center justify-center gap-3 bg-slate-950/70 text-sm text-slate-300">
            <Loader2 className="h-7 w-7 animate-spin text-blue-400" />
            <span>{t("remote.stage.waitingFrame")}</span>
            {activeDisplayInfo && (
              <span className="font-mono text-xs text-slate-500">
                {activeDisplayInfo.width}×{activeDisplayInfo.height}
              </span>
            )}
          </div>
        )}

        {/* Connecting / Probing / Handshaking / Waiting Accept Overlays */}
        {(stage === "probing" ||
          stage === "connecting" ||
          stage === "handshaking" ||
          stage === "auth_waiting_accept") && (
          <div className="absolute inset-0 flex items-center justify-center bg-slate-950/90 p-6">
            <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900/90 p-7 text-center shadow-2xl">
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
              <div className="mt-5 flex justify-center">
                <button
                  type="button"
                  onClick={handleDisconnect}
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
          <div className="absolute inset-0 flex items-center justify-center bg-slate-950/90 p-6 select-text">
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

              {authReason === "wrong_password" && (
                <div className="mt-4 flex items-start gap-2 rounded-xl border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300">
                  <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
                  <span>{t("remote.auth.wrongPassword")}</span>
                </div>
              )}

              <form onSubmit={handlePasswordSubmit} className="mt-5 space-y-4">
                <div>
                  <label className="mb-1.5 block text-xs font-medium text-slate-300">
                    {t("remote.auth.passwordLabel")}
                  </label>
                  <div className="relative">
                    <input
                      type={showPassword ? "text" : "password"}
                      autoFocus
                      value={authPassword}
                      onChange={(e) => setAuthPassword(e.target.value)}
                      placeholder={t("remote.auth.passwordPlaceholder")}
                      className="w-full rounded-xl border border-slate-700 bg-slate-950 py-2.5 pr-10 pl-3.5 text-sm text-slate-100 placeholder-slate-500 focus:border-blue-500 focus:outline-none"
                    />
                    <button
                      type="button"
                      onClick={() => setShowPassword((v) => !v)}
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

              <button
                type="button"
                disabled={authSubmitting}
                onClick={handleRequestApproval}
                className="w-full rounded-xl border border-slate-700 bg-slate-800/80 px-4 py-2.5 text-xs font-medium text-slate-200 transition hover:bg-slate-700 disabled:opacity-50"
              >
                {t("remote.auth.requestApproval")}
              </button>
            </div>
          </div>
        )}

        {/* Remote Peer 2FA Prompt */}
        {stage === "auth_2fa_required" && (
          <div className="absolute inset-0 flex items-center justify-center bg-slate-950/90 p-6 select-text">
            <div className="w-full max-w-sm rounded-2xl border border-slate-800 bg-slate-900/95 p-6 shadow-2xl">
              <h2 className="text-base font-semibold text-slate-100">
                {t("remote.auth.2faTitle")}
              </h2>
              <p className="mt-1.5 text-xs text-slate-400">{t("remote.auth.2faDesc")}</p>
              <form onSubmit={handle2faSubmit} className="mt-4 space-y-4">
                <input
                  type="text"
                  inputMode="numeric"
                  autoFocus
                  maxLength={12}
                  value={auth2faCode}
                  onChange={(e) => setAuth2faCode(e.target.value)}
                  placeholder={t("remote.auth.2faPlaceholder")}
                  className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3.5 py-2.5 text-center font-mono text-lg tracking-widest text-slate-100 focus:border-blue-500 focus:outline-none"
                />
                <button
                  type="submit"
                  disabled={!auth2faCode.trim() || authSubmitting}
                  className="flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
                >
                  {authSubmitting && <Loader2 className="h-4 w-4 animate-spin" />}
                  <span>{t("remote.auth.2faSubmit")}</span>
                </button>
              </form>
            </div>
          </div>
        )}

        {/* Closed / Error Screen */}
        {(stage === "closed" || stage === "error") && (
          <div className="absolute inset-0 flex items-center justify-center bg-slate-950/92 p-6 select-text">
            <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900/95 p-7 text-center shadow-2xl">
              <div
                className={`mx-auto mb-4 flex h-12 w-12 items-center justify-center rounded-2xl ${
                  stage === "error"
                    ? "bg-rose-500/15 text-rose-400"
                    : "bg-slate-800 text-slate-300"
                }`}
              >
                {stage === "error" ? (
                  <AlertTriangle className="h-6 w-6" />
                ) : (
                  <PowerOff className="h-6 w-6" />
                )}
              </div>
              <h2 className="text-base font-semibold text-slate-100">
                {t("remote.closed.title")}
              </h2>
              <p className="mt-2 text-xs leading-relaxed text-slate-400">
                {endReason || t("remote.closed.defaultReason")}
              </p>
              <div className="mt-6 flex flex-wrap items-center justify-center gap-2.5">
                <button
                  type="button"
                  onClick={() => setSessionNonce((n) => n + 1)}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-4 py-2 text-xs font-medium text-white transition hover:bg-blue-500"
                >
                  <RefreshCw className="h-3.5 w-3.5" />
                  <span>{t("remote.page.reconnect")}</span>
                </button>
                <button
                  type="button"
                  onClick={onExitToConsole}
                  className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-4 py-2 text-xs font-medium text-slate-200 transition hover:bg-slate-700"
                >
                  <ArrowLeft className="h-3.5 w-3.5" />
                  <span>{t("remote.page.backConsole")}</span>
                </button>
              </div>
            </div>
          </div>
        )}
      </main>
    </div>
  );
}
