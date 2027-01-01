import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type DragEvent,
  type FormEvent,
} from "react";
import {
  AlertTriangle,
  ArrowUp,
  Check,
  Download,
  Eye,
  EyeOff,
  File as FileIcon,
  Folder,
  FolderPlus,
  HardDrive,
  Home,
  Loader2,
  Pencil,
  RefreshCw,
  Search,
  Trash2,
  Upload,
  X,
} from "lucide-react";
import type { RemoteFileEntry } from "../../api/remote";
import { useI18n } from "../../i18n";
import {
  formatFileSize,
  joinRemotePath,
  parentRemotePath,
  splitPathBreadcrumbs,
  type FileTransferTask,
} from "../../remote/fileTransfer";
import { formatDuration } from "../../utils/format";

export type FileChannelState = "idle" | "connecting" | "ready" | "closed" | "error";

interface RemoteFileDrawerProps {
  channelState: FileChannelState;
  channelError: string;
  currentPath: string;
  platform: string;
  entries: RemoteFileEntry[];
  loadingDir: boolean;
  includeHidden: boolean;
  transfers: FileTransferTask[];
  onRetryOpen: () => void;
  onNavigate: (path: string) => void;
  onRefresh: () => void;
  onToggleHidden: () => void;
  onCreateDir: (name: string) => void;
  onRename: (path: string, newName: string) => void;
  onDelete: (entry: RemoteFileEntry, path: string) => void;
  onDownload: (entry: RemoteFileEntry, path: string) => void;
  onUploadFiles: (files: File[]) => void;
  onCancelTransfer: (jobId: number) => void;
  onClearFinishedTransfers: () => void;
  onNotify?: (message: string, tone: "info" | "warning" | "error") => void;
  onClose: () => void;
}

function isDirEntry(entry: RemoteFileEntry): boolean {
  return entry.entry_type === 0 || entry.entry_type === 2 || entry.entry_type === 3;
}

function formatShortDate(epochSec?: number): string {
  if (!epochSec || epochSec <= 0) return "";
  const d = new Date(epochSec * 1000);
  if (Number.isNaN(d.getTime())) return "";
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

export function RemoteFileDrawer({
  channelState,
  channelError,
  currentPath,
  platform,
  entries,
  loadingDir,
  includeHidden,
  transfers,
  onRetryOpen,
  onNavigate,
  onRefresh,
  onToggleHidden,
  onCreateDir,
  onRename,
  onDelete,
  onDownload,
  onUploadFiles,
  onCancelTransfer,
  onClearFinishedTransfers,
  onNotify,
  onClose,
}: RemoteFileDrawerProps) {
  const { t } = useI18n();
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const breadcrumbsRef = useRef<HTMLDivElement | null>(null);
  const dragDepthRef = useRef(0);

  const [dragging, setDragging] = useState(false);
  const [creatingDir, setCreatingDir] = useState(false);
  const [newDirName, setNewDirName] = useState("");
  const [renamingPath, setRenamingPath] = useState<string | null>(null);
  const [renameDraft, setRenameDraft] = useState("");
  const [confirmDeletePath, setConfirmDeletePath] = useState<string | null>(null);
  const [editingPath, setEditingPath] = useState(false);
  const [pathDraft, setPathDraft] = useState("");
  const [filterText, setFilterText] = useState("");
  const [nowMs, setNowMs] = useState(() => Date.now());

  const hasActiveTransfer = transfers.some((tr) => tr.status === "active");

  // 1s tick while transfers are active so speed and ETA stay live
  useEffect(() => {
    if (!hasActiveTransfer) return;
    setNowMs(Date.now());
    const id = window.setInterval(() => setNowMs(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [hasActiveTransfer]);

  // Auto-scroll breadcrumbs to the rightmost segment when navigating deeper
  useEffect(() => {
    const el = breadcrumbsRef.current;
    if (el) {
      el.scrollLeft = el.scrollWidth;
    }
    setFilterText("");
    setRenamingPath(null);
    setRenameDraft("");
    setConfirmDeletePath(null);
    setCreatingDir(false);
    setNewDirName("");
  }, [currentPath]);

  const sortedEntries = useMemo(() => {
    const kw = filterText.trim().toLowerCase();
    return entries
      .filter((e) => (!kw ? true : e.name.toLowerCase().includes(kw)))
      .toSorted((a, b) => {
        const aDir = isDirEntry(a) ? 0 : 1;
        const bDir = isDirEntry(b) ? 0 : 1;
        if (aDir !== bDir) return aDir - bDir;
        return a.name.localeCompare(b.name, undefined, {
          numeric: true,
          sensitivity: "base",
        });
      });
  }, [entries, filterText]);

  const breadcrumbs = useMemo(() => splitPathBreadcrumbs(currentPath, platform), [currentPath, platform]);

  const handleDragEnter = (e: DragEvent) => {
    e.preventDefault();
    dragDepthRef.current += 1;
    if (channelState === "ready") {
      setDragging(true);
    }
  };

  const handleDragOver = (e: DragEvent) => {
    e.preventDefault();
    if (channelState === "ready" && !dragging) {
      setDragging(true);
    }
  };

  const handleDragLeave = (e: DragEvent) => {
    e.preventDefault();
    dragDepthRef.current = Math.max(0, dragDepthRef.current - 1);
    if (dragDepthRef.current === 0) {
      setDragging(false);
    }
  };

  const handleDrop = (e: DragEvent) => {
    e.preventDefault();
    dragDepthRef.current = 0;
    setDragging(false);
    if (channelState !== "ready") return;

    // Detect directory drops cleanly instead of attempting broken 0-byte reads
    const items = e.dataTransfer.items ? Array.from(e.dataTransfer.items) : [];
    let skippedDir = false;
    const files: File[] = [];
    if (items.length > 0) {
      for (const item of items) {
        if (item.kind !== "file") continue;
        const webkitEntry = (
          item as DataTransferItem & {
            webkitGetAsEntry?: () => { isDirectory?: boolean } | null;
          }
        ).webkitGetAsEntry?.();
        if (webkitEntry?.isDirectory) {
          skippedDir = true;
          continue;
        }
        const f = item.getAsFile();
        if (f) files.push(f);
      }
    } else {
      for (const f of Array.from(e.dataTransfer.files)) {
        files.push(f);
      }
    }

    if (skippedDir) {
      onNotify?.(t("remote.files.folderDropUnsupported"), "warning");
    }
    if (files.length > 0) {
      onUploadFiles(files);
    }
  };

  const handleCreateDirSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!newDirName) return;
    onCreateDir(newDirName);
    setNewDirName("");
    setCreatingDir(false);
  };

  const handleRenameSubmit = (e: FormEvent, entry: RemoteFileEntry) => {
    e.preventDefault();
    if (!renameDraft || renameDraft === entry.name) {
      setRenamingPath(null);
      return;
    }
    if (renamingPath !== null) onRename(renamingPath, renameDraft);
    setRenamingPath(null);
  };

  const handlePathSubmit = (e: FormEvent) => {
    e.preventDefault();
    setEditingPath(false);
    onNavigate(pathDraft);
  };

  const hasFinishedTransfers = transfers.some((tr) => tr.status !== "active");

  return (
    <aside
      aria-label={t("remote.files.title")}
      onDragEnter={handleDragEnter}
      onDragOver={handleDragOver}
      onDragLeave={handleDragLeave}
      onDrop={handleDrop}
      className={`fixed inset-x-[max(8px,env(safe-area-inset-left),env(safe-area-inset-right))] bottom-2 z-40 flex h-[82dvh] flex-col overflow-hidden overscroll-contain rounded-2xl border bg-slate-900/95 pb-[env(safe-area-inset-bottom)] shadow-2xl backdrop-blur-xl select-text transition sm:pointer-fine:inset-x-auto sm:pointer-fine:top-14 sm:pointer-fine:right-3 sm:pointer-fine:bottom-3 sm:pointer-fine:h-auto sm:pointer-fine:w-[460px] ${
        dragging
          ? "border-blue-400 ring-2 ring-blue-500/40"
          : "border-slate-700/80"
      }`}
    >
      {/* Header */}
      <div className="flex items-center justify-between border-b border-slate-800 px-3.5 py-2.5">
        <div className="flex items-center gap-2">
          <Folder className="h-4 w-4 text-amber-400" />
          <span className="text-sm font-semibold text-slate-100">
            {t("remote.files.title")}
          </span>
          {channelState === "connecting" && (
            <Loader2 className="h-3.5 w-3.5 animate-spin text-blue-400" />
          )}
        </div>
        <div className="flex items-center gap-1">
          <button
            type="button"
            disabled={channelState !== "ready"}
            onClick={onToggleHidden}
            aria-pressed={includeHidden}
            aria-label={
              includeHidden
                ? t("remote.files.hideHidden")
                : t("remote.files.showHidden")
            }
            title={
              includeHidden
                ? t("remote.files.hideHidden")
                : t("remote.files.showHidden")
            }
            className={`rounded-lg p-1.5 transition disabled:opacity-40 ${
              includeHidden
                ? "bg-blue-600/25 text-blue-300"
                : "text-slate-400 hover:bg-slate-800 hover:text-slate-100"
            }`}
          >
            {includeHidden ? (
              <Eye className="h-3.5 w-3.5" />
            ) : (
              <EyeOff className="h-3.5 w-3.5" />
            )}
          </button>
          <button
            type="button"
            disabled={channelState !== "ready"}
            onClick={onRefresh}
            aria-label={t("remote.files.refresh")}
            title={t("remote.files.refresh")}
            className="rounded-lg p-1.5 text-slate-400 transition hover:bg-slate-800 hover:text-slate-100 disabled:opacity-40"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${loadingDir ? "animate-spin" : ""}`}
            />
          </button>
          <button
            type="button"
            onClick={onClose}
            aria-label={t("common.close")}
            className="rounded-lg p-1.5 text-slate-400 transition hover:bg-slate-800 hover:text-slate-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>
      </div>

      {/* Idle State */}
      {channelState === "idle" && (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
          <div className="flex h-11 w-11 items-center justify-center rounded-xl bg-blue-500/15 text-blue-400">
            <Folder className="h-5 w-5" />
          </div>
          <p className="text-xs leading-relaxed text-slate-300">
            {t("remote.files.idlePrompt")}
          </p>
          <button
            type="button"
            onClick={onRetryOpen}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-blue-500"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            <span>{t("remote.files.connectBtn")}</span>
          </button>
        </div>
      )}

      {/* Connecting State */}
      {channelState === "connecting" && (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center text-xs text-slate-400">
          <Loader2 className="h-7 w-7 animate-spin text-blue-400" />
          <span>{t("remote.files.connecting")}</span>
        </div>
      )}

      {/* Error / Closed State */}
      {(channelState === "error" || channelState === "closed") && (
        <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
          <div className="flex h-11 w-11 items-center justify-center rounded-xl bg-rose-500/15 text-rose-400">
            <AlertTriangle className="h-5 w-5" />
          </div>
          <p className="text-xs leading-relaxed text-slate-300">
            {channelError || t("remote.files.channelClosed")}
          </p>
          <button
            type="button"
            onClick={onRetryOpen}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-blue-500"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            <span>{t("remote.files.retry")}</span>
          </button>
        </div>
      )}

      {channelState === "ready" && (
        <>
          {/* Path Bar & Action Buttons */}
          <div className="space-y-2 border-b border-slate-800/80 bg-slate-950/50 px-3 py-2">
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={() => onNavigate("")}
                title={t("remote.files.home")}
                aria-label={t("remote.files.home")}
                className="shrink-0 rounded-lg border border-slate-800 bg-slate-900 p-1.5 text-slate-300 hover:bg-slate-800"
              >
                <Home className="h-3.5 w-3.5" />
              </button>
              <button
                type="button"
                disabled={!currentPath}
                onClick={() => onNavigate(parentRemotePath(currentPath, platform))}
                title={t("remote.files.up")}
                aria-label={t("remote.files.up")}
                className="shrink-0 rounded-lg border border-slate-800 bg-slate-900 p-1.5 text-slate-300 hover:bg-slate-800 disabled:opacity-35"
              >
                <ArrowUp className="h-3.5 w-3.5" />
              </button>

              {editingPath ? (
                <form
                  onSubmit={handlePathSubmit}
                  className="flex min-w-0 flex-1 items-center gap-1"
                >
                  <input
                    type="text"
                    autoFocus
                    value={pathDraft}
                    onChange={(e) => setPathDraft(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === "Escape") {
                        e.stopPropagation();
                        setEditingPath(false);
                      }
                    }}
                    onBlur={() => setEditingPath(false)}
                    className="min-w-0 flex-1 rounded-lg border border-blue-500 bg-slate-950 px-2 py-1 font-mono text-base text-slate-100 focus:outline-none sm:pointer-fine:text-xs"
                  />
                </form>
              ) : (
                <div className="flex min-w-0 flex-1 items-center gap-1 rounded-lg border border-slate-800 bg-slate-950/80 px-2 py-1 text-xs">
                  <div
                    ref={breadcrumbsRef}
                    onDoubleClick={() => {
                      setPathDraft(currentPath);
                      setEditingPath(true);
                    }}
                    title={currentPath || t("remote.files.home")}
                    className="flex min-w-0 flex-1 items-center gap-1 overflow-x-auto whitespace-nowrap"
                  >
                    {breadcrumbs.length === 0 ? (
                      <span className="font-mono text-slate-400">
                        {t("remote.files.rootDrives")}
                      </span>
                    ) : (
                      breadcrumbs.map((bc, idx) => (
                        <span
                          key={bc.path}
                          className="inline-flex items-center gap-1"
                        >
                          {idx > 0 && !breadcrumbs[idx - 1].path.endsWith("/") && <span className="text-slate-600">/</span>}
                          <button
                            type="button"
                            onClick={() => onNavigate(bc.path)}
                            className="rounded px-1 whitespace-pre text-slate-300 hover:bg-slate-800 hover:text-blue-300"
                          >
                            {bc.label}
                          </button>
                        </span>
                      ))
                    )}
                  </div>
                  <button
                    type="button"
                    onClick={() => {
                      setPathDraft(currentPath);
                      setEditingPath(true);
                    }}
                    title={t("remote.files.editPath")}
                    aria-label={t("remote.files.editPath")}
                    className="shrink-0 rounded p-0.5 text-slate-500 hover:bg-slate-800 hover:text-slate-200"
                  >
                    <Pencil className="h-3 w-3" />
                  </button>
                </div>
              )}
            </div>

            <div className="flex items-center justify-between gap-2">
              <div className="flex items-center gap-1.5">
                <input
                  ref={fileInputRef}
                  type="file"
                  multiple
                  className="hidden text-base sm:pointer-fine:text-xs"
                  onChange={(e) => {
                    const files = Array.from(e.target.files ?? []);
                    if (files.length > 0) onUploadFiles(files);
                    e.target.value = "";
                  }}
                />
                <button
                  type="button"
                  disabled={!currentPath}
                  onClick={() => fileInputRef.current?.click()}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-2.5 py-1 text-xs font-medium text-white transition hover:bg-blue-500 disabled:opacity-40"
                >
                  <Upload className="h-3.5 w-3.5" />
                  <span>{t("remote.files.upload")}</span>
                </button>
                <button
                  type="button"
                  disabled={!currentPath}
                  onClick={() => {
                    setCreatingDir((v) => !v);
                    setNewDirName("");
                  }}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800/80 px-2.5 py-1 text-xs text-slate-200 transition hover:bg-slate-700 disabled:opacity-40"
                >
                  <FolderPlus className="h-3.5 w-3.5 text-amber-400" />
                  <span>{t("remote.files.newFolder")}</span>
                </button>
              </div>
              <span className="tabular-nums text-[11px] text-slate-500">
                {t("remote.files.itemCount", { count: sortedEntries.length })}
              </span>
            </div>

            {entries.length > 6 && (
              <div className="relative">
                <Search className="pointer-events-none absolute top-1/2 left-2.5 h-3.5 w-3.5 -translate-y-1/2 text-slate-500" />
                <input
                  type="text"
                  value={filterText}
                  onChange={(e) => setFilterText(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Escape" && filterText) {
                      e.stopPropagation();
                      setFilterText("");
                    }
                  }}
                  placeholder={t("remote.files.filterPlaceholder")}
                  aria-label={t("remote.files.filterPlaceholder")}
                  className="w-full rounded-lg border border-slate-800 bg-slate-950/90 py-1 pr-7 pl-8 text-base text-slate-100 placeholder-slate-500 focus:border-blue-500 focus:outline-none sm:pointer-fine:text-xs"
                />
                {filterText && (
                  <button
                    type="button"
                    onClick={() => setFilterText("")}
                    aria-label={t("common.clearSearch")}
                    className="absolute top-1/2 right-2 -translate-y-1/2 rounded p-0.5 text-slate-400 hover:text-slate-200"
                  >
                    <X className="h-3 w-3" />
                  </button>
                )}
              </div>
            )}

            {creatingDir && (
              <form
                onSubmit={handleCreateDirSubmit}
                className="flex items-center gap-1.5 pt-1"
              >
                <input
                  type="text"
                  autoFocus
                  value={newDirName}
                  onChange={(e) => setNewDirName(e.target.value)}
                  onKeyDown={(e) => {
                    if (e.key === "Escape") {
                      e.stopPropagation();
                      setCreatingDir(false);
                    }
                  }}
                  placeholder={t("remote.files.newFolderPlaceholder")}
                  className="min-w-0 flex-1 rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-1 text-base text-slate-100 placeholder-slate-500 focus:border-blue-500 focus:outline-none sm:pointer-fine:text-xs"
                />
                <button
                  type="submit"
                  aria-label={t("common.confirm")}
                  className="rounded-lg bg-emerald-600 px-2.5 py-1 text-xs font-medium text-white hover:bg-emerald-500"
                >
                  <Check className="h-3.5 w-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => setCreatingDir(false)}
                  aria-label={t("common.cancel")}
                  className="rounded-lg border border-slate-700 px-2 py-1 text-xs text-slate-400 hover:bg-slate-800"
                >
                  <X className="h-3.5 w-3.5" />
                </button>
              </form>
            )}
          </div>

          {/* Drag-and-drop overlay banner */}
          {dragging && (
            <div className="border-b border-blue-500/40 bg-blue-600/15 px-3 py-2 text-center text-xs font-medium text-blue-200">
              {t("remote.files.dropToUpload")}
            </div>
          )}

          {/* Directory Listing */}
          <div className="flex-1 overflow-y-auto px-2 py-1.5">
            {sortedEntries.length === 0 ? (
              <div className="flex h-32 items-center justify-center text-xs text-slate-500">
                {loadingDir ? t("remote.files.loading") : t("remote.files.empty")}
              </div>
            ) : (
              <div className="space-y-0.5">
                {sortedEntries.map((entry) => {
                  const isDir = isDirEntry(entry);
                  const isDrive = entry.entry_type === 3;
                  const fullPath = joinRemotePath(currentPath, entry.name, platform);
                  const isRenaming = renamingPath === fullPath;
                  const isConfirmDel = confirmDeletePath === fullPath;
                  const modDate = formatShortDate(entry.modified_time);

                  return (
                    <div
                      key={`${entry.entry_type}-${entry.name}`}
                      className="group flex flex-wrap items-center gap-2 rounded-lg px-2 py-1.5 text-xs transition hover:bg-slate-800/75"
                    >
                      {(isRenaming || isConfirmDel) && (
                        <code className="w-full break-all whitespace-pre-wrap text-slate-200">{fullPath}</code>
                      )}
                      {isDrive ? (
                        <HardDrive className="h-4 w-4 shrink-0 text-cyan-400" />
                      ) : isDir ? (
                        <Folder className="h-4 w-4 shrink-0 text-amber-400" />
                      ) : (
                        <FileIcon className="h-4 w-4 shrink-0 text-slate-400" />
                      )}

                      {isRenaming ? (
                        <form
                          onSubmit={(e) => handleRenameSubmit(e, entry)}
                          className="flex min-w-0 flex-1 items-center gap-1"
                        >
                          <input
                            type="text"
                            autoFocus
                            value={renameDraft}
                            onChange={(e) => setRenameDraft(e.target.value)}
                            onKeyDown={(e) => {
                              if (e.key === "Escape") {
                                e.stopPropagation();
                                setRenamingPath(null);
                              }
                            }}
                            className="min-w-0 flex-1 rounded border border-blue-500 bg-slate-950 px-1.5 py-0.5 text-base text-slate-100 focus:outline-none sm:pointer-fine:text-xs"
                          />
                          <button
                            type="submit"
                            aria-label={t("common.confirm")}
                            className="rounded p-1 text-emerald-400 hover:bg-slate-700"
                          >
                            <Check className="h-3.5 w-3.5" />
                          </button>
                          <button
                            type="button"
                            onClick={() => setRenamingPath(null)}
                            aria-label={t("common.cancel")}
                            className="rounded p-1 text-slate-400 hover:bg-slate-700"
                          >
                            <X className="h-3.5 w-3.5" />
                          </button>
                        </form>
                      ) : (
                        <button
                          type="button"
                          onClick={() => {
                            if (isDir) {
                              onNavigate(fullPath);
                            } else {
                              onDownload(entry, fullPath);
                            }
                          }}
                          title={fullPath}
                          className="min-w-0 flex-1 truncate text-left whitespace-pre text-slate-200 hover:text-blue-300"
                        >
                          {entry.name}
                        </button>
                      )}

                      {!isRenaming && (
                        <div className="flex shrink-0 items-center gap-2 font-mono text-[11px] tabular-nums text-slate-500">
                          {modDate && (
                            <span className="hidden sm:inline">{modDate}</span>
                          )}
                          {!isDir && <span>{formatFileSize(entry.size)}</span>}
                        </div>
                      )}

                      {!isRenaming && !isDrive && (
                        <div className="flex shrink-0 items-center gap-0.5">
                          {isConfirmDel ? (
                            <>
                              <button
                                type="button"
                                onClick={() => {
                                  setConfirmDeletePath(null);
                                  onDelete(entry, fullPath);
                                }}
                                className="rounded bg-rose-600 px-1.5 py-0.5 text-[10px] font-medium text-white hover:bg-rose-500"
                              >
                                {t("remote.files.confirmDelete")}
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeletePath(null)}
                                aria-label={t("common.cancel")}
                                className="rounded p-1 text-slate-400 hover:bg-slate-700"
                              >
                                <X className="h-3 w-3" />
                              </button>
                            </>
                          ) : (
                            <>
                              {!isDir && (
                                <button
                                  type="button"
                                  onClick={() => onDownload(entry, fullPath)}
                                  title={t("remote.files.download")}
                                  aria-label={`${t("remote.files.download")}: ${entry.name}`}
                                  className="rounded p-1 text-slate-400 opacity-85 transition hover:bg-slate-700 hover:text-blue-300 group-hover:opacity-100"
                                >
                                  <Download className="h-3.5 w-3.5" />
                                </button>
                              )}
                              <button
                                type="button"
                                onClick={() => {
                                  setConfirmDeletePath(null);
                                  setRenamingPath(fullPath);
                                  setRenameDraft(entry.name);
                                }}
                                title={t("remote.files.rename")}
                                aria-label={`${t("remote.files.rename")}: ${entry.name}`}
                                className="rounded p-1 text-slate-400 opacity-90 transition hover:bg-slate-700 hover:text-slate-100 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100"
                              >
                                <Pencil className="h-3.5 w-3.5" />
                              </button>
                              <button
                                type="button"
                                onClick={() => setConfirmDeletePath(fullPath)}
                                title={t("remote.files.delete")}
                                aria-label={`${t("remote.files.delete")}: ${entry.name}`}
                                className="rounded p-1 text-slate-400 opacity-90 transition hover:bg-slate-700 hover:text-rose-400 sm:opacity-0 sm:group-focus-within:opacity-100 sm:group-hover:opacity-100"
                              >
                                <Trash2 className="h-3.5 w-3.5" />
                              </button>
                            </>
                          )}
                        </div>
                      )}
                    </div>
                  );
                })}
              </div>
            )}
          </div>

          {/* Active & Recent Transfers Queue */}
          {transfers.length > 0 && (
            <div className="max-h-48 overflow-y-auto border-t border-slate-800 bg-slate-950/80 px-3 py-2">
              <div className="mb-1.5 flex items-center justify-between">
                <span className="text-[11px] font-medium text-slate-400">
                  {t("remote.files.transfers")}
                </span>
                {hasFinishedTransfers && (
                  <button
                    type="button"
                    onClick={onClearFinishedTransfers}
                    className="text-[11px] text-slate-400 hover:text-slate-200"
                  >
                    {t("remote.files.clearFinished")}
                  </button>
                )}
              </div>
              <div className="space-y-1.5">
                {transfers.map((tr) => {
                  const pct =
                    tr.totalBytes > 0
                      ? Math.min(
                          100,
                          Math.round((tr.transferredBytes / tr.totalBytes) * 100),
                        )
                      : tr.status === "done"
                        ? 100
                        : 0;
                  const elapsedSec = Math.max(
                    0.5,
                    (nowMs - (tr.startedAt || nowMs)) / 1000,
                  );
                  const speedBps =
                    tr.status === "active" && tr.transferredBytes > 0
                      ? tr.transferredBytes / elapsedSec
                      : 0;
                  const etaSec =
                    speedBps > 0 && tr.totalBytes > tr.transferredBytes
                      ? Math.ceil((tr.totalBytes - tr.transferredBytes) / speedBps)
                      : 0;

                  return (
                    <div
                      key={tr.jobId}
                      className="rounded-lg border border-slate-800 bg-slate-900/90 px-2.5 py-1.5 text-[11px]"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <div className="flex min-w-0 items-center gap-1.5">
                          {tr.direction === "upload" ? (
                            <Upload className="h-3 w-3 shrink-0 text-blue-400" />
                          ) : (
                            <Download className="h-3 w-3 shrink-0 text-emerald-400" />
                          )}
                          <span className="truncate font-medium text-slate-200">
                            {tr.name}
                          </span>
                        </div>
                        <div className="flex shrink-0 items-center gap-1.5">
                          <span className="font-mono text-[10px] tabular-nums text-slate-400">
                            {tr.status === "done"
                              ? t("remote.files.statusDone")
                              : tr.status === "error"
                                ? t("remote.files.statusError")
                                : tr.status === "cancelled"
                                  ? t("remote.files.statusCancelled")
                                  : `${pct}%`}
                          </span>
                          {tr.status === "active" && (
                            <button
                              type="button"
                              onClick={() => onCancelTransfer(tr.jobId)}
                              title={t("common.cancel")}
                              aria-label={`${t("common.cancel")}: ${tr.name}`}
                              className="rounded p-0.5 text-slate-400 hover:bg-slate-800 hover:text-rose-400"
                            >
                              <X className="h-3 w-3" />
                            </button>
                          )}
                        </div>
                      </div>
                      {tr.status === "active" && (
                        <div className="mt-0.5 flex items-center justify-between font-mono text-[10px] tabular-nums text-slate-500">
                          <span>
                            {formatFileSize(tr.transferredBytes)}
                            {tr.totalBytes > 0
                              ? ` / ${formatFileSize(tr.totalBytes)}`
                              : ""}
                          </span>
                          <span>
                            {speedBps > 0 ? `${formatFileSize(speedBps)}/s` : ""}
                            {etaSec > 0 ? ` · ~${formatDuration(etaSec)}` : ""}
                          </span>
                        </div>
                      )}
                      <div className="mt-1 h-1 w-full overflow-hidden rounded-full bg-slate-800">
                        <div
                          className={`h-full transition-[width] duration-150 ${
                            tr.status === "error"
                              ? "bg-rose-500"
                              : tr.status === "done"
                                ? "bg-emerald-500"
                                : "bg-blue-500"
                          }`}
                          style={{ width: `${pct}%` }}
                        />
                      </div>
                      {tr.error && (
                        <p
                          className="mt-1 truncate text-[10px] text-rose-400"
                          title={tr.error}
                        >
                          {tr.error}
                        </p>
                      )}
                    </div>
                  );
                })}
              </div>
            </div>
          )}
        </>
      )}
    </aside>
  );
}
