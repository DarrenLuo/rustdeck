import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent as ReactDragEvent,
  type FormEvent,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Keyboard, ShieldAlert, Upload, X } from "lucide-react";
import { ApiError, getStoredToken } from "../api/client";
import {
  buildRemoteWsUrl,
  isPeerTwoFactorChallenge,
  createRemoteTicket,
  openWebTerminalTab,
  type RemoteDisplayInfo,
  type RemoteFileEntry,
  type RemotePeerInfo,
  type RemoteQuality,
  type RemoteServerEvent,
  type RemoteTicketResponse,
} from "../api/remote";
import { useConfirm } from "../components/ConfirmDialog";
import { RemoteClipboardDrawer } from "../components/remote/RemoteClipboardDrawer";
import {
  RemoteFileDrawer,
  type FileChannelState,
} from "../components/remote/RemoteFileDrawer";
import {
  RemoteHud,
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
import { useI18n } from "../i18n";
import { isWebCodecsAudioSupported, RemoteAudioPlayer } from "../remote/audio";
import {
  applyCodecPreference,
  isCodecPreference,
  parseCursorBinaryPacket,
  probeBrowserDecoder,
  RemoteVideoEngine,
  type CodecPreference,
  type DecodedVideoStats,
  type DecoderMode,
  type DecoderProbeResult,
} from "../remote/decoder";
import {
  buildFileUploadPacket,
  MAX_UPLOAD_WS_BUFFERED_BYTES,
  UploadCreditPool,
  UploadWindow,
  validDownloadSize,
  joinRemotePath,
  parseFileDownloadPacket,
  triggerBrowserBlobDownload,
  type FileTransferTask,
} from "../remote/fileTransfer";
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
} from "../remote/input";
import { clipboardFrame, MAX_CLIPBOARD_PNG } from "../remote/clipboard";
import { TouchpadController } from "../remote/touchpad";
import { cleanDeviceId, copyToClipboard, formatRustDeskId } from "../utils/format";
import { readStorage, writeStorage } from "../utils/storage";

interface RemoteSessionPageProps {
  deviceId: string;
  guestTicket?: RemoteTicketResponse | null;
  onExitToConsole: () => void;
}

type KeyboardLockNav = Navigator & {
  keyboard?: { lock?: (keys?: string[]) => Promise<void>; unlock?: () => void };
};

const RECONNECT_DELAYS_SEC = [1, 2, 4, 8] as const;
const CODEC_STORAGE_KEY = "rustdeck_remote_codec";
const MAX_CONCURRENT_UPLOAD_STARTS = 4;

interface ActiveDownloadState {
  name: string;
  chunks: Uint8Array[];
  totalBytes: number;
  receivedBytes: number;
}

interface ActiveUploadState {
  name: string;
  window: UploadWindow;
}

function detectCoarsePointer(): boolean {
  if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
    return false;
  }
  return window.matchMedia("(pointer: coarse)").matches;
}

export default function RemoteSessionPage({
  deviceId,
  guestTicket = null,
  onExitToConsole,
}: RemoteSessionPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const isGuest = Boolean(guestTicket);

  // Keep latest i18n/toast callbacks in refs so switching language in another tab
  // never tears down an active Web Remote session.
  const tRef = useRef(t);
  tRef.current = t;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;

  const normalizedId = useMemo(() => cleanDeviceId(deviceId), [deviceId]);
  const macClient = useMemo(() => isMacBrowser(), []);
  const audioSupported = useMemo(() => isWebCodecsAudioSupported(), []);

  const [sessionNonce, setSessionNonce] = useState(0);
  const [stage, setStage] = useState<RemoteSessionStage>("probing");
  const [decoderMode, setDecoderMode] = useState<DecoderMode>("webcodecs");
  const [probeInfo, setProbeInfo] = useState<DecoderProbeResult | null>(null);
  const [transport, setTransport] = useState<"direct" | "relay" | null>(null);
  const [ticketInfo, setTicketInfo] = useState<RemoteTicketResponse | null>(null);
  const [peerInfo, setPeerInfo] = useState<RemotePeerInfo | null>(null);
  const [currentDisplay, setCurrentDisplay] = useState(0);
  const [videoSize, setVideoSize] = useState({ width: 0, height: 0 });
  const [hasVideoFrame, setHasVideoFrame] = useState(false);
  const [waitingFrameSlow, setWaitingFrameSlow] = useState(false);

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

  // End / Error / Reconnect state
  const [endReason, setEndReason] = useState("");
  const [endReasonCode, setEndReasonCode] = useState<RemoteEndReasonCode>(null);
  const [reconnectAttempt, setReconnectAttempt] = useState(0);
  const [reconnectSecondsLeft, setReconnectSecondsLeft] = useState(0);

  // Controls & HUD state
  const [quality, setQuality] = useState<RemoteQuality>("balanced");
  const [codecPreference, setCodecPreference] = useState<CodecPreference>(() => {
    const stored = readStorage<unknown>(CODEC_STORAGE_KEY, "auto");
    return isCodecPreference(stored) ? stored : "auto";
  });
  const [scaleMode, setScaleMode] = useState<RemoteScaleMode>("fit");
  const [keyInputMode, setKeyInputMode] = useState<KeyboardInputMode>("map");
  const [swapCmdCtrl, setSwapCmdCtrl] = useState<boolean>(
    () => readStorage<string>("rustdeck_swap_cmd_ctrl", "0") === "1",
  );
  const [rttMs, setRttMs] = useState<number | null>(null);
  const [stats, setStats] = useState<DecodedVideoStats>({
    fps: 0,
    codec: "",
    width: 0,
    height: 0,
    mode: "webcodecs",
    hardwareAcceleration: "hardware",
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
  const [clipboardUnread, setClipboardUnread] = useState(false);
  const [filesOpen, setFilesOpen] = useState(false);
  const [fileChannelState, setFileChannelState] = useState<FileChannelState>("idle");
  const [fileChannelError, setFileChannelError] = useState("");
  const [fileCurrentPath, setFileCurrentPath] = useState("");
  const [fileEntries, setFileEntries] = useState<RemoteFileEntry[]>([]);
  const [fileLoadingDir, setFileLoadingDir] = useState(false);
  const [fileIncludeHidden, setFileIncludeHidden] = useState(false);
  const [fileTransfers, setFileTransfers] = useState<FileTransferTask[]>([]);
  const [audioEnabled, setAudioEnabled] = useState(false);
  const [privacyModeOn, setPrivacyModeOn] = useState(false);
  const [touchpadMode, setTouchpadMode] = useState<boolean>(() => detectCoarsePointer());
  const [mobileBarOpen, setMobileBarOpen] = useState<boolean>(() => detectCoarsePointer());
  const [virtualCursor, setVirtualCursor] = useState<{ x: number; y: number } | null>(null);
  const [zoomScale, setZoomScale] = useState(1);
  const [readOnly, setReadOnly] = useState<boolean>(() => Boolean(guestTicket?.read_only));
  const [allowFileTransfer, setAllowFileTransfer] = useState<boolean>(
    () => guestTicket?.allow_file_transfer !== false && !guestTicket?.read_only,
  );
  const [watermarkText, setWatermarkText] = useState<string | null>(
    () => guestTicket?.watermark ?? null,
  );
  const [expiresAt, setExpiresAt] = useState<number | null>(
    () => guestTicket?.expires_at ?? null,
  );
  const [clipboardHistory, setClipboardHistory] = useState<string[]>([]);
  const remoteClipboard = clipboardHistory[0] ?? "";
  const pendingClipboardRef = useRef<{ image: boolean; timer: number } | null>(null);
  const staleClipboardAcksRef = useRef(0);
  const [clipboardPending, setClipboardPending] = useState(false);
  const [remoteClipboardImage, setRemoteClipboardImage] = useState<string | null>(null);
  const [routeReason, setRouteReason] = useState("");
  const [canvasDragging, setCanvasDragging] = useState(false);
  const [localClipboardDraft, setLocalClipboardDraft] = useState("");
  const [copiedRemoteClip, setCopiedRemoteClip] = useState(false);
  const [autoSyncLocalClip, setAutoSyncLocalClip] = useState<boolean>(
    () => readStorage<string>("rustdeck_clip_autosync", "0") === "1",
  );
  const [activeCursorCss, setActiveCursorCss] = useState<string>("default");

  // Mutable refs for hot paths (zero React re-renders per frame/mouse move)
  const attemptIdRef = useRef(0);
  const teardownRef = useRef<(() => void) | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const engineRef = useRef<RemoteVideoEngine | null>(null);
  const audioPlayerRef = useRef<RemoteAudioPlayer | null>(null);
  const audioFormatRef = useRef<{ sampleRate: number; channels: number }>({
    sampleRate: 48_000,
    channels: 2,
  });
  const touchpadRef = useRef<TouchpadController>(new TouchpadController());
  const touchpadModeRef = useRef(touchpadMode);
  const remoteCursorPosRef = useRef<{ x: number; y: number } | null>(null);
  const cursorRafRef = useRef<number | null>(null);
  const nextFileJobIdRef = useRef(1);
  const downloadBuffersRef = useRef<Map<number, ActiveDownloadState>>(new Map());
  const [uploadPool] = useState(() => new UploadCreditPool());
  const pendingUploadsRef = useRef(new Map<number, { file: File; dirPath: string }>());
  const uploadRuntimeRef = useRef<Map<number, ActiveUploadState>>(new Map());
  const uploadRefreshPendingRef = useRef(false);
  const pendingFileRefreshJobsRef = useRef<Set<number>>(new Set());
  const pendingCanvasDropFilesRef = useRef<File[]>([]);
  const canvasDragDepthRef = useRef(0);
  const fileCurrentPathRef = useRef(fileCurrentPath);
  const fileIncludeHiddenRef = useRef(fileIncludeHidden);
  const wasReadyRef = useRef(false);
  const intentionalDisconnectRef = useRef(false);
  const reconnectAttemptRef = useRef(0);
  const reconnectTimerRef = useRef<number | null>(null);
  const reconnectCountdownRef = useRef<number | null>(null);
  const sessionPasswordRef = useRef<string | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const videoRef = useRef<HTMLVideoElement | null>(null);
  const imeInputRef = useRef<HTMLInputElement | null>(null);
  const authPasswordRef = useRef<HTMLInputElement | null>(null);
  const pressedCodesRef = useRef(new Map<string, KeyCmdPayload>());
  const pressedMouseButtonsRef = useRef(new Map<number, number>());
  const lastRemotePointRef = useRef<{ x: number; y: number }>({ x: 0, y: 0 });
  const isComposingRef = useRef(false);
  const cursorCacheRef = useRef<Map<string, string>>(new Map());
  const pendingMoveRef = useRef<{ x: number; y: number } | null>(null);
  const moveRafRef = useRef<number | null>(null);
  const wheelAccumRef = useRef<WheelAccumulator>({ x: 0, y: 0 });
  const hudHideTimerRef = useRef<number | null>(null);
  const stageRef = useRef<RemoteSessionStage>(stage);
  const qualityRef = useRef<RemoteQuality>(quality);
  const codecPrefRef = useRef(codecPreference);
  const currentDisplayRef = useRef<number>(currentDisplay);
  const preferredDisplayRef = useRef<number | null>(null);
  const peerInfoRef = useRef<RemotePeerInfo | null>(peerInfo);
  const videoSizeRef = useRef(videoSize);
  const hudPinnedRef = useRef(hudPinned);
  const readOnlyRef = useRef(readOnly);
  const filesOpenRef = useRef(filesOpen);
  const clipboardOpenRef = useRef(clipboardOpen);
  const autoSyncLocalClipRef = useRef(autoSyncLocalClip);
  const fileEntriesRef = useRef(fileEntries);
  const hasActiveFileTransferRef = useRef(false);
  const lastProgressPaintRef = useRef<Map<number, number>>(new Map());
  const viewOnlyToastShownRef = useRef(false);
  const expiryWarned5mRef = useRef(false);
  const expiryWarned1mRef = useRef(false);
  const anyMenuOpenRef = useRef(false);

  stageRef.current = stage;
  touchpadModeRef.current = touchpadMode;
  qualityRef.current = quality;
  codecPrefRef.current = codecPreference;
  currentDisplayRef.current = currentDisplay;
  peerInfoRef.current = peerInfo;
  videoSizeRef.current = videoSize;
  hudPinnedRef.current = hudPinned;
  readOnlyRef.current = readOnly;
  filesOpenRef.current = filesOpen;
  clipboardOpenRef.current = clipboardOpen;
  autoSyncLocalClipRef.current = autoSyncLocalClip;
  fileEntriesRef.current = fileEntries;
  fileCurrentPathRef.current = fileCurrentPath;
  fileIncludeHiddenRef.current = fileIncludeHidden;
  hasActiveFileTransferRef.current = fileTransfers.some((tr) => tr.status === "active");
  anyMenuOpenRef.current =
    shortcutMenuOpen || qualityMenuOpen || displayMenuOpen || clipboardOpen || filesOpen;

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
    filesOpen,
    scheduleHudHide,
  ]);

  // Attach canvas/video ref whenever decoderMode or stage changes
  useEffect(() => {
    const engine = engineRef.current;
    if (!engine) return;
    engine.attachCanvas(decoderMode === "webcodecs" ? canvasRef.current : null);
    engine.attachVideo(decoderMode === "mse" ? videoRef.current : null);
  }, [decoderMode, stage]);

  useEffect(() => {
    if (stage !== "ready") return;
    let congested = false;
    const timer = window.setInterval(() => {
      const snapshot = engineRef.current?.takeQosSnapshot();
      if (!snapshot) return;
      const { backlog, dropped } = snapshot;
      if (backlog >= 4 || dropped > 0) {
        congested = true;
      } else if (congested && backlog === 0) {
        congested = false;
      } else {
        return;
      }
      sendWsJson({ type: "client_qos", backlog, dropped });
    }, 1000);
    return () => window.clearInterval(timer);
  }, [stage, sendWsJson]);

  // Stall recovery watchdog: if ready without a decoded frame (initial or after display switch),
  // proactively ask peer for a fresh keyframe at 2.5s and 6s, and surface manual refresh at 3.5s.
  useEffect(() => {
    if (stage !== "ready" || hasVideoFrame) {
      setWaitingFrameSlow(false);
      return;
    }
    const requestFrame = () => {
      if (document.visibilityState === "hidden") return;
      sendWsJson({ type: "refresh_video", display: currentDisplayRef.current });
    };
    const t1 = window.setTimeout(requestFrame, 2500);
    const tSlow = window.setTimeout(() => {
      setWaitingFrameSlow(true);
    }, 3500);
    const t2 = window.setTimeout(requestFrame, 6000);
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(tSlow);
      window.clearTimeout(t2);
    };
  }, [stage, hasVideoFrame, currentDisplay, sendWsJson]);

  // Proactive toast warnings at 5m and 1m before share session auto-disconnects
  useEffect(() => {
    if (stage !== "ready" || !expiresAt) return;
    const check = () => {
      const left = expiresAt - Math.floor(Date.now() / 1000);
      if (left <= 60 && left > 0 && !expiryWarned1mRef.current) {
        expiryWarned1mRef.current = true;
        expiryWarned5mRef.current = true;
        showToastRef.current(tRef.current("remote.notice.shareExpiring1m"), "warning");
      } else if (left <= 300 && left > 60 && !expiryWarned5mRef.current) {
        expiryWarned5mRef.current = true;
        showToastRef.current(tRef.current("remote.notice.shareExpiring5m"), "warning");
      }
    };
    check();
    const id = window.setInterval(check, 10_000);
    return () => window.clearInterval(id);
  }, [stage, expiresAt]);

  // Skip decoding while hidden and resync on return.
  useEffect(() => {
    const onVisChange = () => {
      engineRef.current?.setTabHidden(document.visibilityState === "hidden");
    };
    document.addEventListener("visibilitychange", onVisChange);
    return () => document.removeEventListener("visibilitychange", onVisChange);
  }, []);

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

  const closeFileDrawer = useCallback(() => {
    pendingCanvasDropFilesRef.current = [];
    setFilesOpen(false);
    if (!hasActiveFileTransferRef.current && fileChannelState !== "idle") {
      sendWsJson({ type: "file_close" });
      setFileChannelState("idle");
    }
  }, [fileChannelState, sendWsJson]);

  const cancelTransfers = useCallback(() => {
    // Replacing the queue invalidates overwrite confirmations for the old channel.
    pendingUploadsRef.current = new Map();
    uploadRefreshPendingRef.current = false;
    for (const rt of uploadRuntimeRef.current.values()) rt.window.cancelled = true;
    uploadRuntimeRef.current.clear();
    downloadBuffersRef.current.clear();
    pendingFileRefreshJobsRef.current.clear();
    pendingCanvasDropFilesRef.current = [];
    canvasDragDepthRef.current = 0;
    setCanvasDragging(false);
    hasActiveFileTransferRef.current = false;
    setFileTransfers((prev) => prev.map((tr) =>
      tr.status === "active" ? { ...tr, status: "cancelled" } : tr,
    ));
  }, []);

  const pumpUploadStarts = useCallback(() => {
    // Map iteration preserves selection order and lets us cancel queued IDs directly.
    for (const [jobId, { file, dirPath }] of pendingUploadsRef.current) {
      if (uploadRuntimeRef.current.size >= MAX_CONCURRENT_UPLOAD_STARTS) break;
      pendingUploadsRef.current.delete(jobId);
      uploadRuntimeRef.current.set(jobId, { name: file.name, window: new UploadWindow(file, uploadPool) });
      sendWsJson({
        type: "file_upload_start",
        job_id: jobId,
        dir_path: dirPath,
        file_name: file.name,
        file_size: file.size,
        modified_time: Math.floor((file.lastModified || Date.now()) / 1000),
      });
    }
  }, [sendWsJson, uploadPool]);

  const settleUpload = useCallback((jobId: number, completed: boolean) => {
    const upload = uploadRuntimeRef.current.get(jobId);
    if (!upload) return;
    if (completed) uploadRefreshPendingRef.current = true;
    else upload.window.cancelled = true;
    uploadRuntimeRef.current.delete(jobId);
    lastProgressPaintRef.current.delete(jobId);
    pumpUploadStarts();
    if (uploadRuntimeRef.current.size === 0 && uploadRefreshPendingRef.current) {
      uploadRefreshPendingRef.current = false;
      sendWsJson({
        type: "file_read_dir",
        path: fileCurrentPathRef.current,
        include_hidden: fileIncludeHiddenRef.current,
      });
    }
  }, [pumpUploadStarts, sendWsJson]);

  const failTransfer = useCallback((jobId: number, error: string) => {
    downloadBuffersRef.current.delete(jobId);
    setFileTransfers((prev) => prev.map((tr) =>
      tr.jobId === jobId ? { ...tr, status: "error", error } : tr,
    ));
    showToastRef.current(error, "error");
    sendWsJson({ type: "file_cancel", job_id: jobId });
    settleUpload(jobId, false);
  }, [sendWsJson, settleUpload]);

  const pumpUpload = useCallback((jobId: number) => {
    const rt = uploadRuntimeRef.current.get(jobId);
    const ws = wsRef.current;
    if (!rt || !ws) return;
    const send = (payload: string | ArrayBuffer) => {
      if (wsRef.current !== ws || ws.readyState !== WebSocket.OPEN) throw new Error();
      ws.send(payload);
    };
    void rt.window.pump(
      (id, buf) => send(buildFileUploadPacket(jobId, id, buf)),
      () => send(JSON.stringify({ type: "file_upload_finish", job_id: jobId })),
      () => ws.bufferedAmount <= MAX_UPLOAD_WS_BUFFERED_BYTES,
      () => {
        if (uploadRuntimeRef.current.get(jobId) === rt) {
          failTransfer(jobId, tRef.current("remote.files.uploadFailed"));
        }
      },
    );
  }, [failTransfer]);

  // Main WebSocket + Decoder lifecycle (intentionally independent of `t` / `showToast`)
  useEffect(() => {
    const attempt = ++attemptIdRef.current;
    const controller = new AbortController();
    const stale = () => attempt !== attemptIdRef.current || controller.signal.aborted;
    clearReconnectTimers();

    const cleanup = () => {
      if (controller.signal.aborted) return;
      controller.abort();
      attemptIdRef.current++;
      teardownRef.current = null;
      clearReconnectTimers();
      if (moveRafRef.current !== null) {
        cancelAnimationFrame(moveRafRef.current);
        moveRafRef.current = null;
      }
      pendingMoveRef.current = null;
      if (cursorRafRef.current !== null) {
        cancelAnimationFrame(cursorRafRef.current);
        cursorRafRef.current = null;
      }
      remoteCursorPosRef.current = null;
      touchpadRef.current.reset();
      cancelTransfers();
      if (pendingClipboardRef.current) window.clearTimeout(pendingClipboardRef.current.timer);
      pendingClipboardRef.current = null;
      staleClipboardAcksRef.current = 0;
      setClipboardPending(false);
      setClipboardUnread(false);
      setCopiedRemoteClip(false);
      setClipboardHistory([]);
      setRemoteClipboardImage(null);
      setLocalClipboardDraft("");
      pressedCodesRef.current.clear();
      pressedMouseButtonsRef.current.clear();
      setAudioEnabled(false);
      setFileLoadingDir(false);
      setFileChannelState("idle");
      if (audioPlayerRef.current) {
        audioPlayerRef.current.destroy();
        audioPlayerRef.current = null;
      }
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

    teardownRef.current = cleanup;

    const scheduleAutoReconnect = (fallbackReason: string, fallbackStage: "closed" | "error") => {
      cleanup();
      if (
        isGuest ||
        !wasReadyRef.current ||
        intentionalDisconnectRef.current ||
        reconnectAttemptRef.current >= RECONNECT_DELAYS_SEC.length
      ) {
        stageRef.current = fallbackStage;
        setEndReason(fallbackReason);
        setStage(fallbackStage);
        return;
      }
      const delaySec = RECONNECT_DELAYS_SEC[reconnectAttemptRef.current];
      const nextAttempt = reconnectAttemptRef.current + 1;
      reconnectAttemptRef.current = nextAttempt;
      stageRef.current = "reconnecting";
      setReconnectAttempt(nextAttempt);
      setReconnectSecondsLeft(delaySec);
      setStage("reconnecting");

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
    };

    const start = async () => {
      let disconnectHandled = false;
      intentionalDisconnectRef.current = false;
      cursorCacheRef.current.clear();
      lastProgressPaintRef.current.clear();
      pressedMouseButtonsRef.current.clear();
      setActiveCursorCss("default");
      setPeerInfo(null);
      setTransport(null);
      setRttMs(null);
      setHasVideoFrame(false);
      setWaitingFrameSlow(false);
      setVideoSize({ width: 0, height: 0 });
      setUacActive(false);
      setAudioEnabled(false);
      setPrivacyModeOn(false);
      setFileChannelState("idle");
      setFileChannelError("");
      setFileEntries([]);
      setFileLoadingDir(false);
      setFileTransfers([]);
      setAuthMessage("");
      setAuth2faMessage("");
      setEndReason("");
      setEndReasonCode(null);
      setAuthSubmitting(false);
      stageRef.current = "probing";
      setStage("probing");

      if (!normalizedId) {
        stageRef.current = "error";
        setEndReason(tRef.current("remote.error.invalidDevice"));
        setStage("error");
        return;
      }

      if (!guestTicket && !getStoredToken()) {
        stageRef.current = "error";
        setEndReason(tRef.current("remote.error.notLoggedIn"));
        setStage("error");
        return;
      }

      const probe = await probeBrowserDecoder();
      if (stale()) return;
      setProbeInfo(probe);
      setDecoderMode(probe.mode);

      if (probe.mode === "unsupported") {
        stageRef.current = "error";
        setEndReason(tRef.current("remote.error.unsupportedDecoder"));
        setStage("error");
        return;
      }

      let ticket: RemoteTicketResponse;
      if (guestTicket) {
        ticket = guestTicket;
      } else {
        try {
          ticket = await createRemoteTicket(normalizedId, "remote", controller.signal);
        } catch (err) {
          if (stale()) return;
          const msg =
            err instanceof Error ? err.message : tRef.current("remote.error.connectionLost");
          // Auth / permission / not-found errors should not loop auto-reconnect
          const nonRetryable =
            err instanceof ApiError &&
            (err.status === 401 || err.status === 403 || err.status === 404);
          if (nonRetryable) {
            stageRef.current = "error";
            setEndReason(msg);
            setStage("error");
          } else {
            scheduleAutoReconnect(msg, "error");
          }
          return;
        }
      }
      if (stale()) return;
      setTicketInfo(ticket);
      const initialRo = Boolean(ticket.read_only);
      readOnlyRef.current = initialRo;
      setReadOnly(initialRo);
      setAllowFileTransfer(!initialRo && ticket.allow_file_transfer !== false);
      setWatermarkText(ticket.watermark ?? null);
      setExpiresAt(ticket.expires_at ?? null);
      stageRef.current = "connecting";
      setStage("connecting");

      const engine = new RemoteVideoEngine(probe.mode, {
        onStats: (s) => {
          if (!stale()) setStats(s);
        },
        onResolution: (width, height) => {
          if (!stale()) {
            setVideoSize({ width, height });
          }
        },
        onFrameDecoded: () => {
          if (!stale()) {
            setHasVideoFrame(true);
            setWaitingFrameSlow(false);
          }
        },
        onRequestKeyframe: () => {
          if (stale() || stageRef.current !== "ready") return;
          sendWsJson({ type: "refresh_video", display: currentDisplayRef.current });
        },
        onError: (msg) => {
          if (!stale()) {
            if (msg.startsWith("MSE_UNSUPPORTED_CODEC:")) {
              const codec = msg.slice("MSE_UNSUPPORTED_CODEC:".length);
              showToastRef.current(
                tRef.current("remote.error.mseUnsupportedCodec", { codec }),
                "error",
              );
            } else {
              showToastRef.current(msg, "error");
            }
          }
        },
      });
      engine.attachCanvas(probe.mode === "webcodecs" ? canvasRef.current : null);
      engine.attachVideo(probe.mode === "mse" ? videoRef.current : null);
      engine.setTabHidden(document.visibilityState === "hidden");
      engineRef.current = engine;

      if (stale()) return;
      const ws = new WebSocket(buildRemoteWsUrl(ticket.ticket));
      ws.binaryType = "arraybuffer";
      wsRef.current = ws;

      ws.onopen = () => {
        if (stale()) return;
        const cachedPw = sessionPasswordRef.current;
        ws.send(
          JSON.stringify({
            type: "hello",
            decoding: applyCodecPreference(probe, codecPrefRef.current),
            quality: qualityRef.current,
            use_saved_password: ticket.has_saved_password && !cachedPw,
            ...(cachedPw ? { password: cachedPw } : {}),
          }),
        );
      };

      ws.onmessage = (evt) => {
        if (stale()) return;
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
          } else if (kind === 0x03) {
            audioPlayerRef.current?.feedOpusPacket(evt.data);
          } else if (kind === 0x04) {
            const parsed = parseFileDownloadPacket(evt.data);
            if (parsed) {
              const dl = downloadBuffersRef.current.get(parsed.jobId);
              if (dl) {
                if (parsed.fileNum !== 0 || parsed.payload.byteLength > dl.totalBytes - dl.receivedBytes) {
                  failTransfer(parsed.jobId, tRef.current("remote.files.invalidDownload"));
                  return;
                }
                if (!parsed.payload.byteLength) return;
                dl.chunks.push(parsed.payload);
                dl.receivedBytes += parsed.payload.byteLength;
                const received = dl.receivedBytes;
                const total = dl.totalBytes;
                const now = performance.now();
                const lastPaint = lastProgressPaintRef.current.get(parsed.jobId) ?? 0;
                if (now - lastPaint >= 100 || received >= total) {
                  lastProgressPaintRef.current.set(parsed.jobId, now);
                  setFileTransfers((prev) =>
                    prev.map((tr) =>
                      tr.jobId === parsed.jobId
                        ? { ...tr, transferredBytes: received, totalBytes: total }
                        : tr,
                    ),
                  );
                }
              }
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
            if (msg.route_reason) setRouteReason(msg.route_reason);
            setStage(msg.stage === "handshaking" ? "handshaking" : "connecting");
            break;
          case "auth_required":
            setAuthSubmitting(false);
            if (isPeerTwoFactorChallenge(msg.reason) || isPeerTwoFactorChallenge(msg.message)) {
              setAuth2faCode("");
              setAuth2faMessage(msg.message ?? "");
              stageRef.current = "auth_2fa_required";
              setStage("auth_2fa_required");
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
            stageRef.current = "auth_required";
            setStage("auth_required");
            break;
          case "auth_waiting_accept":
            setAuthSubmitting(false);
            stageRef.current = "auth_waiting_accept";
            setStage("auth_waiting_accept");
            break;
          case "tfa_check":
          case "auth_2fa_required":
            setAuthSubmitting(false);
            setAuth2faCode("");
            setAuth2faMessage(msg.message ?? "");
            stageRef.current = "auth_2fa_required";
            setStage("auth_2fa_required");
            break;
          case "ready": {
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
            const isRo =
              typeof msg.read_only === "boolean" ? msg.read_only : readOnlyRef.current;
            if (typeof msg.read_only === "boolean") {
              readOnlyRef.current = msg.read_only;
              setReadOnly(msg.read_only);
              if (msg.read_only) {
                setClipboardOpen(false);
                pendingCanvasDropFilesRef.current = [];
                setFilesOpen(false);
                setTouchpadMode(false);
                setMobileBarOpen(false);
              }
            }
            const filesAllowed =
              typeof msg.allow_file_transfer === "boolean"
                ? msg.allow_file_transfer
                : !isRo;
            if (typeof msg.allow_file_transfer === "boolean") {
              setAllowFileTransfer(msg.allow_file_transfer);
            }
            if (msg.watermark !== undefined) {
              setWatermarkText(msg.watermark ?? null);
            }
            if (msg.expires_at !== undefined) {
              setExpiresAt(msg.expires_at ?? null);
            }
            const peerCur = msg.peer_info.current_display ?? 0;
            const preferred = preferredDisplayRef.current;
            const restoreDisplay =
              preferred !== null &&
              preferred >= 0 &&
              preferred < (msg.peer_info.displays?.length ?? 0) &&
              preferred !== peerCur
                ? preferred
                : null;
            const activeIdx = restoreDisplay ?? peerCur;
            setCurrentDisplay(activeIdx);
            engine.setExpectedDisplay(activeIdx);
            const d = msg.peer_info.displays?.[activeIdx] ?? msg.peer_info.displays?.[0];
            if (d && d.width > 0 && d.height > 0) {
              engine.setExpectedDisplaySize(d.width, d.height);
              setVideoSize({ width: d.width, height: d.height });
            }
            if (restoreDisplay !== null) {
              ws.send(JSON.stringify({ type: "switch_display", display: restoreDisplay }));
            }
            stageRef.current = "ready";
            setStage("ready");
            // Auto-reopen file transfer channel if user had the drawer open across reconnect
            if (filesOpenRef.current && !isRo && filesAllowed) {
              setFileChannelState("connecting");
              setFileChannelError("");
              ws.send(
                JSON.stringify({
                  type: "file_open",
                  path: fileCurrentPathRef.current,
                  include_hidden: fileIncludeHiddenRef.current,
                }),
              );
            }
            if (msg.password_saved) {
              setRememberPassword(false);
              showToastRef.current(tRef.current("remote.auth.passwordSavedToast"), "success");
            }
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
              remoteCursorPosRef.current = null;
              setHasVideoFrame(false);
              engine.resetForDisplaySwitch();
            }
            break;
          }
          case "audio_format":
            audioFormatRef.current = {
              sampleRate: msg.sample_rate || 48_000,
              channels: msg.channels || 2,
            };
            audioPlayerRef.current?.configureFormat(msg.sample_rate, msg.channels);
            break;
          case "clipboard_ack": {
            const pending = pendingClipboardRef.current;
            if (!pending) {
              if (staleClipboardAcksRef.current > 0) staleClipboardAcksRef.current--;
              break;
            }
            window.clearTimeout(pending.timer);
            pendingClipboardRef.current = null;
            setClipboardPending(false);
            if (msg.ok === true) {
              showToastRef.current(tRef.current(pending.image
                ? "remote.clipboard.imageSentToast" : "remote.clipboard.sentToast"), "success");
            } else {
              showToastRef.current(msg.error || tRef.current("remote.clipboard.pushFailed"), "error");
            }
            break;
          }
          case "clipboard":
            if (readOnlyRef.current) break;
            setCopiedRemoteClip(false);
            setClipboardHistory((prev) => [msg.text, ...prev.filter((item) => item !== msg.text)].slice(0, 5));
            if (!clipboardOpenRef.current) setClipboardUnread(true);
            if (
              autoSyncLocalClipRef.current &&
              typeof window !== "undefined" &&
              window.isSecureContext &&
              typeof navigator !== "undefined" &&
              navigator.clipboard?.writeText
            ) {
              void navigator.clipboard.writeText(msg.text).catch(() => {});
            }
            break;
          case "clipboard_image":
            if (readOnlyRef.current) break;
            setRemoteClipboardImage(msg.png_b64);
            if (!clipboardOpenRef.current) {
              setClipboardUnread(true);
            }
            break;
          case "cursor_id": {
            const cached = cursorCacheRef.current.get(msg.id);
            if (cached) setActiveCursorCss(cached);
            break;
          }
          case "cursor_pos":
            touchpadRef.current.syncCursor(msg.x, msg.y);
            remoteCursorPosRef.current = { x: msg.x, y: msg.y };
            if (touchpadModeRef.current && cursorRafRef.current === null) {
              cursorRafRef.current = requestAnimationFrame(() => {
                cursorRafRef.current = null;
                if (touchpadModeRef.current) setVirtualCursor(remoteCursorPosRef.current);
              });
            }
            break;
          case "rtt":
            setRttMs(msg.rtt_ms);
            break;
          case "uac":
            setUacActive(msg.active);
            break;
          case "privacy_mode":
            if (msg.state === 4 || msg.state === 2) {
              setPrivacyModeOn(true);
              showToastRef.current(tRef.current("remote.notice.privacyOn"), "info");
            } else if (msg.state === 8 || msg.state === 9 || msg.state === 1 || msg.state === 6) {
              setPrivacyModeOn(false);
              showToastRef.current(tRef.current("remote.notice.privacyOff"), "info");
            } else if (msg.state === 3 || msg.state === 5 || msg.state === 7) {
              showToastRef.current(
                tRef.current("remote.notice.privacyFailed", {
                  details: msg.details || `code ${msg.state}`,
                }),
                "error",
              );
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
          case "file_status":
            if (msg.state === "closed" || msg.state === "error") cancelTransfers();
            setFileChannelState(msg.state);
            setFileChannelError(msg.message ?? "");
            if (msg.state === "ready") {
              setFileLoadingDir(true);
            } else {
              setFileLoadingDir(false);
            }
            break;
          case "file_dir":
            setFileLoadingDir(false);
            setFileCurrentPath(msg.path);
            setFileEntries(msg.entries);
            break;
          case "file_download_meta": {
            const dl = downloadBuffersRef.current.get(msg.job_id);
            if (!dl) break;
            if (msg.file_num !== 0) {
              failTransfer(msg.job_id, tRef.current("remote.files.invalidDownload"));
              break;
            }
            let otherReserved = 0;
            for (const [id, item] of downloadBuffersRef.current.entries()) {
              if (id !== msg.job_id) otherReserved += item.totalBytes;
            }
            if (!validDownloadSize(msg.file_size, otherReserved) || msg.file_size < dl.receivedBytes) {
              failTransfer(msg.job_id, tRef.current("remote.files.tooLarge"));
              break;
            }
            if (msg.file_size !== dl.totalBytes) {
              dl.totalBytes = msg.file_size;
              setFileTransfers((prev) =>
                prev.map((tr) =>
                  tr.jobId === msg.job_id ? { ...tr, totalBytes: msg.file_size } : tr,
                ),
              );
            }
            break;
          }
          case "file_upload_ready":
            pumpUpload(msg.job_id);
            break;
          case "file_upload_ack": {
            const rt = uploadRuntimeRef.current.get(msg.job_id);
            if (rt?.window.acknowledge(msg.blk_id)) {
              const transferred = rt.window.ackedBytes;
              const now = performance.now();
              const lastPaint = lastProgressPaintRef.current.get(msg.job_id) ?? 0;
              if (now - lastPaint >= 100 || transferred >= rt.window.file.size) {
                lastProgressPaintRef.current.set(msg.job_id, now);
                setFileTransfers((prev) =>
                  prev.map((tr) =>
                    tr.jobId === msg.job_id
                      ? { ...tr, transferredBytes: transferred }
                      : tr,
                  ),
                );
              }
              if (transferred === rt.window.file.size) pumpUpload(msg.job_id);
            }
            break;
          }
          case "file_done": {
            const dl = downloadBuffersRef.current.get(msg.job_id);
            if (dl) {
              if (msg.file_num !== 0 || dl.receivedBytes !== dl.totalBytes) {
                failTransfer(msg.job_id, tRef.current("remote.files.invalidDownload"));
                break;
              }
              downloadBuffersRef.current.delete(msg.job_id);
              try {
                triggerBrowserBlobDownload(dl.chunks, dl.name);
              } catch {
                failTransfer(msg.job_id, tRef.current("remote.files.saveFailed"));
                break;
              }
              setFileTransfers((prev) =>
                prev.map((tr) =>
                  tr.jobId === msg.job_id
                    ? { ...tr, status: "done", transferredBytes: dl.receivedBytes }
                    : tr,
                ),
              );
              showToastRef.current(
                tRef.current("remote.files.downloadDoneToast", { name: dl.name }),
                "success",
              );
            }
            const up = uploadRuntimeRef.current.get(msg.job_id);
            if (up) {
              if (!up.window.finishedSent || msg.file_num !== 0) {
                failTransfer(msg.job_id, tRef.current("remote.files.uploadFailed"));
                break;
              }
              settleUpload(msg.job_id, true);
              setFileTransfers((prev) =>
                prev.map((tr) =>
                  tr.jobId === msg.job_id
                    ? { ...tr, status: "done", transferredBytes: tr.totalBytes }
                    : tr,
                ),
              );
              showToastRef.current(
                tRef.current("remote.files.uploadDoneToast", { name: up.name }),
                "success",
              );
            }
            if (pendingFileRefreshJobsRef.current.delete(msg.job_id)) {
              setFileLoadingDir(true);
              sendWsJson({
                type: "file_read_dir",
                path: fileCurrentPathRef.current,
                include_hidden: fileIncludeHiddenRef.current,
              });
            }
            break;
          }
          case "file_error": {
            downloadBuffersRef.current.delete(msg.job_id);
            settleUpload(msg.job_id, false);
            pendingFileRefreshJobsRef.current.delete(msg.job_id);
            setFileLoadingDir(false);
            setFileTransfers((prev) =>
              prev.map((tr) =>
                tr.jobId === msg.job_id ? { ...tr, status: "error", error: msg.error } : tr,
              ),
            );
            if (msg.error) {
              showToastRef.current(msg.error, "error");
            }
            break;
          }
          case "closed": {
            cleanup();
            disconnectHandled = true;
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
            setEndReason(rawReason || tRef.current("remote.closed.defaultReason"));
            stageRef.current = "closed";
            setStage("closed");
            break;
          }
          case "error": {
            cleanup();
            disconnectHandled = true;
            const msgText = msg.message || tRef.current("remote.error.connectionLost");
            // Auth / permission / config errors should not auto-reconnect in a loop
            if (wasReadyRef.current && !intentionalDisconnectRef.current) {
              scheduleAutoReconnect(msgText, "error");
            } else {
              stageRef.current = "error";
              setEndReason(msgText);
              setStage("error");
            }
            break;
          }
        }
      };

      ws.onerror = () => {
        if (stale() || disconnectHandled) return;
        if (
          stageRef.current !== "closed" &&
          stageRef.current !== "error" &&
          stageRef.current !== "reconnecting"
        ) {
          disconnectHandled = true;
          scheduleAutoReconnect(tRef.current("remote.error.connectionLost"), "error");
        }
      };

      ws.onclose = () => {
        if (stale() || disconnectHandled) return;
        if (
          stageRef.current !== "closed" &&
          stageRef.current !== "error" &&
          stageRef.current !== "reconnecting"
        ) {
          disconnectHandled = true;
          scheduleAutoReconnect(tRef.current("remote.closed.defaultReason"), "closed");
        }
      };
    };

    void start().catch(() => {
      if (!stale()) scheduleAutoReconnect(tRef.current("remote.error.connectionLost"), "error");
    });

    // Warn before accidentally closing an active session or file transfer (do NOT kill WS on cancel!)
    const onBeforeUnload = (e: BeforeUnloadEvent) => {
      if (stageRef.current === "ready" || hasActiveFileTransferRef.current) {
        e.preventDefault();
        e.returnValue = "";
      }
    };

    // Perform clean WebSocket teardown only once the page is actually unloading
    const onPageHide = () => {
      intentionalDisconnectRef.current = true;
      clearReconnectTimers();
      cleanup();
    };

    window.addEventListener("beforeunload", onBeforeUnload);
    window.addEventListener("pagehide", onPageHide);

    return () => {
      clearReconnectTimers();
      window.removeEventListener("beforeunload", onBeforeUnload);
      window.removeEventListener("pagehide", onPageHide);
      cleanup();
    };
  }, [normalizedId, guestTicket, isGuest, sessionNonce, sendWsJson, clearReconnectTimers, pumpUpload, settleUpload, failTransfer, cancelTransfers]);

  const targetPlatform = useMemo(
    () => normalizeTargetPlatform(peerInfo?.platform || ticketInfo?.platform),
    [peerInfo?.platform, ticketInfo?.platform],
  );

  const releaseHeldKeys = useCallback((nonModifiersOnly = false) => {
    for (const [code, cmd] of pressedCodesRef.current) {
      if (nonModifiersOnly && isModifierCode(code)) continue;
      sendWsJson(releaseKey(cmd));
      pressedCodesRef.current.delete(code);
    }
  }, [sendWsJson]);

  // Global keyboard & window-blur forwarding while streaming
  useEffect(() => {
    if (stage !== "ready") return;

    const shouldSkipKeyCapture = (target: EventTarget | null): boolean => {
      if (clipboardOpen || filesOpen) return true;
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
        if (
          !isDrawerInput &&
          (shortcutMenuOpen || qualityMenuOpen || displayMenuOpen || clipboardOpen || filesOpen)
        ) {
          e.preventDefault();
          e.stopPropagation();
          setShortcutMenuOpen(false);
          setQualityMenuOpen(false);
          setDisplayMenuOpen(false);
          setClipboardOpen(false);
          if (filesOpen) closeFileDrawer();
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
      // Also release any held mouse buttons and touchpad drag lock on focus loss
      const heldButtons = Array.from(pressedMouseButtonsRef.current.values());
      pressedMouseButtonsRef.current.clear();
      const pt = lastRemotePointRef.current;
      for (const btn of heldButtons) {
        const upCmd = buildMouseButtonCmd(btn, false, pt.x, pt.y, []);
        if (upCmd) sendWsJson(upCmd);
      }
      touchpadRef.current.reset(sendWsJson);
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
    clipboardOpen,
    filesOpen,
    shortcutMenuOpen,
    qualityMenuOpen,
    displayMenuOpen,
    keyInputMode,
    swapCmdCtrl,
    targetPlatform,
    macClient,
    releaseHeldKeys,
    closeFileDrawer,
    sendWsJson,
  ]);

  // Native non-passive wheel listener on active video surface (fixes passive-listener preventDefault)
  useEffect(() => {
    const el: HTMLElement | null =
      decoderMode === "webcodecs" ? canvasRef.current : videoRef.current;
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
      if (readOnlyRef.current) {
        return;
      }
      if (touchpadMode && e.pointerType === "touch") {
        if (stageRef.current !== "ready") return;
        e.preventDefault();
        const displays = peerInfoRef.current?.displays;
        const disp = displays?.[currentDisplayRef.current] ?? displays?.[0];
        const moved = touchpadRef.current.onPointerMove(
          e.pointerId,
          e.clientX,
          e.clientY,
          disp,
          videoSizeRef.current.width,
          videoSizeRef.current.height,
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
      if (stageRef.current !== "ready") return;
      const pt = resolvePointerCoords(e.clientX, e.clientY, e.currentTarget);
      if (!pt) return;
      lastRemotePointRef.current = pt;
      pendingMoveRef.current = pt;
      if (moveRafRef.current === null) {
        moveRafRef.current = requestAnimationFrame(flushPendingMouseMove);
      }
    },
    [touchpadMode, resolvePointerCoords, flushPendingMouseMove, sendWsJson],
  );

  const handleSurfacePointerDown = useCallback(
    (e: ReactPointerEvent<HTMLElement>) => {
      if (stageRef.current !== "ready") return;
      if (readOnlyRef.current) {
        setShortcutMenuOpen(false);
        setQualityMenuOpen(false);
        setDisplayMenuOpen(false);
        if (!viewOnlyToastShownRef.current) {
          viewOnlyToastShownRef.current = true;
          showToastRef.current(tRef.current("remote.notice.viewOnlyClick"), "info");
        }
        return;
      }
      if (touchpadMode && e.pointerType === "touch") {
        e.preventDefault();
        setShortcutMenuOpen(false);
        setQualityMenuOpen(false);
        setDisplayMenuOpen(false);
        try {
          e.currentTarget.setPointerCapture(e.pointerId);
        } catch {
          // Ignore
        }
        const displays = peerInfoRef.current?.displays;
        const disp = displays?.[currentDisplayRef.current] ?? displays?.[0];
        touchpadRef.current.onPointerDown(
          e.pointerId,
          e.clientX,
          e.clientY,
          disp,
          videoSizeRef.current.width,
          videoSizeRef.current.height,
          sendWsJson,
        );
        const pos = touchpadRef.current.getCursorPosition();
        if (pos) setVirtualCursor({ x: pos.x, y: pos.y });
        return;
      }
      if (!e.isPrimary) return;
      e.preventDefault();
      setShortcutMenuOpen(false);
      setQualityMenuOpen(false);
      setDisplayMenuOpen(false);

      if (!clipboardOpen && !filesOpen) {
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
    },
    [
      touchpadMode,
      clipboardOpen,
      filesOpen,
      keyInputMode,
      swapCmdCtrl,
      cancelPendingMouseMove,
      resolvePointerCoords,
      sendWsJson,
    ],
  );

  const releasePointerButton = useCallback(
    (e: ReactPointerEvent<HTMLElement>) => {
      if (stageRef.current !== "ready" || readOnlyRef.current) return;
      if (touchpadMode && e.pointerType === "touch") {
        e.preventDefault();
        try {
          if (e.currentTarget.hasPointerCapture(e.pointerId)) {
            e.currentTarget.releasePointerCapture(e.pointerId);
          }
        } catch {
          // Ignore
        }
        touchpadRef.current.onPointerUpOrCancel(
          e.pointerId,
          e.type !== "pointerup",
          sendWsJson,
        );
        return;
      }
      const button = pressedMouseButtonsRef.current.get(e.pointerId);
      if (button === undefined) return;
      pressedMouseButtonsRef.current.delete(e.pointerId);
      e.preventDefault();
      try {
        if (e.currentTarget.hasPointerCapture(e.pointerId)) {
          e.currentTarget.releasePointerCapture(e.pointerId);
        }
      } catch {
        // Ignore
      }
      cancelPendingMouseMove();
      const pt = (e.type === "pointerup" && resolvePointerCoords(e.clientX, e.clientY, e.currentTarget))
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
    },
    [
      touchpadMode,
      swapCmdCtrl,
      cancelPendingMouseMove,
      resolvePointerCoords,
      sendWsJson,
    ],
  );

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
    setQualityMenuOpen(false);
    sendWsJson({ type: "set_quality", quality: next });
  };

  const handleCodecPreferenceChange = (nextPref: CodecPreference) => {
    setCodecPreference(nextPref);
    writeStorage(CODEC_STORAGE_KEY, nextPref);
    setQualityMenuOpen(false);
    if (stage === "ready" && probeInfo) {
      sendWsJson({ type: "set_codec", decoding: applyCodecPreference(probeInfo, nextPref) });
    }
  };

  const handleSwitchDisplay = (idx: number) => {
    setDisplayMenuOpen(false);
    if (idx === currentDisplayRef.current) return;
    preferredDisplayRef.current = idx;
    remoteCursorPosRef.current = null;
    setCurrentDisplay(idx);
    setHasVideoFrame(false);
    setWaitingFrameSlow(false);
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
    setWaitingFrameSlow(false);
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

  const handleDisconnect = () => {
    intentionalDisconnectRef.current = true;
    sessionPasswordRef.current = null;
    clearReconnectTimers();
    teardownRef.current?.();
    stageRef.current = "closed";
    setEndReason(t("remote.closed.defaultReason"));
    setStage("closed");
  };

  const handleManualReconnect = () => {
    clearReconnectTimers();
    intentionalDisconnectRef.current = false;
    reconnectAttemptRef.current = 0;
    setSessionNonce((n) => n + 1);
  };

  const handleCancelReconnect = () => {
    clearReconnectTimers();
    intentionalDisconnectRef.current = true;
    sessionPasswordRef.current = null;
    setEndReason(t("remote.closed.defaultReason"));
    setStage("closed");
  };

  const handleToggleAudio = async () => {
    if (!audioSupported) return;
    if (audioEnabled) {
      audioPlayerRef.current?.stop();
      setAudioEnabled(false);
      sendWsJson({ type: "set_audio", enabled: false });
      return;
    }
    if (!audioPlayerRef.current) {
      audioPlayerRef.current = new RemoteAudioPlayer((err) => {
        showToastRef.current(err, "error");
      });
    }
    const { sampleRate, channels } = audioFormatRef.current;
    const player = audioPlayerRef.current;
    const started = await player.start(sampleRate, channels);
    if (player !== audioPlayerRef.current) {
      player.destroy();
      return;
    }
    if (!started) {
      setAudioEnabled(false);
      return;
    }
    setAudioEnabled(true);
    sendWsJson({ type: "set_audio", enabled: true });
  };

  const handleTogglePrivacyMode = () => {
    sendWsJson({ type: "set_privacy_mode", enabled: !privacyModeOn });
  };

  const handleToggleTouchpadMode = () => {
    touchpadRef.current.reset(sendWsJson);
    setTouchpadMode(!touchpadMode);
    if (touchpadMode) setZoomScale(1);
    else setMobileBarOpen(true);
  };

  // File Transfer Drawer handlers
  const handleToggleFiles = () => {
    if (readOnly || !allowFileTransfer) return;
    if (filesOpen) return closeFileDrawer();
    setFilesOpen(true);
    setClipboardOpen(false);
    setShortcutMenuOpen(false);
    setQualityMenuOpen(false);
    setDisplayMenuOpen(false);
    if (fileChannelState === "idle" || fileChannelState === "closed" || fileChannelState === "error") {
      openFileChannel();
    }
  };

  const openFileChannel = () => {
    setFileChannelState("connecting");
    setFileChannelError("");
    sendWsJson({
      type: "file_open",
      path: fileCurrentPathRef.current,
      include_hidden: fileIncludeHiddenRef.current,
    });
  };

  const handleFileNavigate = (path: string) => {
    setFileLoadingDir(true);
    sendWsJson({
      type: "file_read_dir",
      path,
      include_hidden: fileIncludeHiddenRef.current,
    });
  };

  const handleFileRefresh = () => {
    setFileLoadingDir(true);
    sendWsJson({
      type: "file_read_dir",
      path: fileCurrentPathRef.current,
      include_hidden: fileIncludeHiddenRef.current,
    });
  };

  const handleFileToggleHidden = () => {
    const next = !fileIncludeHidden;
    setFileIncludeHidden(next);
    setFileLoadingDir(true);
    sendWsJson({
      type: "file_read_dir",
      path: fileCurrentPathRef.current,
      include_hidden: next,
    });
  };

  const filePlatform = peerInfo?.platform || ticketInfo?.platform || "";
  const handleFileCreateDir = (name: string) => {
    const jobId = nextFileJobIdRef.current++;
    pendingFileRefreshJobsRef.current.add(jobId);
    const fullPath = joinRemotePath(fileCurrentPathRef.current, name, filePlatform);
    sendWsJson({ type: "file_create_dir", job_id: jobId, path: fullPath });
  };

  const handleFileRename = (fullPath: string, newName: string) => {
    const jobId = nextFileJobIdRef.current++;
    pendingFileRefreshJobsRef.current.add(jobId);
    sendWsJson({ type: "file_rename", job_id: jobId, path: fullPath, new_name: newName });
  };

  const handleFileDelete = (entry: RemoteFileEntry, fullPath: string) => {
    const jobId = nextFileJobIdRef.current++;
    pendingFileRefreshJobsRef.current.add(jobId);
    const isDir = entry.entry_type === 0 || entry.entry_type === 2 || entry.entry_type === 3;
    if (isDir) {
      sendWsJson({ type: "file_remove_dir", job_id: jobId, path: fullPath, recursive: true });
    } else {
      sendWsJson({ type: "file_remove_file", job_id: jobId, path: fullPath });
    }
  };

  const appendTransferTasks = (tasks: FileTransferTask[]) => {
    setFileTransfers((prev) => {
      const active = prev.filter((tr) => tr.status === "active");
      const finished = prev.filter((tr) => tr.status !== "active").slice(0, 20);
      return [...tasks, ...active, ...finished];
    });
  };

  const handleFileDownload = (entry: RemoteFileEntry, fullPath: string) => {
    let reserved = 0;
    for (const dl of downloadBuffersRef.current.values()) reserved += dl.totalBytes;
    if (!validDownloadSize(entry.size, reserved)) {
      showToast(t("remote.files.tooLarge"), "error");
      return;
    }
    const jobId = nextFileJobIdRef.current++;
    downloadBuffersRef.current.set(jobId, {
      name: entry.name,
      chunks: [],
      totalBytes: entry.size,
      receivedBytes: 0,
    });
    appendTransferTasks([{
      jobId,
      direction: "download",
      name: entry.name,
      remotePath: fullPath,
      totalBytes: entry.size,
      transferredBytes: 0,
      startedAt: Date.now(),
      status: "active",
    }]);
    sendWsJson({ type: "file_download", job_id: jobId, path: fullPath });
  };

  const handleFileUpload = async (files: File[]) => {
    const pending = pendingUploadsRef.current;
    const dirPath = fileCurrentPathRef.current;
    if (!dirPath || files.length === 0) return;

    const existingNames = new Set(
      fileEntriesRef.current.map((e) => e.name.toLowerCase()),
    );
    const conflicts = files
      .map((f) => f.name)
      .filter((name) => existingNames.has(name.toLowerCase()));
    if (conflicts.length > 0) {
      const ok = await confirm({
        title: t("remote.files.overwriteConfirmTitle"),
        message: t("remote.files.overwriteConfirmMsg", {
          names: conflicts.slice(0, 4).join(", ") + (conflicts.length > 4 ? "…" : ""),
        }),
        confirmText: t("remote.files.overwriteBtn"),
        danger: true,
      });
      if (!ok || pendingUploadsRef.current !== pending || fileCurrentPathRef.current !== dirPath) return;
    }
    if (stageRef.current !== "ready" || readOnlyRef.current || fileChannelState !== "ready") return;

    const tasks = files.map((file): FileTransferTask => {
      const jobId = nextFileJobIdRef.current++;
      pending.set(jobId, { file, dirPath });
      return {
        jobId,
        direction: "upload",
        name: file.name,
        remotePath: joinRemotePath(dirPath, file.name, filePlatform),
        totalBytes: file.size,
        transferredBytes: 0,
        startedAt: Date.now(),
        status: "active",
      };
    });
    appendTransferTasks(tasks);
    pumpUploadStarts();
  };

  const handleCancelFileTransfer = (jobId: number) => {
    if (!pendingUploadsRef.current.delete(jobId)) {
      downloadBuffersRef.current.delete(jobId);
      sendWsJson({ type: "file_cancel", job_id: jobId });
      settleUpload(jobId, false);
    }
    setFileTransfers((prev) =>
      prev.map((tr) => (tr.jobId === jobId ? { ...tr, status: "cancelled" } : tr)),
    );
  };

  const handleCopyRemoteClipboard = async (text: string) => {
    if (!text || readOnlyRef.current) return;
    const ok = await copyToClipboard(text);
    if (ok) {
      setCopiedRemoteClip(text === remoteClipboard);
      showToast(t("remote.clipboard.copiedLocal"), "success");
      window.setTimeout(() => setCopiedRemoteClip(false), 1600);
    } else {
      showToast(t("common.copyFailed"), "error");
    }
  };

  // The protocol has no request IDs. Keep one outstanding push so a delayed
  // ACK can never be attributed to a different clipboard item.
  const pushClipboard = useCallback((payload: Parameters<typeof clipboardFrame>[0]) => {
    const ws = wsRef.current;
    if (readOnlyRef.current || stageRef.current !== "ready") return;
    if (pendingClipboardRef.current) {
      showToastRef.current(tRef.current("remote.clipboard.pending"), "warning");
      return;
    }
    const frame = clipboardFrame(payload);
    if (!frame) {
      showToastRef.current(tRef.current("remote.clipboard.tooLarge"), "error");
      return;
    }
    try {
      if (ws?.readyState !== WebSocket.OPEN) throw new Error();
      ws.send(frame);
      const timer = window.setTimeout(() => {
        if (pendingClipboardRef.current?.timer !== timer) return;
        pendingClipboardRef.current = null;
        staleClipboardAcksRef.current++;
        setClipboardPending(false);
        showToastRef.current(tRef.current("remote.clipboard.timeout"), "error");
      }, 15_000);
      staleClipboardAcksRef.current = 0;
      pendingClipboardRef.current = { image: payload.type === "clipboard_image", timer };
      setClipboardPending(true);
    } catch {
      showToastRef.current(tRef.current("remote.clipboard.pushFailed"), "error");
    }
  }, []);

  const handlePushClipboard = () => {
    if (localClipboardDraft) pushClipboard({ type: "clipboard", text: localClipboardDraft });
  };

  const handlePushClipboardImage = useCallback(
    async (blob: Blob) => {
      if (readOnlyRef.current) return;
      const attempt = attemptIdRef.current;
      try {
        let pngBlob = blob;
        if (blob.type !== "image/png") {
          const bitmap = await createImageBitmap(blob);
          const off = document.createElement("canvas");
          off.width = bitmap.width;
          off.height = bitmap.height;
          const ctx = off.getContext("2d");
          try {
            if (!ctx) throw new Error();
            ctx.drawImage(bitmap, 0, 0);
            const converted = await new Promise<Blob | null>((resolve) =>
              off.toBlob(resolve, "image/png"),
            );
            if (!converted) throw new Error();
            pngBlob = converted;
          } finally {
            bitmap.close();
          }
        }
        if (pngBlob.size > MAX_CLIPBOARD_PNG) {
          showToastRef.current(tRef.current("remote.clipboard.imageTooLarge"), "warning");
          return;
        }
        const buf = await pngBlob.arrayBuffer();
        if (attemptIdRef.current !== attempt) return;
        const bytes = new Uint8Array(buf);
        let binary = "";
        for (let i = 0; i < bytes.length; i += 0x8000) {
          binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
        }
        pushClipboard({ type: "clipboard_image", png_b64: btoa(binary) });
      } catch {
        showToastRef.current(tRef.current("remote.clipboard.readFailed"), "warning");
      }
    },
    [pushClipboard],
  );

  // Global image Ctrl+V / Cmd+V paste onto remote clipboard when focused on canvas
  useEffect(() => {
    if (stage !== "ready" || readOnly) return;
    const onPaste = (e: ClipboardEvent) => {
      const target = e.target as HTMLElement | null;
      if (
        target &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.isContentEditable)
      ) {
        return;
      }
      const items = e.clipboardData?.items;
      if (!items) return;
      for (const item of Array.from(items)) {
        if (item.type.startsWith("image/")) {
          const file = item.getAsFile();
          if (file) {
            e.preventDefault();
            void handlePushClipboardImage(file);
            return;
          }
        }
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [stage, readOnly, handlePushClipboardImage]);

  // Flush queued canvas-dropped files once the streaming file channel is ready & directory loaded
  useEffect(() => {
    if (
      fileChannelState !== "ready" ||
      fileLoadingDir ||
      pendingCanvasDropFilesRef.current.length === 0
    ) {
      return;
    }
    const queued = pendingCanvasDropFilesRef.current.splice(0);
    void handleFileUpload(queued);
  }, [fileChannelState, fileLoadingDir, handleFileUpload]);

  const handleCanvasDragEnter = (e: ReactDragEvent<HTMLElement>) => {
    if (stage !== "ready" || readOnly || !allowFileTransfer || filesOpen) return;
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    canvasDragDepthRef.current += 1;
    setCanvasDragging(true);
  };

  const handleCanvasDragOver = (e: ReactDragEvent<HTMLElement>) => {
    if (stage !== "ready" || readOnly || !allowFileTransfer || filesOpen) return;
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  };

  const handleCanvasDragLeave = (e: ReactDragEvent<HTMLElement>) => {
    if (!canvasDragging) return;
    e.preventDefault();
    canvasDragDepthRef.current = Math.max(0, canvasDragDepthRef.current - 1);
    if (canvasDragDepthRef.current === 0) {
      setCanvasDragging(false);
    }
  };

  const handleCanvasDrop = (e: ReactDragEvent<HTMLElement>) => {
    if (stage !== "ready" || readOnly || !allowFileTransfer || filesOpen) return;
    e.preventDefault();
    canvasDragDepthRef.current = 0;
    setCanvasDragging(false);

    const items = Array.from(e.dataTransfer.items ?? []);
    let skippedDir = false;
    const files: File[] = [];
    if (items.length > 0) {
      for (const item of items) {
        if (item.kind !== "file") continue;
        const entry = (
          item as DataTransferItem & { webkitGetAsEntry?: () => { isDirectory?: boolean } | null }
        ).webkitGetAsEntry?.();
        if (entry?.isDirectory) {
          skippedDir = true;
          continue;
        }
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    } else {
      files.push(...Array.from(e.dataTransfer.files ?? []));
    }
    if (skippedDir) {
      showToast(t("remote.files.folderDropUnsupported"), "warning");
    }
    if (files.length === 0) return;

    setClipboardOpen(false);
    setFilesOpen(true);
    if (fileChannelState === "ready" && !fileLoadingDir) {
      void handleFileUpload(files);
    } else {
      pendingCanvasDropFilesRef.current.push(...files);
      if (fileChannelState === "idle" || fileChannelState === "closed" || fileChannelState === "error") {
        openFileChannel();
      }
    }
  };

  const handleReadLocalClipboard = async () => {
    if (!navigator.clipboard?.readText) {
      showToast(t("remote.clipboard.readNeedsHttps"), "warning");
      return;
    }
    try {
      const txt = await navigator.clipboard.readText();
      if (txt) {
        setLocalClipboardDraft(txt);
      } else {
        showToast(t("remote.clipboard.readEmpty"), "info");
      }
    } catch {
      showToast(t("remote.clipboard.readFailed"), "warning");
    }
  };

  const displays = peerInfo?.displays ?? [];
  const secureContext = probeInfo?.secureContext ?? Boolean(window.isSecureContext);
  const cursorEmbedded = Boolean(activeDisplayInfo?.cursor_embedded);
  const effectiveCursor = readOnly
    ? "default"
    : cursorEmbedded
      ? "none"
      : activeCursorCss;

  const dpr = typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1;
  const surfaceStyle =
    scaleMode === "actual" && videoSize.width > 0 && videoSize.height > 0
      ? {
          width: `${Math.round(videoSize.width / dpr)}px`,
          height: `${Math.round(videoSize.height / dpr)}px`,
          cursor: effectiveCursor,
        }
      : {
          cursor: effectiveCursor,
          ...(zoomScale > 1.01
            ? {
                transform: `scale(${zoomScale})`,
                transformOrigin: "center center",
              }
            : {}),
        };

  const surfaceClass =
    scaleMode === "fit"
      ? "h-full w-full object-contain touch-none select-none"
      : "m-auto block max-w-none touch-none select-none";

  const showImeBar =
    stage === "ready" &&
    !readOnly &&
    keyInputMode === "text" &&
    !clipboardOpen &&
    !filesOpen &&
    !mobileBarOpen;
  const showUacBanner = stage === "ready" && uacActive;
  const showMobileBar =
    stage === "ready" && !readOnly && mobileBarOpen && !clipboardOpen && !filesOpen;
  const hasActiveFileTransfer = fileTransfers.some((tr) => tr.status === "active");

  const [surfaceSize, setSurfaceSize] = useState({ width: 0, height: 0 });
  useEffect(() => {
    const surface = canvasRef.current ?? videoRef.current;
    if (!surface || !touchpadMode) return;
    const observer = new ResizeObserver(([entry]) => {
      setSurfaceSize({ width: entry.contentRect.width, height: entry.contentRect.height });
    });
    observer.observe(surface);
    return () => observer.disconnect();
  }, [decoderMode, touchpadMode]);

  const displayWidth = activeDisplayInfo?.width || videoSize.width;
  const displayHeight = activeDisplayInfo?.height || videoSize.height;
  const originX = activeDisplayInfo?.x ?? 0;
  const originY = activeDisplayInfo?.y ?? 0;
  useEffect(() => {
    if (!touchpadMode || stage !== "ready" || !displayWidth || !displayHeight) return;
    const displays = peerInfoRef.current?.displays;
    const selected = displays?.[currentDisplay] ?? displays?.[0];
    setZoomScale(1);
    setVirtualCursor(remoteCursorPosRef.current ??
      touchpadRef.current.recenter(selected, displayWidth, displayHeight, sendWsJson));
  }, [currentDisplay, displayWidth, displayHeight, originX, originY, stage, touchpadMode, sendWsJson]);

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

  return (
    <div className="fixed inset-0 flex flex-col overflow-hidden bg-slate-950 text-slate-100 select-none">
      <RemoteHud
        stage={stage}
        displayName={displayName}
        normalizedId={normalizedId}
        transport={transport}
        routeReason={routeReason}
        decoderMode={decoderMode}
        probeInfo={probeInfo}
        targetPlatform={targetPlatform}
        sasEnabled={peerInfo?.sas_enabled}
        stats={stats}
        rttMs={rttMs}
        displays={displays}
        currentDisplay={currentDisplay}
        quality={quality}
        codecPreference={codecPreference}
        scaleMode={scaleMode}
        keyInputMode={keyInputMode}
        swapCmdCtrl={swapCmdCtrl}
        isFullscreen={isFullscreen}
        hudPinned={hudPinned}
        hudVisible={hudVisible}
        shortcutMenuOpen={shortcutMenuOpen}
        qualityMenuOpen={qualityMenuOpen}
        displayMenuOpen={displayMenuOpen}
        clipboardOpen={clipboardOpen}
        clipboardUnread={clipboardUnread}
        filesOpen={filesOpen}
        hasActiveFileTransfer={hasActiveFileTransfer}
        audioSupported={audioSupported}
        audioEnabled={audioEnabled}
        privacySupported={Boolean(peerInfo?.privacy_mode_supported)}
        privacyModeOn={privacyModeOn}
        terminalSupported={Boolean(peerInfo?.terminal_supported)}
        touchpadMode={touchpadMode}
        mobileBarOpen={mobileBarOpen}
        zoomScale={zoomScale}
        readOnly={readOnly}
        allowFileTransfer={allowFileTransfer}
        expiresAt={expiresAt}
        isGuest={isGuest}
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
        onCodecPreferenceChange={handleCodecPreferenceChange}
        onToggleKeyInputMode={handleToggleKeyInputMode}
        onToggleSwapCmdCtrl={handleToggleSwapCmdCtrl}
        onToggleScaleMode={() => {
          setZoomScale(1);
          setScaleMode((m) => (m === "fit" ? "actual" : "fit"));
        }}
        onToggleShortcutMenu={() => {
          setShortcutMenuOpen((v) => !v);
          setQualityMenuOpen(false);
          setDisplayMenuOpen(false);
        }}
        onSendShortcut={handleSendShortcut}
        onRefreshVideo={handleRefreshVideo}
        onToggleAudio={() => void handleToggleAudio()}
        onToggleFiles={handleToggleFiles}
        onTogglePrivacyMode={handleTogglePrivacyMode}
        onOpenTerminal={() => openWebTerminalTab(normalizedId)}
        onToggleTouchpadMode={handleToggleTouchpadMode}
        onToggleMobileBar={() => setMobileBarOpen((v) => !v)}
        onResetZoom={() => setZoomScale(1)}
        onToggleClipboard={() => {
          if (filesOpen) closeFileDrawer();
          if (!clipboardOpen) setClipboardUnread(false);
          setClipboardOpen(!clipboardOpen);
        }}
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
                  const text = e.data || e.currentTarget.value;
                  e.currentTarget.value = "";
                  const cmd = buildTextSequenceCmd(text);
                  if (cmd) sendWsJson(cmd);
                }}
                onInput={(e) => {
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
                }}
              />
            </div>
          )}
        </div>
      )}

      {/* Subtle HTTP Compatibility Hint (only shown on non-HTTPS origins) */}
      {stage === "ready" &&
        decoderMode === "mse" &&
        !secureContext &&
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

      {/* Bidirectional Text & Image Clipboard Drawer */}
      {stage === "ready" && !readOnly && clipboardOpen && (
        <RemoteClipboardDrawer
          remoteClipboard={remoteClipboard}
          remoteClipboardImage={remoteClipboardImage}
          localClipboardDraft={localClipboardDraft}
          copiedRemoteClip={copiedRemoteClip}
          secureContext={secureContext}
          autoSyncLocal={autoSyncLocalClip}
          onToggleAutoSyncLocal={(enabled) => {
            setAutoSyncLocalClip(enabled);
            writeStorage("rustdeck_clip_autosync", enabled ? "1" : "0");
          }}
          onChangeLocalDraft={setLocalClipboardDraft}
          history={clipboardHistory}
          pending={clipboardPending}
          onCopyRemote={(text) => void handleCopyRemoteClipboard(text)}
          onReadLocal={() => void handleReadLocalClipboard()}
          onPush={handlePushClipboard}
          onPushImage={(blob) => void handlePushClipboardImage(blob)}
          onClearRemoteImage={() => setRemoteClipboardImage(null)}
          onClose={() => setClipboardOpen(false)}
        />
      )}

      {/* Streaming File Transfer Drawer */}
      {stage === "ready" && filesOpen && (
        <RemoteFileDrawer
          channelState={fileChannelState}
          channelError={fileChannelError}
          currentPath={fileCurrentPath}
          platform={filePlatform}
          entries={fileEntries}
          loadingDir={fileLoadingDir}
          includeHidden={fileIncludeHidden}
          transfers={fileTransfers}
          onRetryOpen={openFileChannel}
          onNavigate={handleFileNavigate}
          onRefresh={handleFileRefresh}
          onToggleHidden={handleFileToggleHidden}
          onCreateDir={handleFileCreateDir}
          onRename={handleFileRename}
          onDelete={handleFileDelete}
          onDownload={handleFileDownload}
          onUploadFiles={(files) => void handleFileUpload(files)}
          onCancelTransfer={handleCancelFileTransfer}
          onClearFinishedTransfers={() =>
            setFileTransfers((prev) => prev.filter((tr) => tr.status === "active"))
          }
          onNotify={(msg, tone) => showToast(msg, tone)}
          onClose={closeFileDrawer}
        />
      )}

      {/* Mobile / Tablet Quick-Key Bar */}
      {showMobileBar && (
        <RemoteMobileBar
          targetPlatform={targetPlatform}
          onSendKeyCmd={sendWsJson}
          onClose={() => setMobileBarOpen(false)}
        />
      )}

      {/* Video Render Surface */}
      <main
        onDragEnter={handleCanvasDragEnter}
        onDragOver={handleCanvasDragOver}
        onDragLeave={handleCanvasDragLeave}
        onDrop={handleCanvasDrop}
        className={`relative flex flex-1 ${
          scaleMode === "actual"
            ? "overflow-auto bg-black"
            : "items-center justify-center overflow-hidden bg-black"
        }`}
      >
        {canvasDragging && (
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
            onLostPointerCapture={releasePointerButton}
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
            onLostPointerCapture={releasePointerButton}
          />
        )}

        {/* Synced Virtual Cursor Indicator in Touchpad Mode when remote cursor isn't embedded */}
        {virtualCursorPosition && scaleMode === "fit" && (
          <div
            aria-hidden="true"
            className="pointer-events-none absolute z-20 -translate-x-1/2 -translate-y-1/2"
            style={virtualCursorPosition}
          >
            <div className="h-4 w-4 rounded-full border-2 border-cyan-300 bg-cyan-400/25 shadow-[0_0_10px_rgba(34,211,238,0.85)]" />
          </div>
        )}
      </main>

      {/* Fixed-viewport Watermark & Overlays (stay centered & full-screen even in 1:1 scroll mode) */}
      {stage === "ready" && <RemoteWatermark text={watermarkText} />}

      <RemoteOverlays
        stage={stage}
        displayName={displayName}
        normalizedId={normalizedId}
        hasVideoFrame={hasVideoFrame}
        waitingFrameSlow={waitingFrameSlow}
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
        onCancelReconnect={handleCancelReconnect}
        onDisconnect={handleDisconnect}
        onExitToConsole={onExitToConsole}
      />
    </div>
  );
}
