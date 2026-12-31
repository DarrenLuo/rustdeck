import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import type { RemoteServerEvent } from "../api/remote";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { copyToClipboard } from "../utils/format";
import { readStorage, writeStorage } from "../utils/storage";
import { clipboardFrame, MAX_CLIPBOARD_PNG } from "./clipboard";

interface ClipboardOptions {
  wsRef: RefObject<WebSocket | null>;
  enabled: boolean;
  readOnlyRef: RefObject<boolean>;
}

type ClipboardEventMessage = Extract<RemoteServerEvent, { type: `clipboard${string}` }>;

export function useRemoteClipboard({ wsRef, enabled, readOnlyRef }: ClipboardOptions) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const [clipboardOpen, setClipboardOpen] = useState(false);
  const [clipboardUnread, setClipboardUnread] = useState(false);
  const [clipboardHistory, setClipboardHistory] = useState<string[]>([]);
  const remoteClipboard = clipboardHistory[0] ?? "";
  const pendingClipboardRef = useRef<{ image: boolean; timer: number } | null>(null);
  const [clipboardPending, setClipboardPending] = useState(false);
  const [remoteClipboardImage, setRemoteClipboardImage] = useState<string | null>(null);
  const [localClipboardDraft, setLocalClipboardDraft] = useState("");
  const [copiedRemoteClip, setCopiedRemoteClip] = useState(false);
  const [autoSyncLocalClip, setAutoSyncLocalClip] = useState<boolean>(
    () => readStorage<string>("rustdeck_clip_autosync", "0") === "1",
  );

  const close = useCallback(() => setClipboardOpen(false), []);
  function toggle() {
    if (!clipboardOpen) setClipboardUnread(false);
    setClipboardOpen(!clipboardOpen);
  }

  const disconnect = useCallback(() => {
    if (pendingClipboardRef.current) window.clearTimeout(pendingClipboardRef.current.timer);
    pendingClipboardRef.current = null;
    setClipboardPending(false);
    setClipboardUnread(false);
    setCopiedRemoteClip(false);
    setClipboardHistory([]);
    setRemoteClipboardImage(null);
    setLocalClipboardDraft("");
  }, []);

  function handleMessage(msg: ClipboardEventMessage) {
    if (msg.type === "clipboard_ack") {
      const pending = pendingClipboardRef.current;
      if (!pending) return;
      window.clearTimeout(pending.timer);
      pendingClipboardRef.current = null;
      setClipboardPending(false);
      if (msg.ok === true) {
        showToast(t(pending.image ? "remote.clipboard.imageSentToast" : "remote.clipboard.sentToast"), "success");
      } else {
        showToast(msg.error || t("remote.clipboard.pushFailed"), "error");
      }
      return;
    }

    if (readOnlyRef.current) return;
    if (!clipboardOpen) setClipboardUnread(true);
    if (msg.type === "clipboard_image") {
      setRemoteClipboardImage(msg.png_b64);
      return;
    }
    setCopiedRemoteClip(false);
    setClipboardHistory((prev) => [msg.text, ...prev.filter((item) => item !== msg.text)].slice(0, 5));
    if (autoSyncLocalClip && window.isSecureContext && navigator.clipboard?.writeText) {
      // Auto-sync is best effort. The drawer still offers an explicit copy.
      void navigator.clipboard.writeText(msg.text).catch(() => {});
    }
  }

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

  // ACKs carry no request IDs, so allow only one outstanding push at a time.
  const pushClipboard = useCallback((payload: Parameters<typeof clipboardFrame>[0]) => {
    const ws = wsRef.current;
    if (readOnlyRef.current || !enabled) return;
    if (pendingClipboardRef.current) {
      showToast(t("remote.clipboard.pending"), "warning");
      return;
    }
    const frame = clipboardFrame(payload);
    if (!frame) {
      showToast(t("remote.clipboard.tooLarge"), "error");
      return;
    }
    try {
      if (ws?.readyState !== WebSocket.OPEN) throw new Error();
      ws.send(frame);
    } catch {
      showToast(t("remote.clipboard.pushFailed"), "error");
      return;
    }
    const timer = window.setTimeout(() => {
      if (pendingClipboardRef.current?.timer !== timer) return;
      pendingClipboardRef.current = null;
      setClipboardPending(false);
      showToast(t("remote.clipboard.timeout"), "error");
    }, 15_000);
    pendingClipboardRef.current = { image: payload.type === "clipboard_image", timer };
    setClipboardPending(true);
  }, [enabled, readOnlyRef, showToast, t, wsRef]);

  const handlePushClipboard = () => {
    if (localClipboardDraft) pushClipboard({ type: "clipboard", text: localClipboardDraft });
  };

  const handlePushClipboardImage = useCallback(
    async (blob: Blob) => {
      if (readOnlyRef.current) return;
      const socket = wsRef.current;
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
          showToast(t("remote.clipboard.imageTooLarge"), "warning");
          return;
        }
        const buf = await pngBlob.arrayBuffer();
        if (wsRef.current !== socket) return;
        const bytes = new Uint8Array(buf);
        let binary = "";
        for (let i = 0; i < bytes.length; i += 0x8000) {
          binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
        }
        pushClipboard({ type: "clipboard_image", png_b64: btoa(binary) });
      } catch {
        showToast(t("remote.clipboard.readFailed"), "warning");
      }
    },
    [pushClipboard, readOnlyRef, showToast, t, wsRef],
  );

  // Global image Ctrl+V / Cmd+V paste onto remote clipboard when focused on canvas
  useEffect(() => {
    if (!enabled) return;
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
  }, [enabled, handlePushClipboardImage]);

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

  return {
    open: clipboardOpen,
    unread: clipboardUnread,
    toggle,
    close,
    disconnect,
    handleMessage,
    drawerProps: {
      remoteClipboard,
      remoteClipboardImage,
      localClipboardDraft,
      copiedRemoteClip,
      autoSyncLocal: autoSyncLocalClip,
      onToggleAutoSyncLocal(enabled: boolean) {
        setAutoSyncLocalClip(enabled);
        writeStorage("rustdeck_clip_autosync", enabled ? "1" : "0");
      },
      onChangeLocalDraft: setLocalClipboardDraft,
      history: clipboardHistory,
      pending: clipboardPending,
      onCopyRemote: handleCopyRemoteClipboard,
      onReadLocal: handleReadLocalClipboard,
      onPush: handlePushClipboard,
      onPushImage: handlePushClipboardImage,
      onClearRemoteImage: () => setRemoteClipboardImage(null),
      onClose: close,
    },
  };
}
