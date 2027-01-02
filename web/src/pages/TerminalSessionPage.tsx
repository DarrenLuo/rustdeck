import { useCallback, useEffect, useEffectEvent, useRef, useState, type FormEvent } from "react";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal as XTerm } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import {
  AlertTriangle,
  ArrowLeft,
  ClipboardPaste,
  Copy,
  KeyRound,
  Loader2,
  Minus,
  Plus,
  PowerOff,
  RefreshCw,
  ShieldAlert,
  Terminal as TerminalIcon,
  Wifi,
} from "lucide-react";
import {
  buildRemoteWsUrl,
  isPeerTwoFactorChallenge,
  createRemoteTicket,
  openWebRemoteTab,
  type RemotePeerInfo,
  type TerminalServerEvent,
} from "../api/remote";
import { PasswordInput } from "../components/PasswordInput";
import type { RemoteEndReasonCode } from "../components/remote/RemoteOverlays";
import { useForceDarkDocument } from "../components/ThemeProvider";
import { useToast } from "../components/ToastProvider";
import { useI18n, type TranslationKey } from "../i18n";
import { terminalFrames, WS_BIN_TERMINAL_DATA } from "../remote/terminal";
import { cleanDeviceId, copyToClipboard, formatRustDeskId } from "../utils/format";

interface TerminalSessionPageProps {
  deviceId: string;
  onExitToConsole: () => void;
}

type TermStage =
  | "connecting"
  | "handshaking"
  | "auth_required"
  | "waiting_approval"
  | "auth_2fa"
  | "ready"
  | "closed"
  | "error";

type ShellState = "opening" | "running" | "failed" | "exited";

const ROUTE_REASON_KEYS: Record<string, TranslationKey> = {
  web_lan_direct: "dashboard.activeConns.reason.web_lan_direct",
  web_lan_fallback: "dashboard.activeConns.reason.web_lan_fallback",
  web_relay: "dashboard.activeConns.reason.web_relay",
};

export default function TerminalSessionPage({
  deviceId,
  onExitToConsole,
}: TerminalSessionPageProps) {
  useForceDarkDocument();
  const { t } = useI18n();
  const { showToast } = useToast();
  const translateNow = useEffectEvent((...args: Parameters<typeof t>) => t(...args));
  const notifyToast = useEffectEvent(
    (message: string, type: Parameters<typeof showToast>[1] = "info") => {
      showToast(message, type);
    },
  );

  const normalizedId = cleanDeviceId(deviceId);
  const termHostRef = useRef<HTMLDivElement | null>(null);
  const xtermRef = useRef<XTerm | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const wsRef = useRef<WebSocket | null>(null);
  const ticketAbortRef = useRef<AbortController | null>(null);
  const [shell, setShell] = useState<ShellState>("opening");
  const [openError, setOpenError] = useState("");
  const shellRef = useRef<ShellState>("opening");
  const changeShell = useCallback((state: ShellState) => {
    shellRef.current = state;
    setShell(state);
  }, []);
  const sessionSeqRef = useRef(0);

  const [stage, setStage] = useState<TermStage>("connecting");
  const [hostname, setHostname] = useState("");
  const [peerInfo, setPeerInfo] = useState<RemotePeerInfo | null>(null);
  const [transport, setTransport] = useState<"direct" | "relay" | null>(null);
  const [routeReason, setRouteReason] = useState("");
  const [rttMs, setRttMs] = useState<number | null>(null);
  const [pid, setPid] = useState<number | null>(null);
  const [exitCode, setExitCode] = useState<number | null>(null);
  const [fontSize, setFontSize] = useState(14);

  const [authReason, setAuthReason] = useState("");
  const [authPassword, setAuthPassword] = useState("");
  const [rememberPassword, setRememberPassword] = useState(false);
  const [auth2faCode, setAuth2faCode] = useState("");
  const [auth2faMessage, setAuth2faMessage] = useState("");
  const [authSubmitting, setAuthSubmitting] = useState(false);
  const [endReason, setEndReason] = useState("");
  const [endReasonCode, setEndReasonCode] = useState<RemoteEndReasonCode>(null);

  const sendJson = useCallback((payload: unknown) => {
    const ws = wsRef.current;
    if (ws && ws.readyState === WebSocket.OPEN) {
      ws.send(JSON.stringify(payload));
    }
  }, []);

  const sendRawInput = useCallback((text: string) => {
    if (!text || shellRef.current !== "running") return;
    const ws = wsRef.current;
    try {
      // WebSocket.send enqueues synchronously, preserving order across onData calls.
      for (const frame of terminalFrames(text)) {
        if (!ws || ws.readyState !== WebSocket.OPEN) throw new Error();
        ws.send(frame);
        if (ws.readyState !== WebSocket.OPEN) throw new Error();
      }
    } catch {
      notifyToast(translateNow("remote.terminal.inputFailed"), "error");
    }
  }, []);

  // Mount xterm.js once
  useEffect(() => {
    const host = termHostRef.current;
    if (!host) return;
    const term = new XTerm({
      cursorBlink: true,
      fontSize: 14,
      fontFamily:
        '"JetBrains Mono", "Cascadia Code", "Fira Code", ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
      theme: {
        background: "#070b14",
        foreground: "#e2e8f0",
        cursor: "#38bdf8",
        selectionBackground: "rgba(56, 189, 248, 0.28)",
        black: "#0f172a",
        red: "#fb7185",
        green: "#34d399",
        yellow: "#fbbf24",
        blue: "#60a5fa",
        magenta: "#c084fc",
        cyan: "#22d3ee",
        white: "#f1f5f9",
      },
      scrollback: 5000,
    });
    const fit = new FitAddon();
    term.loadAddon(fit);
    term.open(host);
    try {
      fit.fit();
    } catch {
      // Initial layout fit retries via ResizeObserver
    }

    const onDataDisposable = term.onData((data) => {
      sendRawInput(data);
    });

    xtermRef.current = term;
    fitRef.current = fit;

    let resizeTimer: number | null = null;
    const notifyResize = () => {
      if (resizeTimer !== null) window.clearTimeout(resizeTimer);
      resizeTimer = window.setTimeout(() => {
        resizeTimer = null;
        try {
          fit.fit();
          sendJson({
            type: "resize",
            terminal_id: 0,
            rows: term.rows,
            cols: term.cols,
          });
        } catch {
          // Ignore transient hidden container resize
        }
      }, 60);
    };

    const observer = new ResizeObserver(notifyResize);
    observer.observe(host);
    window.addEventListener("resize", notifyResize);

    return () => {
      if (resizeTimer !== null) window.clearTimeout(resizeTimer);
      window.removeEventListener("resize", notifyResize);
      observer.disconnect();
      onDataDisposable.dispose();
      term.dispose();
      xtermRef.current = null;
      fitRef.current = null;
    };
  }, [sendJson, sendRawInput]);

  // Apply font size changes cleanly
  useEffect(() => {
    const term = xtermRef.current;
    const fit = fitRef.current;
    if (!term || !fit) return;
    term.options.fontSize = fontSize;
    try {
      fit.fit();
      sendJson({ type: "resize", terminal_id: 0, rows: term.rows, cols: term.cols });
    } catch {
      // Ignore
    }
  }, [fontSize, sendJson]);

  const resetAuthInputs = useCallback(() => {
    setAuthPassword("");
    setAuth2faCode("");
    setAuth2faMessage("");
    setAuthSubmitting(false);
  }, []);

  const connect = useCallback(async () => {
    const seq = ++sessionSeqRef.current;
    ticketAbortRef.current?.abort();
    const ticketAbort = new AbortController();
    ticketAbortRef.current = ticketAbort;
    if (wsRef.current) {
      try {
        wsRef.current.close();
      } catch {
        // Ignore
      }
      wsRef.current = null;
    }

    changeShell("opening");
    setOpenError("");
    setStage("connecting");
    setEndReason("");
    setEndReasonCode(null);
    setAuthReason("");
    resetAuthInputs();
    setPid(null);
    setExitCode(null);
    setTransport(null);
    setRouteReason("");
    setRttMs(null);
    xtermRef.current?.reset();

    if (!normalizedId) {
      setStage("error");
      setEndReason(translateNow("remote.error.invalidDevice"));
      return;
    }

    try {
      const ticketRes = await createRemoteTicket(normalizedId, "terminal", ticketAbort.signal);
      if (ticketAbort.signal.aborted || seq !== sessionSeqRef.current) return;
      if (ticketRes.hostname) setHostname(ticketRes.hostname);

      const ws = new WebSocket(buildRemoteWsUrl(ticketRes.ticket));
      ws.binaryType = "arraybuffer";
      wsRef.current = ws;

      ws.onopen = () => {
        if (seq !== sessionSeqRef.current) {
          ws.close();
          return;
        }
        const term = xtermRef.current;
        ws.send(
          JSON.stringify({
            type: "hello",
            rows: term?.rows || 24,
            cols: term?.cols || 80,
            use_saved_password: ticketRes.has_saved_password,
          }),
        );
      };

      ws.onmessage = (ev) => {
        if (seq !== sessionSeqRef.current) return;
        if (ev.data instanceof ArrayBuffer) {
          const bytes = new Uint8Array(ev.data);
          if (bytes.length >= 2 && bytes[0] === WS_BIN_TERMINAL_DATA) {
            xtermRef.current?.write(bytes.subarray(2));
          }
          return;
        }
        if (typeof ev.data !== "string") return;
        try {
          const msg = JSON.parse(ev.data) as TerminalServerEvent;
          switch (msg.type) {
            case "status": {
              if (msg.transport === "direct" || msg.transport === "relay") {
                setTransport(msg.transport);
              }
              if (typeof msg.route_reason === "string") {
                setRouteReason(msg.route_reason);
              }
              if (msg.stage === "waiting_approval") setStage("waiting_approval");
              else if (msg.stage === "handshaking" || msg.stage === "authenticating") {
                setStage("handshaking");
              } else {
                setStage("connecting");
              }
              break;
            }
            case "auth_waiting_accept": {
              setAuthSubmitting(false);
              setStage("waiting_approval");
              break;
            }
            case "auth_required": {
              resetAuthInputs();
              const reasonText =
                msg.message || (msg.reason === "wrong_password" ? translateNow("remote.auth.wrongPassword") : "");
              setAuthReason(reasonText);
              if (msg.transport === "direct" || msg.transport === "relay") {
                setTransport(msg.transport);
              }
              if (typeof msg.route_reason === "string") {
                setRouteReason(msg.route_reason);
              }
              setStage(
                isPeerTwoFactorChallenge(msg.reason) || isPeerTwoFactorChallenge(msg.message)
                  ? "auth_2fa"
                  : "auth_required",
              );
              break;
            }
            case "tfa_check":
            case "auth_2fa_required": {
              resetAuthInputs();
              if (typeof msg.message === "string") setAuth2faMessage(msg.message);
              setStage("auth_2fa");
              break;
            }
            case "ready": {
              resetAuthInputs();
              if (msg.transport === "direct" || msg.transport === "relay") {
                setTransport(msg.transport);
              }
              if (typeof msg.route_reason === "string") {
                setRouteReason(msg.route_reason);
              }
              if (msg.peer_info) {
                setPeerInfo(msg.peer_info);
                if (msg.peer_info.hostname) setHostname(msg.peer_info.hostname);
              }
              if (msg.password_saved === true) {
                setRememberPassword(false);
                notifyToast(translateNow("remote.auth.passwordSavedToast"), "success");
              }
              setStage("ready");
              window.setTimeout(() => {
                fitRef.current?.fit();
                xtermRef.current?.focus();
              }, 30);
              break;
            }
            case "terminal_opened": {
              if (msg.success !== true) {
                const err = msg.message || translateNow("remote.terminal.openFailed");
                changeShell("failed");
                setOpenError(err);
              } else {
                changeShell("running");
                if (typeof msg.pid === "number" && msg.pid > 0) setPid(msg.pid);
                xtermRef.current?.focus();
              }
              break;
            }
            case "terminal_closed": {
              const code = typeof msg.exit_code === "number" ? msg.exit_code : 0;
              changeShell("exited");
              setPid(null);
              setExitCode(code);
              xtermRef.current?.writeln(
                `\r\n\x1b[33m[RustDeck] ${translateNow("remote.terminal.processExited", { code })}\x1b[0m`,
              );
              break;
            }
            case "terminal_error": {
              const err = msg.message || translateNow("remote.terminal.openFailed");
              if (shellRef.current === "opening") {
                changeShell("failed");
                setOpenError(err);
              } else {
                notifyToast(err, "error");
              }
              break;
            }
            case "pong":
            case "rtt": {
              if (typeof msg.rtt_ms === "number") setRttMs(msg.rtt_ms);
              break;
            }
            case "notice": {
              const text = msg.text || msg.title;
              if (text) notifyToast(text, "info");
              break;
            }
            case "closed": {
              resetAuthInputs();
              changeShell("exited");
              setEndReason(typeof msg.reason === "string" ? msg.reason : "");
              if (msg.reason_code === "admin_kicked") {
                setEndReasonCode("admin_kicked");
              } else if (msg.reason_code === "session_expired") {
                setEndReasonCode("session_expired");
              } else if (msg.reason_code === "share_expired") {
                setEndReasonCode("share_expired");
              } else {
                setEndReasonCode(null);
              }
              setStage("closed");
              break;
            }
            case "error": {
              resetAuthInputs();
              changeShell("exited");
              setEndReason(typeof msg.message === "string" ? msg.message : "");
              setStage("error");
              break;
            }
          }
        } catch {
          // Ignore non-JSON frames
        }
      };

      ws.onclose = () => {
        if (seq !== sessionSeqRef.current) return;
        resetAuthInputs();
        changeShell("exited");
        setStage((prev) => (prev === "error" || prev === "closed" ? prev : "closed"));
      };
    } catch (err) {
      if (ticketAbort.signal.aborted || seq !== sessionSeqRef.current) return;
      setEndReason(err instanceof Error ? err.message : translateNow("remote.error.connectionLost"));
      setStage("error");
    }
  }, [normalizedId, changeShell, resetAuthInputs]);

  useEffect(() => {
    void connect();
    return () => {
      sessionSeqRef.current += 1;
      ticketAbortRef.current?.abort();
      ticketAbortRef.current = null;
      if (wsRef.current) {
        try {
          wsRef.current.close();
        } catch {
          // Ignore
        }
        wsRef.current = null;
      }
    };
  }, [connect]);

  // Warn before accidentally closing a live terminal session tab
  useEffect(() => {
    if (stage !== "ready" || shell !== "running") return;
    const onBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = "";
    };
    window.addEventListener("beforeunload", onBeforeUnload);
    return () => window.removeEventListener("beforeunload", onBeforeUnload);
  }, [stage, shell]);

  useEffect(() => {
    const previousTitle = document.title;
    const titleHost = hostname || formatRustDeskId(normalizedId);
    document.title = `${titleHost} — ${t("remote.terminal.title")} — RustDeck`;
    return () => { document.title = previousTitle; };
  }, [hostname, normalizedId, t]);

  const handleSubmitAuth = (e: FormEvent) => {
    e.preventDefault();
    if (authSubmitting || !authPassword) return;
    setAuthSubmitting(true);
    sendJson({
      type: "auth",
      password: authPassword,
      remember_password: rememberPassword,
    });
  };

  const handleRequestApproval = () => {
    if (authSubmitting) return;
    setAuthSubmitting(true);
    sendJson({ type: "auth", request_approval: true });
  };

  const handleSubmit2fa = (e: FormEvent) => {
    e.preventDefault();
    if (authSubmitting || !auth2faCode.trim()) return;
    setAuthSubmitting(true);
    sendJson({ type: "auth_2fa", code: auth2faCode.trim() });
  };

  const handleCopySelection = async () => {
    const sel = xtermRef.current?.getSelection() || "";
    if (!sel) {
      showToast(t("remote.terminal.noSelection"), "info");
      return;
    }
    const ok = await copyToClipboard(sel);
    showToast(ok ? t("common.copied") : t("common.copyFailed"), ok ? "success" : "error");
  };

  const handlePasteClipboard = async () => {
    if (!navigator.clipboard?.readText) {
      showToast(t("remote.clipboard.readNeedsHttps"), "warning");
      return;
    }
    try {
      const seq = sessionSeqRef.current;
      const txt = await navigator.clipboard.readText();
      if (txt && seq === sessionSeqRef.current && shellRef.current === "running") {
        xtermRef.current?.paste(txt);
        xtermRef.current?.focus();
      }
    } catch {
      showToast(t("remote.clipboard.readFailed"), "warning");
    }
  };

  const handleReopenShell = () => {
    if (shellRef.current === "opening" || wsRef.current?.readyState !== WebSocket.OPEN) return;
    changeShell("opening");
    setOpenError("");
    setPid(null);
    setExitCode(null);
    const term = xtermRef.current;
    sendJson({
      type: "open",
      terminal_id: 0,
      rows: term?.rows || 24,
      cols: term?.cols || 80,
    });
    term?.focus();
  };

  const handleDisconnect = () => {
    sessionSeqRef.current += 1;
    resetAuthInputs();
    changeShell("exited");
    sendJson({ type: "disconnect" });
    wsRef.current?.close();
    setStage("closed");
    setEndReason(t("remote.closed.defaultReason"));
  };

  const displayName = hostname || formatRustDeskId(normalizedId);
  const routeLabelKey = routeReason ? ROUTE_REASON_KEYS[routeReason] : undefined;
  const routeLabel = routeLabelKey
    ? t(routeLabelKey)
    : transport === "direct"
      ? t("remote.hud.transportDirect")
      : transport === "relay"
        ? t("remote.hud.transportRelay")
        : "";

  return (
    <div className="force-dark fixed inset-0 flex flex-col bg-[#070b14] text-slate-100">
      {/* Top Terminal Bar */}
      <header className="flex flex-wrap items-center justify-between gap-2 border-b border-slate-800/90 bg-slate-900/95 px-3 py-2 text-xs">
        <div className="flex min-w-0 items-center gap-2.5">
          <button
            type="button"
            onClick={onExitToConsole}
            className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2.5 py-1 text-slate-200 transition hover:bg-slate-700"
          >
            <ArrowLeft className="h-3.5 w-3.5" aria-hidden="true" />
            <span className="hidden sm:inline">{t("remote.page.backConsole")}</span>
          </button>

          <div className="flex min-w-0 items-center gap-2">
            <span
              className={`h-2 w-2 shrink-0 rounded-full ${
                stage === "ready"
                  ? "bg-emerald-400 shadow-[0_0_8px_rgba(52,211,153,0.8)]"
                  : stage === "error"
                    ? "bg-rose-400"
                    : stage === "closed"
                      ? "bg-slate-500"
                      : "animate-pulse bg-amber-400"
              }`}
            />
            <TerminalIcon className="h-4 w-4 shrink-0 text-emerald-400" aria-hidden="true" />
            <span className="truncate font-semibold text-slate-100">{displayName}</span>
            <span className="hidden font-mono text-[11px] text-slate-400 md:inline">
              {formatRustDeskId(normalizedId)}
            </span>
            {peerInfo?.platform && (
              <span className="hidden rounded-md border border-slate-700 bg-slate-800/80 px-1.5 py-0.5 text-[10px] text-slate-300 lg:inline">
                {peerInfo.platform}
              </span>
            )}
            {pid !== null && (
              <span className="hidden font-mono text-[10px] text-slate-400 xl:inline">
                PID {pid}
              </span>
            )}
          </div>
        </div>

        <div className="flex items-center gap-1.5">
          {routeLabel && (
            <span
              className={`hidden items-center gap-1 rounded-lg border px-2 py-1 font-mono text-[11px] sm:inline-flex ${
                transport === "direct"
                  ? "border-emerald-500/35 bg-emerald-500/10 text-emerald-300"
                  : "border-amber-500/35 bg-amber-500/10 text-amber-300"
              }`}
            >
              <Wifi className="h-3 w-3" aria-hidden="true" />
              <span>{routeLabel}</span>
              {rttMs !== null && <span className="text-slate-400">· {rttMs}ms</span>}
            </span>
          )}

          {stage === "ready" && (
            <>
              <div className="hidden items-center rounded-lg border border-slate-700 bg-slate-800/70 sm:inline-flex">
                <button
                  type="button"
                  onClick={() => setFontSize((s) => Math.max(11, s - 1))}
                  title={t("remote.terminal.fontSmaller")}
                  aria-label={t("remote.terminal.fontSmaller")}
                  className="p-1.5 text-slate-300 hover:bg-slate-700 hover:text-white"
                >
                  <Minus className="h-3 w-3" />
                </button>
                <span className="px-1.5 font-mono text-[11px] tabular-nums text-slate-300">
                  {fontSize}px
                </span>
                <button
                  type="button"
                  onClick={() => setFontSize((s) => Math.min(22, s + 1))}
                  title={t("remote.terminal.fontLarger")}
                  aria-label={t("remote.terminal.fontLarger")}
                  className="p-1.5 text-slate-300 hover:bg-slate-700 hover:text-white"
                >
                  <Plus className="h-3 w-3" />
                </button>
              </div>

              <button
                type="button"
                onClick={() => void handleCopySelection()}
                title={t("remote.terminal.copySelection")}
                className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 hover:bg-slate-700"
              >
                <Copy className="h-3.5 w-3.5" aria-hidden="true" />
                <span className="hidden md:inline">{t("common.copy")}</span>
              </button>
              <button
                type="button"
                disabled={shell !== "running"}
                onClick={() => void handlePasteClipboard()}
                title={t("remote.terminal.pasteClipboard")}
                className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-slate-200 transition-colors hover:bg-slate-700 disabled:cursor-not-allowed disabled:opacity-45"
              >
                <ClipboardPaste className="h-3.5 w-3.5" aria-hidden="true" />
                <span className="hidden md:inline">{t("remote.terminal.paste")}</span>
              </button>

              {exitCode !== null && (
                <button
                  type="button"
                  onClick={handleReopenShell}
                  className="inline-flex items-center gap-1 rounded-lg bg-emerald-600 px-2.5 py-1 font-medium text-white hover:bg-emerald-500"
                >
                  <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
                  <span>{t("remote.terminal.reopenShell")}</span>
                </button>
              )}

              <button
                type="button"
                onClick={() => openWebRemoteTab(normalizedId)}
                className="hidden items-center gap-1 rounded-lg border border-blue-500/35 bg-blue-500/10 px-2.5 py-1 text-blue-300 hover:bg-blue-500/20 lg:inline-flex"
              >
                <span>{t("remote.terminal.openDesktop")}</span>
              </button>

              <button
                type="button"
                onClick={handleDisconnect}
                className="inline-flex items-center gap-1 rounded-lg border border-rose-500/40 bg-rose-500/15 px-2.5 py-1 text-rose-200 hover:bg-rose-500/25"
              >
                <PowerOff className="h-3.5 w-3.5" aria-hidden="true" />
                <span className="hidden sm:inline">{t("remote.page.disconnect")}</span>
              </button>
            </>
          )}
        </div>
      </header>

      {stage === "ready" && shell === "failed" && (
        <div
          role="alert"
          className="flex flex-wrap items-center justify-between gap-3 border-b border-rose-500/30 bg-rose-500/12 px-4 py-2.5 text-[13px] text-rose-200"
        >
          <span className="inline-flex items-center gap-2 font-medium">
            <AlertTriangle className="h-4 w-4 shrink-0 text-rose-400" aria-hidden="true" />
            <span>{openError}</span>
          </span>
          <button
            type="button"
            className="inline-flex items-center gap-1.5 rounded-lg border border-rose-400/50 bg-rose-500/20 px-3 py-1 text-xs font-medium text-rose-100 transition-colors hover:bg-rose-500/30"
            onClick={handleReopenShell}
          >
            <RefreshCw className="h-3.5 w-3.5" aria-hidden="true" />
            <span>{t("remote.terminal.retryOpen")}</span>
          </button>
        </div>
      )}
      {stage === "ready" && shell === "opening" && (
        <div
          role="status"
          className="flex items-center gap-2 border-b border-slate-800/90 bg-slate-900/90 px-4 py-2 text-xs text-slate-300"
        >
          <Loader2 className="h-3.5 w-3.5 animate-spin text-emerald-400" aria-hidden="true" />
          <span>{t("remote.terminal.connecting")}</span>
        </div>
      )}

      {/* Main Terminal Viewport */}
      <div className="relative min-h-0 flex-1 overflow-hidden p-2">
        <div
          ref={termHostRef}
          className="h-full w-full overflow-hidden rounded-xl border border-slate-800/80 bg-[#070b14] p-2"
        />

        {/* Connecting / Handshaking / Approval Overlay */}
        {(stage === "connecting" ||
          stage === "handshaking" ||
          stage === "waiting_approval") && (
          <div className="fixed inset-0 z-30 flex items-center justify-center bg-slate-950/80 p-4 backdrop-blur-sm">
            <div className="w-full max-w-sm rounded-2xl border border-slate-800 bg-slate-900/95 p-6 text-center shadow-2xl">
              <Loader2 className="mx-auto h-7 w-7 animate-spin text-emerald-400" />
              <h2 className="mt-3 text-base font-semibold text-slate-100">
                {stage === "waiting_approval"
                  ? t("remote.stage.waitingAccept")
                  : t("remote.terminal.connecting")}
              </h2>
              <p className="mt-1 font-mono text-xs text-slate-400">
                {displayName} ({formatRustDeskId(normalizedId)})
              </p>
              <button
                type="button"
                onClick={onExitToConsole}
                className="mt-5 rounded-xl border border-slate-700 bg-slate-800 px-4 py-2 text-xs text-slate-200 hover:bg-slate-700"
              >
                {t("common.cancel")}
              </button>
            </div>
          </div>
        )}

        {/* Password Auth Overlay */}
        {stage === "auth_required" && (
          <div className="fixed inset-0 z-30 flex items-center justify-center bg-slate-950/80 p-4 backdrop-blur-sm">
            <form
              onSubmit={handleSubmitAuth}
              className="w-full max-w-sm space-y-4 rounded-2xl border border-slate-800 bg-slate-900/95 p-6 shadow-2xl"
            >
              <div className="flex items-center gap-2.5">
                <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-emerald-500/15 text-emerald-400">
                  <KeyRound className="h-4 w-4" />
                </div>
                <div>
                  <h2 className="text-sm font-semibold text-slate-100">
                    {t("remote.auth.title")}
                  </h2>
                  <p className="font-mono text-xs text-slate-400">{displayName}</p>
                </div>
              </div>

              {authReason && (
                <div className="rounded-xl border border-rose-500/40 bg-rose-500/10 px-3 py-2 text-xs text-rose-200">
                  {authReason}
                </div>
              )}

              <div>
                <label className="mb-1.5 block text-xs font-medium text-slate-300">
                  {t("remote.auth.passwordLabel")}
                </label>
                <PasswordInput
                  value={authPassword}
                  onChange={(e) => setAuthPassword(e.target.value)}
                  placeholder={t("remote.auth.passwordPlaceholder")}
                  autoFocus
                  autoComplete="off"
                />
              </div>

              <label className="flex items-center gap-2 text-xs text-slate-300">
                <input
                  type="checkbox"
                  checked={rememberPassword}
                  onChange={(e) => setRememberPassword(e.target.checked)}
                  className="h-4 w-4 rounded border-slate-600 bg-slate-950 text-emerald-500"
                />
                <span>{t("remote.auth.rememberPassword")}</span>
              </label>

              <div className="flex flex-col gap-2">
                <button
                  type="submit"
                  disabled={!authPassword || authSubmitting}
                  className="w-full rounded-xl bg-emerald-600 py-2.5 text-sm font-medium text-white transition hover:bg-emerald-500 disabled:opacity-50"
                >
                  {authSubmitting ? t("remote.stage.authenticating") : t("remote.terminal.connectBtn")}
                </button>
                <button
                  type="button"
                  disabled={authSubmitting}
                  onClick={handleRequestApproval}
                  className="w-full rounded-xl border border-slate-700 bg-slate-800 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
                >
                  {t("remote.auth.requestApproval")}
                </button>
                <button
                  type="button"
                  onClick={onExitToConsole}
                  className="w-full rounded-xl py-1.5 text-xs text-slate-400 hover:text-slate-200"
                >
                  {t("common.cancel")}
                </button>
              </div>
            </form>
          </div>
        )}

        {/* 2FA Auth Overlay */}
        {stage === "auth_2fa" && (
          <div className="fixed inset-0 z-30 flex items-center justify-center bg-slate-950/80 p-4 backdrop-blur-sm">
            <form
              onSubmit={handleSubmit2fa}
              className="w-full max-w-sm space-y-4 rounded-2xl border border-slate-800 bg-slate-900/95 p-6 shadow-2xl"
            >
              <h2 className="text-sm font-semibold text-slate-100">
                {t("remote.auth.2faTitle")}
              </h2>
              {auth2faMessage && (
                <p role="alert" className="rounded-lg border border-rose-500/40 bg-rose-500/10 px-3 py-2 text-sm text-rose-200">
                  {auth2faMessage}
                </p>
              )}
              <input
                aria-label={t("remote.auth.2faTitle")}
                autoComplete="one-time-code"
                type="text"
                inputMode="numeric"
                value={auth2faCode}
                onChange={(e) => setAuth2faCode(e.target.value)}
                placeholder="000000"
                autoFocus
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2.5 text-center font-mono text-base tracking-[0.25em] text-slate-100 focus:border-emerald-500 focus:outline-none"
              />
              <button
                type="submit"
                disabled={!auth2faCode.trim() || authSubmitting}
                className="w-full rounded-xl bg-emerald-600 py-2.5 text-sm font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
              >
                {t("remote.auth.2faSubmit")}
              </button>
            </form>
          </div>
        )}

        {/* Closed / Error Overlay */}
        {(stage === "closed" || stage === "error") && (
          <div className="fixed inset-0 z-30 flex items-center justify-center bg-slate-950/80 p-4 backdrop-blur-sm">
            <div className="w-full max-w-md space-y-4 rounded-2xl border border-slate-800 bg-slate-900/95 p-6 text-center shadow-2xl">
              {endReasonCode === "admin_kicked" || endReasonCode === "session_expired" ? (
                <ShieldAlert className="mx-auto h-9 w-9 text-rose-400" />
              ) : stage === "error" ? (
                <AlertTriangle className="mx-auto h-9 w-9 text-amber-400" />
              ) : (
                <TerminalIcon className="mx-auto h-9 w-9 text-slate-400" />
              )}
              <div>
                <h2 className="text-base font-semibold text-slate-100">
                  {endReasonCode === "admin_kicked"
                    ? t("remote.closed.adminKickedTitle")
                    : endReasonCode === "session_expired"
                      ? t("remote.closed.sessionExpiredTitle")
                      : stage === "error"
                        ? t("remote.closed.title")
                        : t("remote.terminal.closedTitle")}
                </h2>
                <p className="mt-1.5 text-xs leading-relaxed text-slate-400">
                  {endReasonCode === "admin_kicked"
                    ? t("remote.closed.adminKickedDesc")
                    : endReasonCode === "session_expired"
                      ? t("remote.closed.sessionExpiredDesc")
                      : endReason || t("remote.terminal.closedHint")}
                </p>
              </div>
              <div className="flex items-center justify-center gap-2.5">
                {endReasonCode !== "admin_kicked" && endReasonCode !== "session_expired" && (
                  <button
                    type="button"
                    onClick={() => void connect()}
                    className="inline-flex items-center gap-1.5 rounded-xl bg-emerald-600 px-4 py-2 text-xs font-medium text-white hover:bg-emerald-500"
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    <span>{t("remote.page.reconnect")}</span>
                  </button>
                )}
                <button
                  type="button"
                  onClick={onExitToConsole}
                  className="rounded-xl border border-slate-700 bg-slate-800 px-4 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
                >
                  {t("remote.page.backConsole")}
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
