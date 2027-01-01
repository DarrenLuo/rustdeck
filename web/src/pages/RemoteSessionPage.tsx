import { useCallback, useEffect, useEffectEvent, useRef, useState, type FormEvent } from "react";
import { Keyboard, ShieldAlert, Upload, X } from "lucide-react";
import { ApiError, getStoredToken } from "../api/client";
import {
  buildRemoteWsUrl,
  isPeerTwoFactorChallenge,
  createRemoteTicket,
  openWebTerminalTab,
  type RemotePeerInfo,
  type RemoteQuality,
  type RemoteServerEvent,
  type RemoteTicketResponse,
} from "../api/remote";
import { MobileRemoteControls, useMobileViewport } from "../components/remote/MobileRemoteControls";
import { RemoteClipboardDrawer } from "../components/remote/RemoteClipboardDrawer";
import { RemoteFileDrawer } from "../components/remote/RemoteFileDrawer";
import {
  RemoteHud,
  type RemoteHudProps,
  type RemoteScaleMode,
  type RemoteSessionStage,
} from "../components/remote/RemoteHud";
import { RemoteMobileBar } from "../components/remote/RemoteMobileBar";
import {
  RemoteOverlays,
  type RemoteEndReasonCode,
} from "../components/remote/RemoteOverlays";
import { RemoteWatermark } from "../components/remote/RemoteWatermark";
import { useToast } from "../components/ToastProvider";
import { useI18n, type TranslationKey } from "../i18n";
import type { DecoderProbeResult } from "../remote/decoder";
import { useRemoteClipboard } from "../remote/useRemoteClipboard";
import { useRemoteFiles } from "../remote/useRemoteFiles";
import { useRemoteInput } from "../remote/useRemoteInput";
import { useRemoteMedia } from "../remote/useRemoteMedia";
import { cleanDeviceId, formatRustDeskId } from "../utils/format";

interface RemoteSessionPageProps {
  deviceId: string;
  guestTicket?: RemoteTicketResponse | null;
  onExitToConsole: () => void;
}

type HudMenu = "shortcut" | "quality" | "display";
const RECONNECT_DELAYS_SEC = [1, 2, 4, 8] as const;

export default function RemoteSessionPage({
  deviceId,
  guestTicket = null,
  onExitToConsole,
}: RemoteSessionPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const normalizedId = cleanDeviceId(deviceId);
  const isGuest = Boolean(guestTicket);
  const [sessionNonce, setSessionNonce] = useState(0);
  const [stage, setStage] = useState<RemoteSessionStage>("probing");
  const [transport, setTransport] = useState<"direct" | "relay" | null>(null);
  const [ticketInfo, setTicketInfo] = useState<RemoteTicketResponse | null>(null);
  const [peerInfo, setPeerInfo] = useState<RemotePeerInfo | null>(null);
  const [currentDisplay, setCurrentDisplay] = useState(0);
  const [routeReason, setRouteReason] = useState("");
  const [rttMs, setRttMs] = useState<number | null>(null);
  const [readOnly, setReadOnly] = useState<boolean>(() => Boolean(guestTicket?.read_only));
  const [allowFileTransfer, setAllowFileTransfer] = useState<boolean>(
    () => guestTicket?.allow_file_transfer !== false && !guestTicket?.read_only,
  );
  const [watermarkText, setWatermarkText] = useState(guestTicket?.watermark ?? null);
  const [expiresAt, setExpiresAt] = useState(guestTicket?.expires_at ?? null);

  // Auth prompts
  const [authReason, setAuthReason] = useState<"password_needed" | "wrong_password">(
    "password_needed",
  );
  const [authMessage, setAuthMessage] = useState("");
  const [authPassword, setAuthPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [rememberPassword, setRememberPassword] = useState(false);
  const [auth2faCode, setAuth2faCode] = useState("");
  const [auth2faMessage, setAuth2faMessage] = useState("");
  const [authSubmitting, setAuthSubmitting] = useState(false);
  const authPasswordRef = useRef<HTMLInputElement | null>(null);

  // End / Error / Reconnect state
  const [endReason, setEndReason] = useState("");
  const [endReasonCode, setEndReasonCode] = useState<RemoteEndReasonCode>(null);
  const [reconnectAttempt, setReconnectAttempt] = useState(0);
  const [reconnectSecondsLeft, setReconnectSecondsLeft] = useState(0);
  const teardownRef = useRef<(() => void) | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const wasReadyRef = useRef(false);
  const intentionalDisconnectRef = useRef(false);
  const reconnectAttemptRef = useRef(0);
  const reconnectTimerRef = useRef<number | null>(null);
  const reconnectCountdownRef = useRef<number | null>(null);
  const sessionPasswordRef = useRef<string | null>(null);
  const preferredDisplayRef = useRef<number | null>(null);
  const expiryWarned5mRef = useRef(false);
  const expiryWarned1mRef = useRef(false);

  // Controls & HUD state
  const [quality, setQuality] = useState<RemoteQuality>("balanced");
  const [scaleMode, setScaleMode] = useState<RemoteScaleMode>("fit");
  const [uacActive, setUacActive] = useState(false);
  const [httpHintDismissed, setHttpHintDismissed] = useState(false);
  const [hudPinned, setHudPinned] = useState(false);
  const [hudVisible, setHudVisible] = useState(true);
  const [privacyModeOn, setPrivacyModeOn] = useState(false);
  const [menu, setMenu] = useState<HudMenu | null>(null);
  const hudHideTimerRef = useRef<number | null>(null);
  const stageRef = useRef<RemoteSessionStage>(stage);
  const readOnlyRef = useRef(readOnly);

  // Socket callbacks can run back to back before React commits the next render.
  const transition = useCallback((next: RemoteSessionStage) => {
    stageRef.current = next;
    setStage(next);
  }, []);

  const updateReadOnly = useCallback((value: boolean) => {
    readOnlyRef.current = value;
    setReadOnly(value);
  }, []);

  const sendWsJson = useCallback((payload: unknown) => {
    const ws = wsRef.current;
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify(payload));
    }
  }, []);

  const displayName = peerInfo?.hostname || ticketInfo?.hostname || formatRustDeskId(normalizedId);
  const platform = peerInfo?.platform || ticketInfo?.platform || "";
  const displays = peerInfo?.displays ?? [];
  const activeDisplayInfo = displays[currentDisplay] ?? displays[0];
  const media = useRemoteMedia({ stage, stageRef, currentDisplay, sendWsJson });
  const clipboard = useRemoteClipboard({ wsRef, readOnlyRef, enabled: stage === "ready" && !readOnly });
  const files = useRemoteFiles({
    wsRef, sendWsJson, platform,
    canTransfer: stage === "ready" && !readOnly && allowFileTransfer,
    onOpen: clipboard.close,
  });
  const drawerOpen = files.isOpen || clipboard.open;
  const closeMenus = useCallback(() => setMenu(null), []);
  const dismissOverlays = useCallback(() => {
    closeMenus();
    clipboard.close();
    if (files.isOpen) files.close();
  }, [closeMenus, clipboard.close, files.isOpen, files.close]);

  const { isMobileViewport, portrait } = useMobileViewport();
  const [deckExpanded, setDeckExpanded] = useState(false);
  const input = useRemoteInput({
    mobile: isMobileViewport, scaleMode,
    stage, stageRef, readOnlyRef, sendWsJson, platform, currentDisplay, activeDisplayInfo,
    surface: media.surface,
    overlays: { menu, drawerOpen, closeMenus, dismiss: dismissOverlays },
  });

  // Update browser tab title dynamically
  useEffect(() => {
    const prevTitle = document.title;
    document.title = `${displayName} — ${t("remote.page.title")} | RustDeck`;
    return () => {
      document.title = prevTitle;
    };
  }, [displayName, t]);

  // Keep the HUD visible while pinned, interacting with menus, or outside a live session.
  const cancelHudHide = useCallback(() => {
    if (hudHideTimerRef.current !== null) {
      window.clearTimeout(hudHideTimerRef.current);
      hudHideTimerRef.current = null;
    }
  }, []);
  const scheduleHudHide = useCallback(() => {
    cancelHudHide();
    if (hudPinned || menu || drawerOpen || stage !== "ready") {
      setHudVisible(true);
      return;
    }
    hudHideTimerRef.current = window.setTimeout(() => setHudVisible(false), 3200);
  }, [cancelHudHide, hudPinned, menu, drawerOpen, stage]);

  function revealHud() {
    setHudVisible(true);
    scheduleHudHide();
  }

  useEffect(() => {
    scheduleHudHide();
    return cancelHudHide;
  }, [scheduleHudHide, cancelHudHide]);

  // Proactive toast warnings at 5m and 1m before share session auto-disconnects
  useEffect(() => {
    if (stage !== "ready" || !expiresAt) return;
    const check = () => {
      const left = expiresAt - Math.floor(Date.now() / 1000);
      if (left <= 60 && left > 0 && !expiryWarned1mRef.current) {
        expiryWarned1mRef.current = true;
        expiryWarned5mRef.current = true;
        showToast(t("remote.notice.shareExpiring1m"), "warning");
      } else if (left <= 300 && left > 60 && !expiryWarned5mRef.current) {
        expiryWarned5mRef.current = true;
        showToast(t("remote.notice.shareExpiring5m"), "warning");
      }
    };
    check();
    const id = window.setInterval(check, 10_000);
    return () => window.clearInterval(id);
  }, [stage, expiresAt, t, showToast]);

  const clearReconnectTimers = useCallback(() => {
    if (reconnectTimerRef.current !== null) {
      window.clearTimeout(reconnectTimerRef.current);
      reconnectTimerRef.current = null;
    }
    if (reconnectCountdownRef.current !== null) {
      window.clearInterval(reconnectCountdownRef.current);
      reconnectCountdownRef.current = null;
    }
  }, []);

  const handleFailure = useEffectEvent((fallbackStage: "closed" | "error", reason?: string) => {
    teardownRef.current?.();
    if (
      isGuest ||
      !wasReadyRef.current ||
      intentionalDisconnectRef.current ||
      reconnectAttemptRef.current >= RECONNECT_DELAYS_SEC.length
    ) {
      const defaultReason = fallbackStage === "closed" ? "remote.closed.defaultReason" : "remote.error.connectionLost";
      setEndReason(reason || t(defaultReason));
      transition(fallbackStage);
      return;
    }
    const delaySec = RECONNECT_DELAYS_SEC[reconnectAttemptRef.current];
    const nextAttempt = reconnectAttemptRef.current + 1;
    reconnectAttemptRef.current = nextAttempt;
    transition("reconnecting");
    setReconnectAttempt(nextAttempt);
    setReconnectSecondsLeft(delaySec);

    let remaining: number = delaySec;
    reconnectCountdownRef.current = window.setInterval(() => {
      remaining = Math.max(0, remaining - 1);
      setReconnectSecondsLeft(remaining);
    }, 1000);
    reconnectTimerRef.current = window.setTimeout(() => {
      clearReconnectTimers();
      if (!intentionalDisconnectRef.current) {
        setSessionNonce((n) => n + 1);
      }
    }, delaySec * 1000);
  });

  function handleReady(msg: Extract<RemoteServerEvent, { type: "ready" }>) {
    wasReadyRef.current = true;
    reconnectAttemptRef.current = 0;
    setReconnectAttempt(0);
    setAuthSubmitting(false);
    // Clear sensitive credential inputs from React state once authenticated
    setAuthPassword("");
    setAuth2faCode("");
    setShowPassword(false);
    setTransport(msg.transport);
    setRouteReason(msg.route_reason ?? "");
    setPeerInfo(msg.peer_info);
    const isReadOnly = typeof msg.read_only === "boolean" ? msg.read_only : readOnlyRef.current;
    if (typeof msg.read_only === "boolean") {
      updateReadOnly(msg.read_only);
      if (msg.read_only) {
        clipboard.close();
        input.disableTouchpad();
      }
    }
    if (typeof msg.allow_file_transfer === "boolean") setAllowFileTransfer(msg.allow_file_transfer);
    if (msg.watermark !== undefined) setWatermarkText(msg.watermark);
    if (msg.expires_at !== undefined) setExpiresAt(msg.expires_at);

    const displays = msg.peer_info.displays ?? [];
    const peerDisplay = msg.peer_info.current_display ?? 0;
    const preferred = preferredDisplayRef.current;
    const active = preferred !== null && preferred >= 0 && preferred < displays.length
      ? preferred : peerDisplay;
    setCurrentDisplay(active);
    media.setDisplay(active, displays[active] ?? displays[0]);
    if (active !== peerDisplay) sendWsJson({ type: "switch_display", display: active });

    transition("ready");
    files.onReady(isReadOnly, msg.allow_file_transfer !== false);
    if (msg.password_saved) {
      setRememberPassword(false);
      showToast(t("remote.auth.passwordSavedToast"), "success");
    }
  }

  function handleDisplayChanged({ display }: Extract<RemoteServerEvent, { type: "display_changed" }>) {
    const nextIdx = display.display;
    setCurrentDisplay(nextIdx);
    media.setDisplay(nextIdx, display);
    // Keep peerInfo.displays[idx] geometry in sync so pointer coordinates stay exact
    setPeerInfo((prev) => {
      if (!prev) return prev;
      const nextDisplays = prev.displays.slice();
      const existing = nextDisplays[nextIdx];
      if (existing) {
        nextDisplays[nextIdx] = {
          ...existing,
          x: display.x,
          y: display.y,
          width: display.width > 0 ? display.width : existing.width,
          height: display.height > 0 ? display.height : existing.height,
          cursor_embedded: display.cursor_embedded,
        };
      }
      return { ...prev, current_display: nextIdx, displays: nextDisplays };
    });
    if (nextIdx !== currentDisplay) {
      input.clearCursorPosition();
      media.resetForDisplaySwitch();
    }
  }

  function handleClosed(msg: Extract<RemoteServerEvent, { type: "closed" }>) {
    teardownRef.current?.();
    intentionalDisconnectRef.current = true;
    sessionPasswordRef.current = null;
    setAuthPassword("");
    setAuth2faCode("");
    setShowPassword(false);
    const rawReason = (msg.reason || "").trim();
    const lowerReason = rawReason.toLowerCase();
    let code: RemoteEndReasonCode = null;
    if (
      msg.reason_code === "admin_kicked" ||
      lowerReason.includes("administrator") ||
      lowerReason.includes("kicked")
    ) {
      code = "admin_kicked";
    } else if (
      msg.reason_code === "share_expired" ||
      lowerReason.includes("share link expired") ||
      lowerReason.includes("share link revoked")
    ) {
      code = "share_expired";
    }
    setEndReasonCode(code);
    setEndReason(rawReason || t("remote.closed.defaultReason"));
    transition("closed");
  }

  // Effect events read current UI state without reconnecting on a render or locale change.
  const handlePacket = useEffectEvent((data: unknown) => {
    if (data instanceof ArrayBuffer) {
      if (data.byteLength === 0) return;
      switch (new Uint8Array(data, 0, 1)[0]) {
        case 0x01: return media.handleVideoPacket(data);
        case 0x02: return input.handleCursorPacket(data);
        case 0x03: return media.handleAudioPacket(data);
        case 0x04: return files.handleDownloadPacket(data);
      }
      return;
    }

    if (typeof data !== "string") return;
    let msg: RemoteServerEvent;
    try {
      msg = JSON.parse(data) as RemoteServerEvent;
    } catch {
      return;
    }

    switch (msg.type) {
      case "status":
        if (msg.transport) setTransport(msg.transport);
        if (msg.route_reason) setRouteReason(msg.route_reason);
        transition(msg.stage === "handshaking" ? "handshaking" : "connecting");
        break;
      case "auth_required":
        setAuthSubmitting(false);
        if (isPeerTwoFactorChallenge(msg.reason) || isPeerTwoFactorChallenge(msg.message)) {
          setAuth2faCode("");
          setAuth2faMessage(msg.message ?? "");
          transition("auth_2fa_required");
          break;
        }
        if (msg.reason === "wrong_password") {
          sessionPasswordRef.current = null;
          setAuthPassword("");
          setShowPassword(false);
          window.setTimeout(() => authPasswordRef.current?.focus(), 20);
        }
        setAuthReason(msg.reason === "wrong_password" ? "wrong_password" : "password_needed");
        setAuthMessage(msg.message ?? "");
        transition("auth_required");
        break;
      case "auth_waiting_accept":
        setAuthSubmitting(false);
        transition("auth_waiting_accept");
        break;
      case "tfa_check":
      case "auth_2fa_required":
        setAuthSubmitting(false);
        setAuth2faCode("");
        setAuth2faMessage(msg.message ?? "");
        transition("auth_2fa_required");
        break;
      case "ready":
        return handleReady(msg);
      case "peer_info":
        return setPeerInfo(msg.peer_info);
      case "display_changed":
        return handleDisplayChanged(msg);
      case "audio_format":
        return media.handleAudioFormat(msg);
      case "clipboard_ack":
      case "clipboard":
      case "clipboard_image":
        return clipboard.handleMessage(msg);
      case "cursor_id":
      case "cursor_pos":
        return input.handleCursor(msg);
      case "file_status":
      case "file_dir":
      case "file_download_meta":
      case "file_upload_ready":
      case "file_upload_ack":
      case "file_done":
      case "file_error":
        return files.handleMessage(msg);
      case "rtt":
        setRttMs(msg.rtt_ms);
        break;
      case "uac":
        setUacActive(msg.active);
        break;
      case "privacy_mode":
        if (msg.state === 4 || msg.state === 2) {
          setPrivacyModeOn(true);
          showToast(t("remote.notice.privacyOn"), "info");
        } else if (msg.state === 8 || msg.state === 9 || msg.state === 1 || msg.state === 6) {
          setPrivacyModeOn(false);
          showToast(t("remote.notice.privacyOff"), "info");
        } else if (msg.state === 3 || msg.state === 5 || msg.state === 7) {
          showToast(
            t("remote.notice.privacyFailed", {
              details: msg.details || `code ${msg.state}`,
            }),
            "error",
          );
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
        return handleClosed(msg);
      case "error":
        return handleFailure("error", msg.message);
    }
  });

  const resetSession = useEffectEvent(() => {
    intentionalDisconnectRef.current = false;
    input.resetCursor();
    files.reset();
    setPeerInfo(null);
    setTransport(null);
    setRttMs(null);
    setUacActive(false);
    setPrivacyModeOn(false);
    setAuthMessage("");
    setAuth2faMessage("");
    setEndReason("");
    setEndReasonCode(null);
    setAuthSubmitting(false);
    transition("probing");
  });

  const sendHello = useEffectEvent((ticket: RemoteTicketResponse, probe: DecoderProbeResult) => {
    const password = sessionPasswordRef.current;
    sendWsJson({
      type: "hello",
      decoding: media.decoding(probe),
      quality,
      use_saved_password: ticket.has_saved_password && !password,
      ...(password ? { password } : {}),
    });
  });

  const failStartup = useEffectEvent((error: ApiError | TranslationKey) => {
    setEndReason(error instanceof ApiError ? error.message : t(error));
    transition("error");
  });

  const warnBeforeUnload = useEffectEvent((e: BeforeUnloadEvent) => {
    if (stageRef.current === "ready" || files.hasActiveTransfer) {
      e.preventDefault();
      e.returnValue = "";
    }
  });

  const { probeDecoder, startDecoder, disconnect: stopMedia } = media;
  const { disconnect: stopInput } = input;
  const { disconnect: stopFiles } = files;
  const { disconnect: stopClipboard } = clipboard;

  // Each attempt owns its ticket request, socket and decoder. Aborting it also
  // invalidates queued socket events and callbacks from the previous decoder.
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    clearReconnectTimers();
    resetSession();

    const cleanup = () => {
      if (signal.aborted) return;
      controller.abort();
      teardownRef.current = null;
      clearReconnectTimers();
      stopInput();
      stopFiles();
      stopClipboard();
      stopMedia();
      const ws = wsRef.current;
      wsRef.current = null;
      if (ws?.readyState === WebSocket.OPEN) ws.send(JSON.stringify({ type: "disconnect" }));
      ws?.close(1000, "client cleanup");
    };
    teardownRef.current = cleanup;

    const start = async () => {
      if (!normalizedId) return failStartup("remote.error.invalidDevice");
      if (!guestTicket && !getStoredToken()) return failStartup("remote.error.notLoggedIn");

      const probe = await probeDecoder(signal);
      if (signal.aborted) return;
      if (probe.mode === "unsupported") return failStartup("remote.error.unsupportedDecoder");

      let ticket: RemoteTicketResponse;
      try {
        ticket = guestTicket ?? await createRemoteTicket(normalizedId, "remote", signal);
      } catch (err) {
        if (signal.aborted) return;
        if (err instanceof ApiError && [401, 403, 404].includes(err.status)) {
          failStartup(err);
        } else {
          handleFailure("error", err instanceof Error ? err.message : undefined);
        }
        return;
      }
      if (signal.aborted) return;
      setTicketInfo(ticket);
      updateReadOnly(Boolean(ticket.read_only));
      setAllowFileTransfer(!ticket.read_only && ticket.allow_file_transfer !== false);
      setWatermarkText(ticket.watermark ?? null);
      setExpiresAt(ticket.expires_at ?? null);
      transition("connecting");

      startDecoder(probe.mode, signal);
      const ws = new WebSocket(buildRemoteWsUrl(ticket.ticket));
      ws.binaryType = "arraybuffer";
      wsRef.current = ws;
      ws.onopen = () => {
        if (!signal.aborted) sendHello(ticket, probe);
      };
      ws.onmessage = (evt) => {
        if (!signal.aborted) handlePacket(evt.data);
      };
      ws.onerror = () => {
        if (!signal.aborted) handleFailure("error");
      };
      ws.onclose = () => {
        if (!signal.aborted) handleFailure("closed");
      };
    };

    void start().catch(() => {
      if (!signal.aborted) handleFailure("error");
    });

    const onPageHide = () => {
      intentionalDisconnectRef.current = true;
      clearReconnectTimers();
      cleanup();
    };
    window.addEventListener("beforeunload", warnBeforeUnload);
    window.addEventListener("pagehide", onPageHide);
    return () => {
      clearReconnectTimers();
      window.removeEventListener("beforeunload", warnBeforeUnload);
      window.removeEventListener("pagehide", onPageHide);
      cleanup();
    };
  }, [
    normalizedId, guestTicket, sessionNonce, clearReconnectTimers, transition, updateReadOnly,
    probeDecoder, startDecoder, stopInput, stopFiles, stopClipboard, stopMedia,
  ]);

  // Auth form handlers
  const handlePasswordSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!authPassword || authSubmitting) return;
    setAuthSubmitting(true);
    sessionPasswordRef.current = authPassword;
    sendWsJson({
      type: "auth",
      password: authPassword,
      request_approval: false,
      remember_password: !isGuest && rememberPassword,
    });
  };

  const handleRequestApproval = () => {
    if (authSubmitting) return;
    setAuthSubmitting(true);
    sessionPasswordRef.current = null;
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
    closeMenus();
    sendWsJson({ type: "set_quality", quality: next });
  };

  function handleSwitchDisplay(index: number) {
    closeMenus();
    if (index === currentDisplay) return;
    preferredDisplayRef.current = index;
    input.clearCursorPosition();
    setCurrentDisplay(index);
    media.setDisplay(index, displays[index]);
    media.resetForDisplaySwitch();
    sendWsJson({ type: "switch_display", display: index });
  }

  function handleRefreshVideo() {
    if (menu === "shortcut") closeMenus();
    media.refreshVideo();
  }

  const handleDisconnect = () => {
    intentionalDisconnectRef.current = true;
    sessionPasswordRef.current = null;
    clearReconnectTimers();
    teardownRef.current?.();
    setEndReason(t("remote.closed.defaultReason"));
    transition("closed");
  };

  const handleManualReconnect = () => {
    clearReconnectTimers();
    intentionalDisconnectRef.current = false;
    reconnectAttemptRef.current = 0;
    setSessionNonce((n) => n + 1);
  };

  function toggleMenu(next: HudMenu) {
    setMenu((previous) => previous === next ? null : next);
  }

  function toggleFiles() {
    if (readOnly || !allowFileTransfer) return;
    if (files.isOpen) return files.close();
    closeMenus();
    files.open();
  }

  const { decoderMode, videoCanvasRef, videoElementRef } = media.surface;
  const { zoomScale, keyInputMode, mobileBarOpen, targetPlatform } = input.hud;
  const bitmap = input.activeCursor;
  const bitmapScale = bitmap ? Math.min(1, 22 / Math.max(bitmap.width, bitmap.height)) : 1;
  const dockVisible = isMobileViewport && portrait &&
    stage === "ready" && input.hud.touchpadMode && !readOnly;
  const deckVisible = dockVisible && deckExpanded;
  const mainTouchHandlers = isMobileViewport && (input.hud.touchpadMode || readOnly)
    ? {
        onPointerDown: (e: React.PointerEvent<HTMLElement>) => {
          if (e.pointerType === "touch" && e.target === e.currentTarget) {
            input.pointerHandlers.onPointerDown(e);
          }
        },
        onPointerMove: (e: React.PointerEvent<HTMLElement>) => {
          if (e.pointerType === "touch" && e.target === e.currentTarget) {
            input.pointerHandlers.onPointerMove(e);
          }
        },
        onPointerUp: (e: React.PointerEvent<HTMLElement>) => {
          if (e.pointerType === "touch" && e.target === e.currentTarget) {
            input.pointerHandlers.onPointerUp(e);
          }
        },
        onPointerCancel: (e: React.PointerEvent<HTMLElement>) => {
          if (e.pointerType === "touch" && e.target === e.currentTarget) {
            input.pointerHandlers.onPointerCancel(e);
          }
        },
        onLostPointerCapture: (e: React.PointerEvent<HTMLElement>) => {
          if (e.pointerType === "touch" && e.target === e.currentTarget) {
            input.pointerHandlers.onLostPointerCapture(e);
          }
        },
      }
    : undefined;
  const surfaceProps = {
    ...input.pointerHandlers,
    style: { cursor: readOnly ? "default" : input.cursor },
    className: `block h-full w-full touch-none select-none ${stage === "ready" ? "opacity-100" : "opacity-0"}`,
    onContextMenu: (event: React.MouseEvent) => event.preventDefault(),
  };

  const hud: RemoteHudProps = {
    ...media.hud,
    ...input.hud,
    stage,
    displayName,
    normalizedId,
    transport,
    routeReason,
    sasEnabled: peerInfo?.sas_enabled,
    rttMs,
    displays,
    currentDisplay,
    quality,
    scaleMode,
    hudPinned,
    hudVisible,
    shortcutMenuOpen: menu === "shortcut",
    qualityMenuOpen: menu === "quality",
    displayMenuOpen: menu === "display",
    clipboardOpen: clipboard.open,
    clipboardUnread: clipboard.unread,
    filesOpen: files.isOpen,
    hasActiveFileTransfer: files.hasActiveTransfer,
    privacySupported: Boolean(peerInfo?.privacy_mode_supported),
    privacyModeOn,
    terminalSupported: Boolean(peerInfo?.terminal_supported),
    readOnly,
    allowFileTransfer,
    expiresAt,
    isGuest,
    onRevealHud: revealHud,
    onHudMouseEnter: () => {
      cancelHudHide();
      setHudVisible(true);
    },
    onHudMouseLeave: scheduleHudHide,
    onToggleDisplayMenu: () => toggleMenu("display"),
    onSwitchDisplay: handleSwitchDisplay,
    onToggleQualityMenu: () => toggleMenu("quality"),
    onQualityChange: handleQualityChange,
    onCodecPreferenceChange: (pref) => {
      closeMenus();
      media.changeCodecPreference(pref);
    },
    onToggleScaleMode: () => {
      input.hud.onResetZoom();
      setScaleMode((m) => (m === "fit" ? "actual" : "fit"));
    },
    onToggleShortcutMenu: () => toggleMenu("shortcut"),
    onSendShortcut: (id) => {
      closeMenus();
      input.sendShortcut(id);
    },
    onRefreshVideo: handleRefreshVideo,
    onToggleFiles: toggleFiles,
    onTogglePrivacyMode: () => sendWsJson({ type: "set_privacy_mode", enabled: !privacyModeOn }),
    onOpenTerminal: () => openWebTerminalTab(normalizedId),
    onToggleClipboard: () => {
      if (files.isOpen) files.close();
      clipboard.toggle();
    },
    onToggleHudPinned: () => setHudPinned((v) => !v),
    onDisconnect: handleDisconnect,
    onExitToConsole,
  };

  const showUacBanner = stage === "ready" && uacActive;
  const showInputBar = stage === "ready" && !readOnly && !drawerOpen;
  const showImeBar = showInputBar && keyInputMode === "text" && !mobileBarOpen;
  const showMobileBar = showInputBar && mobileBarOpen;

  return (
    <div className="fixed inset-0 flex h-dvh w-dvw flex-col overflow-hidden overscroll-none bg-slate-950 text-slate-100 select-none">
      {!isMobileViewport && <RemoteHud {...hud} />}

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
                {...input.imeInputProps}
                type="text"
                autoComplete="off"
                autoCorrect="off"
                autoCapitalize="off"
                spellCheck={false}
                placeholder={t("remote.hud.imeBarPlaceholder")}
                className="w-full bg-transparent text-base sm:pointer-fine:text-xs text-slate-100 placeholder-slate-400 focus:outline-none"
              />
            </div>
          )}
        </div>
      )}

      {/* Subtle HTTP Compatibility Hint (only shown on non-HTTPS origins) */}
      {stage === "ready" &&
        decoderMode === "mse" &&
        !media.secureContext &&
        !httpHintDismissed && (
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

      {stage === "ready" && !readOnly && clipboard.open && (
        <RemoteClipboardDrawer {...clipboard.drawerProps} secureContext={media.secureContext} />
      )}
      {stage === "ready" && files.isOpen && <RemoteFileDrawer {...files.drawerProps} />}

      {/* Mobile / Tablet Quick-Key Bar */}
      {showMobileBar && (
        <RemoteMobileBar
          autoFocus={isMobileViewport}
          targetPlatform={targetPlatform}
          onSendKeyCmd={sendWsJson}
          onClose={input.closeMobileBar}
        />
      )}

      {/* Video Render Surface */}
      <main
        ref={input.mainRef}
        {...files.dropHandlers}
        {...mainTouchHandlers}
        onContextMenu={isMobileViewport ? (event) => event.preventDefault() : undefined}
        className={`relative flex min-h-0 w-full flex-1 bg-black ${
          isMobileViewport ? "touch-none" : ""
        } ${input.nativeScroll ? "overflow-auto" : "overflow-hidden"}`}
      >
        {files.canvasDragging && (
          <div className="pointer-events-none fixed inset-0 z-30 flex items-center justify-center bg-blue-950/60 backdrop-blur-xs">
            <div className="rounded-2xl border-2 border-dashed border-blue-400/80 bg-slate-900/90 px-8 py-6 text-center shadow-2xl">
              <Upload className="mx-auto h-8 w-8 text-blue-400" />
              <p className="mt-2.5 text-sm font-semibold text-slate-100">
                {t("remote.canvas.dropTitle")}
              </p>
              <p className="mt-1 text-xs text-slate-400">
                {t("remote.canvas.dropHint")}
              </p>
            </div>
          </div>
        )}
        <div
          ref={input.stageBoxRef}
          className={`origin-top-left shrink-0 ${input.nativeScroll ? "relative m-auto" : "absolute top-0 left-0"}`}
        >
          {decoderMode === "webcodecs" ? (
            <canvas ref={videoCanvasRef} {...surfaceProps} />
          ) : (
            <video ref={videoElementRef} autoPlay muted playsInline {...surfaceProps} />
          )}

          {!readOnly && input.showCursor && (
            <div
              ref={input.cursorRef}
              aria-hidden="true"
              className="pointer-events-none absolute z-20 size-[18px] origin-top-left"
              style={{ transform: `scale(${1 / zoomScale})` }}
            >
              {bitmap ? (
                <img src={bitmap.dataUrl} alt="" draggable={false} className="absolute max-w-none"
                  style={{
                    width: bitmap.width * bitmapScale, height: bitmap.height * bitmapScale,
                    marginLeft: -bitmap.hotx * bitmapScale, marginTop: -bitmap.hoty * bitmapScale,
                  }}
                />
              ) : (
                <svg width="18" height="18" viewBox="0 0 18 18" className="overflow-visible">
                  <path d="M0 0 1 15 5 11 8 17 11 15.5 8 10 14 10Z" fill="black" stroke="white" strokeWidth="1.25" strokeLinejoin="round" />
                </svg>
              )}
              {input.dragLocked && <span className="motion-safe:animate-pulse absolute -top-3 -left-3 size-6 rounded-full border-2 border-amber-300 bg-amber-400/25 shadow-[0_0_12px_rgba(251,191,36,0.65)]" />}
            </div>
          )}
          <div ref={input.rippleRef} className="pointer-events-none absolute z-20 -mt-3 -ml-3 size-6 rounded-full border-2 border-cyan-200 bg-cyan-300/25 opacity-0" />
        </div>

        <RemoteOverlays
          stage={stage}
          displayName={displayName}
          normalizedId={normalizedId}
          hasVideoFrame={media.hasVideoFrame}
          waitingFrameSlow={media.waitingFrameSlow}
          activeDisplayInfo={activeDisplayInfo}
          authReason={authReason}
          authMessage={authMessage}
          authPassword={authPassword}
          authPasswordRef={authPasswordRef}
          showPassword={showPassword}
          rememberPassword={rememberPassword}
          auth2faCode={auth2faCode}
          auth2faMessage={auth2faMessage}
          authSubmitting={authSubmitting}
          endReason={endReason}
          endReasonCode={endReasonCode}
          reconnectAttempt={reconnectAttempt}
          reconnectMaxAttempts={RECONNECT_DELAYS_SEC.length}
          reconnectSecondsLeft={reconnectSecondsLeft}
          isGuest={isGuest}
          onAuthPasswordChange={setAuthPassword}
          onToggleShowPassword={() => setShowPassword((v) => !v)}
          onToggleRememberPassword={setRememberPassword}
          onPasswordSubmit={handlePasswordSubmit}
          onRequestApproval={handleRequestApproval}
          onAuth2faCodeChange={setAuth2faCode}
          on2faSubmit={handle2faSubmit}
          onRefreshVideo={handleRefreshVideo}
          onReconnect={handleManualReconnect}
          onCancelReconnect={handleDisconnect}
          onDisconnect={handleDisconnect}
          onExitToConsole={onExitToConsole}
        />
      </main>
      {isMobileViewport && (
        <MobileRemoteControls
          key={stage}
          hud={hud}
          input={input}
          portrait={portrait}
          dockVisible={dockVisible}
          deckVisible={deckVisible}
          toggleDeck={() => setDeckExpanded((expanded) => !expanded)}
        />
      )}
      {stage === "ready" && <RemoteWatermark text={watermarkText} />}
    </div>
  );
}
