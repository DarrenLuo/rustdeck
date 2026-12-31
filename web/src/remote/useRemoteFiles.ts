import { useCallback, useEffect, useEffectEvent, useRef, useState, type DragEvent, type RefObject } from "react";
import type { RemoteFileEntry, RemoteServerEvent } from "../api/remote";
import { useConfirm } from "../components/ConfirmDialog";
import type { FileChannelState } from "../components/remote/RemoteFileDrawer";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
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
} from "./fileTransfer";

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

type FileMessage = Extract<RemoteServerEvent, { type: `file_${string}` }>;

interface FileOptions {
  wsRef: RefObject<WebSocket | null>;
  sendWsJson: (payload: unknown) => void;
  canTransfer: boolean;
  platform: string;
  onOpen: () => void;
}

export function useRemoteFiles({ wsRef, sendWsJson, canTransfer, platform, onOpen }: FileOptions) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const [filesOpen, setFilesOpen] = useState(false);
  const [fileChannelState, setFileChannelState] = useState<FileChannelState>("idle");
  const [fileChannelError, setFileChannelError] = useState("");
  const [fileCurrentPath, setFileCurrentPath] = useState("");
  const [fileEntries, setFileEntries] = useState<RemoteFileEntry[]>([]);
  const [fileLoadingDir, setFileLoadingDir] = useState(false);
  const [fileIncludeHidden, setFileIncludeHidden] = useState(false);
  const [fileTransfers, setFileTransfers] = useState<FileTransferTask[]>([]);
  const [canvasDragging, setCanvasDragging] = useState(false);
  const hasActiveTransfer = fileTransfers.some((tr) => tr.status === "active");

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
  const canTransferRef = useRef(canTransfer);
  const lastProgressPaintRef = useRef<Map<number, number>>(new Map());
  fileCurrentPathRef.current = fileCurrentPath;
  fileIncludeHiddenRef.current = fileIncludeHidden;
  canTransferRef.current = canTransfer;

  // Drawer and directory
  const hide = useCallback(() => {
    pendingCanvasDropFilesRef.current = [];
    setFilesOpen(false);
  }, []);

  const close = useCallback(() => {
    hide();
    if (!hasActiveTransfer && fileChannelState !== "idle") {
      sendWsJson({ type: "file_close" });
      setFileChannelState("idle");
    }
  }, [fileChannelState, hasActiveTransfer, hide, sendWsJson]);

  const openFileChannel = () => {
    setFileChannelState("connecting");
    setFileChannelError("");
    sendWsJson({
      type: "file_open",
      path: fileCurrentPathRef.current,
      include_hidden: fileIncludeHiddenRef.current,
    });
  };

  function open() {
    onOpen();
    setFilesOpen(true);
    if (fileChannelState === "idle" || fileChannelState === "closed" || fileChannelState === "error") {
      openFileChannel();
    }
  }

  function onReady(readOnly: boolean, filesAllowed: boolean) {
    if (readOnly) hide();
    else if (filesOpen && filesAllowed) openFileChannel();
  }

  function readDirectory(path = fileCurrentPathRef.current, includeHidden = fileIncludeHiddenRef.current) {
    sendWsJson({ type: "file_read_dir", path, include_hidden: includeHidden });
  }

  function navigate(path = fileCurrentPathRef.current) {
    setFileLoadingDir(true);
    readDirectory(path);
  }

  function toggleHidden() {
    setFileIncludeHidden(!fileIncludeHidden);
    setFileLoadingDir(true);
    readDirectory(fileCurrentPath, !fileIncludeHidden);
  }

  const handleFileCreateDir = (name: string) => {
    const jobId = nextFileJobIdRef.current++;
    pendingFileRefreshJobsRef.current.add(jobId);
    const fullPath = joinRemotePath(fileCurrentPathRef.current, name, platform);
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

  // Transfer lifecycle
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
    lastProgressPaintRef.current.clear();
    setFileTransfers((prev) => prev.map((tr) =>
      tr.status === "active" ? { ...tr, status: "cancelled" } : tr,
    ));
  }, []);

  const disconnect = useCallback(() => {
    cancelTransfers();
    setFileLoadingDir(false);
    setFileChannelState("idle");
  }, [cancelTransfers]);

  function reset() {
    setFileChannelError("");
    setFileEntries([]);
    setFileTransfers([]);
  }

  const appendTransferTasks = (tasks: FileTransferTask[]) => {
    setFileTransfers((prev) => {
      const active = prev.filter((tr) => tr.status === "active");
      const finished = prev.filter((tr) => tr.status !== "active").slice(0, 20);
      return [...tasks, ...active, ...finished];
    });
  };

  function updateTransfer(jobId: number, changes: Partial<FileTransferTask>) {
    setFileTransfers((prev) => prev.map((tr) =>
      tr.jobId === jobId ? { ...tr, ...changes } : tr,
    ));
  }

  // Render progress at most ten times per second, always including the final block.
  function reportProgress(jobId: number, transferredBytes: number, totalBytes: number) {
    const now = performance.now();
    const lastPaint = lastProgressPaintRef.current.get(jobId) ?? 0;
    if (now - lastPaint < 100 && transferredBytes < totalBytes) return;
    lastProgressPaintRef.current.set(jobId, now);
    updateTransfer(jobId, { transferredBytes, totalBytes });
  }

  function failTransfer(jobId: number, error: string) {
    downloadBuffersRef.current.delete(jobId);
    updateTransfer(jobId, { status: "error", error });
    showToast(error, "error");
    sendWsJson({ type: "file_cancel", job_id: jobId });
    settleUpload(jobId, false);
  }

  function cancelTransfer(jobId: number) {
    if (!pendingUploadsRef.current.delete(jobId)) {
      downloadBuffersRef.current.delete(jobId);
      sendWsJson({ type: "file_cancel", job_id: jobId });
      settleUpload(jobId, false);
    }
    updateTransfer(jobId, { status: "cancelled" });
  }

  // Upload starts are bounded separately from the shared block credit pool.
  function pumpUploadStarts() {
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
  }

  function settleUpload(jobId: number, completed: boolean) {
    const upload = uploadRuntimeRef.current.get(jobId);
    if (!upload) return;
    if (completed) uploadRefreshPendingRef.current = true;
    else upload.window.cancelled = true;
    uploadRuntimeRef.current.delete(jobId);
    lastProgressPaintRef.current.delete(jobId);
    pumpUploadStarts();
    // A batch can end with a failure or cancellation after earlier successes.
    if (uploadRuntimeRef.current.size === 0 && uploadRefreshPendingRef.current) {
      uploadRefreshPendingRef.current = false;
      readDirectory();
    }
  }

  function pumpUpload(jobId: number) {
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
          failTransfer(jobId, t("remote.files.uploadFailed"));
        }
      },
    );
  }

  const handleFileUpload = async (files: File[]) => {
    const pending = pendingUploadsRef.current;
    const dirPath = fileCurrentPathRef.current;
    if (!dirPath || files.length === 0) return;

    const existingNames = new Set(
      fileEntries.map((e) => e.name.toLowerCase()),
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
    if (!canTransferRef.current || fileChannelState !== "ready") return;

    const tasks = files.map((file): FileTransferTask => {
      const jobId = nextFileJobIdRef.current++;
      pending.set(jobId, { file, dirPath });
      return {
        jobId,
        direction: "upload",
        name: file.name,
        remotePath: joinRemotePath(dirPath, file.name, platform),
        totalBytes: file.size,
        transferredBytes: 0,
        startedAt: Date.now(),
        status: "active",
      };
    });
    appendTransferTasks(tasks);
    pumpUploadStarts();
  };

  // Downloads
  function reservedBytes(exceptJob?: number) {
    let reserved = 0;
    for (const [id, item] of downloadBuffersRef.current) {
      if (id !== exceptJob) reserved += item.totalBytes;
    }
    return reserved;
  }

  function handleFileDownload(entry: RemoteFileEntry, fullPath: string) {
    if (!validDownloadSize(entry.size, reservedBytes())) {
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
  }

  function handleDownloadMeta(msg: Extract<FileMessage, { type: "file_download_meta" }>) {
    const dl = downloadBuffersRef.current.get(msg.job_id);
    if (!dl) return;
    if (msg.file_num !== 0) return failTransfer(msg.job_id, t("remote.files.invalidDownload"));
    if (!validDownloadSize(msg.file_size, reservedBytes(msg.job_id)) || msg.file_size < dl.receivedBytes) {
      return failTransfer(msg.job_id, t("remote.files.tooLarge"));
    }
    if (msg.file_size !== dl.totalBytes) {
      dl.totalBytes = msg.file_size;
      updateTransfer(msg.job_id, { totalBytes: msg.file_size });
    }
  }

  function handleDownloadPacket(data: ArrayBuffer) {
    const parsed = parseFileDownloadPacket(data);
    if (!parsed) return;
    const { jobId, fileNum, payload } = parsed;
    const dl = downloadBuffersRef.current.get(jobId);
    if (!dl) return;
    if (fileNum !== 0 || payload.byteLength > dl.totalBytes - dl.receivedBytes) {
      return failTransfer(jobId, t("remote.files.invalidDownload"));
    }
    if (!payload.byteLength) return;
    dl.chunks.push(payload);
    dl.receivedBytes += payload.byteLength;
    reportProgress(jobId, dl.receivedBytes, dl.totalBytes);
  }

  function handleDone({ job_id: jobId, file_num: fileNum }: Extract<FileMessage, { type: "file_done" }>) {
    const dl = downloadBuffersRef.current.get(jobId);
    if (dl) {
      if (fileNum !== 0 || dl.receivedBytes !== dl.totalBytes) {
        return failTransfer(jobId, t("remote.files.invalidDownload"));
      }
      downloadBuffersRef.current.delete(jobId);
      lastProgressPaintRef.current.delete(jobId);
      try {
        triggerBrowserBlobDownload(dl.chunks, dl.name);
      } catch {
        return failTransfer(jobId, t("remote.files.saveFailed"));
      }
      updateTransfer(jobId, { status: "done", transferredBytes: dl.receivedBytes });
      showToast(t("remote.files.downloadDoneToast", { name: dl.name }), "success");
      return;
    }
    const upload = uploadRuntimeRef.current.get(jobId);
    if (upload) {
      if (!upload.window.finishedSent || fileNum !== 0) {
        return failTransfer(jobId, t("remote.files.uploadFailed"));
      }
      settleUpload(jobId, true);
      updateTransfer(jobId, { status: "done", transferredBytes: upload.window.file.size });
      showToast(t("remote.files.uploadDoneToast", { name: upload.name }), "success");
      return;
    }
    if (pendingFileRefreshJobsRef.current.delete(jobId)) navigate();
  }

  function handleMessage(msg: FileMessage) {
    switch (msg.type) {
      case "file_status":
        if (msg.state === "closed" || msg.state === "error") cancelTransfers();
        setFileChannelState(msg.state);
        setFileChannelError(msg.message ?? "");
        setFileLoadingDir(msg.state === "ready");
        break;
      case "file_dir":
        setFileLoadingDir(false);
        setFileCurrentPath(msg.path);
        setFileEntries(msg.entries);
        break;
      case "file_download_meta":
        handleDownloadMeta(msg);
        break;
      case "file_upload_ready":
        pumpUpload(msg.job_id);
        break;
      case "file_upload_ack": {
        const upload = uploadRuntimeRef.current.get(msg.job_id);
        if (upload?.window.acknowledge(msg.blk_id)) {
          const { ackedBytes, file } = upload.window;
          reportProgress(msg.job_id, ackedBytes, file.size);
          if (ackedBytes === file.size) pumpUpload(msg.job_id);
        }
        break;
      }
      case "file_done":
        handleDone(msg);
        break;
      case "file_error":
        downloadBuffersRef.current.delete(msg.job_id);
        settleUpload(msg.job_id, false);
        pendingFileRefreshJobsRef.current.delete(msg.job_id);
        setFileLoadingDir(false);
        updateTransfer(msg.job_id, { status: "error", error: msg.error });
        if (msg.error) showToast(msg.error, "error");
        break;
    }
  }

  // Canvas drops may arrive before the file channel has returned a directory.
  const flushCanvasDrops = useEffectEvent(() => {
    if (pendingCanvasDropFilesRef.current.length) {
      void handleFileUpload(pendingCanvasDropFilesRef.current.splice(0));
    }
  });
  useEffect(() => {
    if (fileChannelState === "ready" && !fileLoadingDir) flushCanvasDrops();
  }, [fileChannelState, fileLoadingDir]);

  const handleCanvasDragEnter = (e: DragEvent<HTMLElement>) => {
    if (!canTransfer || filesOpen) return;
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    canvasDragDepthRef.current += 1;
    setCanvasDragging(true);
  };

  const handleCanvasDragOver = (e: DragEvent<HTMLElement>) => {
    if (!canTransfer || filesOpen) return;
    if (!e.dataTransfer.types.includes("Files")) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = "copy";
  };

  const handleCanvasDragLeave = (e: DragEvent<HTMLElement>) => {
    if (!canvasDragging) return;
    e.preventDefault();
    canvasDragDepthRef.current = Math.max(0, canvasDragDepthRef.current - 1);
    if (canvasDragDepthRef.current === 0) {
      setCanvasDragging(false);
    }
  };

  const handleCanvasDrop = (e: DragEvent<HTMLElement>) => {
    if (!canTransfer || filesOpen) return;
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

    open();
    if (fileChannelState === "ready" && !fileLoadingDir) {
      void handleFileUpload(files);
    } else {
      pendingCanvasDropFilesRef.current.push(...files);
    }
  };

  return {
    isOpen: filesOpen,
    open,
    close,
    reset,
    disconnect,
    onReady,
    handleMessage,
    handleDownloadPacket,
    hasActiveTransfer,
    canvasDragging,
    dropHandlers: {
      onDragEnter: handleCanvasDragEnter,
      onDragOver: handleCanvasDragOver,
      onDragLeave: handleCanvasDragLeave,
      onDrop: handleCanvasDrop,
    },
    drawerProps: {
      channelState: fileChannelState,
      channelError: fileChannelError,
      currentPath: fileCurrentPath,
      platform,
      entries: fileEntries,
      loadingDir: fileLoadingDir,
      includeHidden: fileIncludeHidden,
      transfers: fileTransfers,
      onRetryOpen: openFileChannel,
      onNavigate: navigate,
      onRefresh: () => navigate(),
      onToggleHidden: toggleHidden,
      onCreateDir: handleFileCreateDir,
      onRename: handleFileRename,
      onDelete: handleFileDelete,
      onDownload: handleFileDownload,
      onUploadFiles: handleFileUpload,
      onCancelTransfer: cancelTransfer,
      onClearFinishedTransfers: () => setFileTransfers((prev) => prev.filter((tr) => tr.status === "active")),
      onNotify: showToast,
      onClose: close,
    },
  };
}
