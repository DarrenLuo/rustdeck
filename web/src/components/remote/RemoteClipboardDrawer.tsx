import { useRef, type ChangeEvent, type ClipboardEvent } from "react";
import {
  Check,
  Clipboard as ClipboardIcon,
  Copy,
  Download,
  Image as ImageIcon,
  Send,
  Trash2,
  X,
} from "lucide-react";
import { useI18n } from "../../i18n";

interface RemoteClipboardDrawerProps {
  remoteClipboard: string;
  remoteClipboardImage?: string | null;
  localClipboardDraft: string;
  copiedRemoteClip: boolean;
  secureContext: boolean;
  autoSyncLocal: boolean;
  onToggleAutoSyncLocal: (enabled: boolean) => void;
  onChangeLocalDraft: (val: string) => void;
  history: string[];
  pending: boolean;
  onCopyRemote: (text: string) => void;
  onReadLocal: () => void;
  onPush: () => void;
  onPushImage?: (file: Blob) => void;
  onClearRemoteImage?: () => void;
  onClose: () => void;
}

export function RemoteClipboardDrawer({
  remoteClipboard,
  remoteClipboardImage = null,
  localClipboardDraft,
  copiedRemoteClip,
  secureContext,
  autoSyncLocal,
  onToggleAutoSyncLocal,
  onChangeLocalDraft,
  onCopyRemote,
  history,
  pending,
  onReadLocal,
  onPush,
  onPushImage,
  onClearRemoteImage,
  onClose,
}: RemoteClipboardDrawerProps) {
  const { t } = useI18n();
  const imgInputRef = useRef<HTMLInputElement | null>(null);
  const canReadLocal =
    secureContext &&
    typeof navigator !== "undefined" &&
    Boolean(navigator.clipboard?.readText);
  const canWriteLocal =
    secureContext &&
    typeof navigator !== "undefined" &&
    Boolean(navigator.clipboard?.writeText);

  const handlePaste = (e: ClipboardEvent<HTMLTextAreaElement>) => {
    if (!onPushImage || !e.clipboardData?.items) return;
    for (const item of Array.from(e.clipboardData.items)) {
      if (item.type.startsWith("image/")) {
        const file = item.getAsFile();
        if (file) {
          e.preventDefault();
          onPushImage(file);
          return;
        }
      }
    }
  };

  const handlePickImage = (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (file && onPushImage) {
      onPushImage(file);
    }
  };

  return (
    <aside
      aria-label={t("remote.clipboard.title")}
      className="fixed inset-x-[max(8px,env(safe-area-inset-left),env(safe-area-inset-right))] bottom-2 z-40 max-h-[82dvh] overflow-y-auto overscroll-contain rounded-2xl border border-slate-700/80 bg-slate-900/95 p-4 pb-[max(1rem,env(safe-area-inset-bottom))] shadow-2xl backdrop-blur-xl select-text sm:pointer-fine:inset-x-auto sm:pointer-fine:top-16 sm:pointer-fine:right-4 sm:pointer-fine:bottom-auto sm:pointer-fine:max-h-[calc(100dvh-5rem)] sm:pointer-fine:w-[360px]"
    >
      <div className="mb-3 flex items-center justify-between">
        <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
          <ClipboardIcon className="h-4 w-4 text-blue-400" />
          <span>{t("remote.clipboard.title")}</span>
        </div>
        <button
          type="button"
          onClick={onClose}
          aria-label={t("common.close")}
          className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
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
              onClick={() => onCopyRemote(remoteClipboard)}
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
              <span className="text-slate-500">
                {t("remote.clipboard.remoteEmpty")}
              </span>
            )}
          </div>
          <label
            className={`mt-2 flex items-center justify-between gap-2 rounded-lg border border-slate-800/80 bg-slate-950/60 px-2.5 py-1.5 text-xs transition-colors ${
              canWriteLocal
                ? "cursor-pointer text-slate-300 hover:border-slate-700"
                : "cursor-not-allowed text-slate-500 opacity-70"
            }`}
            title={
              canWriteLocal
                ? t("remote.clipboard.autoSyncHint")
                : t("remote.clipboard.autoSyncNeedsHttps")
            }
          >
            <span className="min-w-0 leading-4">
              {t("remote.clipboard.autoSyncLabel")}
            </span>
            <input
              type="checkbox"
              disabled={!canWriteLocal}
              checked={canWriteLocal && autoSyncLocal}
              onChange={(e) => onToggleAutoSyncLocal(e.target.checked)}
              className="h-3.5 w-3.5 shrink-0 rounded border-slate-600 bg-slate-900 text-base accent-blue-500 sm:pointer-fine:text-xs"
            />
          </label>
        </div>

        {history.length > 1 && (
          <details className="rounded-xl border border-slate-800/90 bg-slate-950/60 px-3 py-2 text-xs text-slate-300">
            <summary className="cursor-pointer select-none font-medium text-slate-300 transition-colors hover:text-slate-100">
              {t("remote.clipboard.history")} ({history.slice(1).filter(Boolean).length})
            </summary>
            <div className="mt-2 space-y-1.5 border-t border-slate-800/80 pt-2">
              {history.slice(1).filter(Boolean).map((text, index) => (
                <div
                  key={index}
                  className="flex items-center justify-between gap-2 rounded-lg border border-slate-800/70 bg-slate-900/70 px-2.5 py-1.5"
                >
                  <span className="min-w-0 flex-1 truncate font-mono text-[11px] whitespace-pre text-slate-300">
                    {text}
                  </span>
                  <button
                    type="button"
                    className="shrink-0 rounded-md border border-slate-700/80 bg-slate-800/80 px-2 py-0.5 text-[11px] font-medium text-blue-300 transition-colors hover:bg-slate-700 hover:text-blue-200"
                    onClick={() => onCopyRemote(text)}
                  >
                    {t("remote.clipboard.copyLocal")}
                  </button>
                </div>
              ))}
            </div>
          </details>
        )}
        {remoteClipboardImage && (
          <div className="rounded-xl border border-slate-800 bg-slate-950/80 p-2.5">
            <div className="mb-1.5 flex items-center justify-between text-[11px] text-slate-400">
              <span className="inline-flex items-center gap-1">
                <ImageIcon className="h-3 w-3 text-cyan-400" />
                <span>{t("remote.clipboard.remoteImageLabel")}</span>
              </span>
              <div className="flex items-center gap-1">
                <a
                  href={`data:image/png;base64,${remoteClipboardImage}`}
                  download="remote-clipboard.png"
                  className="inline-flex items-center gap-1 rounded-md px-1.5 py-0.5 text-cyan-300 hover:bg-slate-800"
                >
                  <Download className="h-3 w-3" />
                  <span>PNG</span>
                </a>
                {onClearRemoteImage && (
                  <button
                    type="button"
                    onClick={onClearRemoteImage}
                    aria-label={t("remote.clipboard.clear")}
                    className="rounded-md p-0.5 text-slate-400 hover:bg-slate-800 hover:text-slate-200"
                  >
                    <X className="h-3 w-3" />
                  </button>
                )}
              </div>
            </div>
            <img
              src={`data:image/png;base64,${remoteClipboardImage}`}
              alt={t("remote.clipboard.remoteImageLabel")}
              className="max-h-28 w-full rounded-lg border border-slate-800 bg-slate-900 object-contain"
            />
          </div>
        )}

        <div>
          <div className="mb-1 flex items-center justify-between gap-2 text-xs text-slate-400">
            <span>{t("remote.clipboard.sendLabel")}</span>
            <div className="flex items-center gap-1">
              {localClipboardDraft && (
                <button
                  type="button"
                  onClick={() => onChangeLocalDraft("")}
                  title={t("remote.clipboard.clear")}
                  className="inline-flex items-center gap-0.5 rounded-md px-1.5 py-0.5 text-slate-400 hover:bg-slate-800 hover:text-slate-200"
                >
                  <Trash2 className="h-3 w-3" />
                  <span>{t("remote.clipboard.clear")}</span>
                </button>
              )}
              <button
                type="button"
                disabled={!canReadLocal}
                onClick={onReadLocal}
                title={
                  canReadLocal
                    ? t("remote.clipboard.readLocal")
                    : t("remote.clipboard.readNeedsHttps")
                }
                className="rounded-md px-1.5 py-0.5 text-slate-300 hover:bg-slate-800 disabled:cursor-not-allowed disabled:opacity-45"
              >
                {t("remote.clipboard.readLocal")}
              </button>
            </div>
          </div>
          <textarea
            rows={3}
            value={localClipboardDraft}
            onChange={(e) => onChangeLocalDraft(e.target.value)}
            onPaste={handlePaste}
            onKeyDown={(e) => {
              if ((e.ctrlKey || e.metaKey) && e.key === "Enter" && localClipboardDraft) {
                e.preventDefault();
                onPush();
              }
            }}
            placeholder={t("remote.clipboard.sendPlaceholder")}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-2 text-base text-slate-100 placeholder-slate-500 focus:border-blue-500 focus:outline-none sm:pointer-fine:text-xs"
          />
          <div className="mt-1.5 flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              {onPushImage && (
                <>
                  <input
                    ref={imgInputRef}
                    type="file"
                    accept="image/*"
                    onChange={handlePickImage}
                    className="hidden text-base sm:pointer-fine:text-xs"
                  />
                  <button
                    type="button"
                    disabled={pending}
                    onClick={() => imgInputRef.current?.click()}
                    title={t("remote.clipboard.sendImageTip")}
                    className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2 py-1 text-[11px] font-medium text-slate-200 hover:bg-slate-700"
                  >
                    <ImageIcon className="h-3.5 w-3.5 text-cyan-400" />
                    <span>{t("remote.clipboard.sendImage")}</span>
                  </button>
                </>
              )}
              <span className="text-[10px] text-slate-500">
                {t("remote.clipboard.shortcutHint")}
              </span>
            </div>
            <button
              type="button"
              disabled={pending || !localClipboardDraft}
              onClick={onPush}
              className="inline-flex items-center justify-center gap-1.5 rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white transition hover:bg-blue-500 disabled:opacity-40"
            >
              <Send className="h-3.5 w-3.5" />
              <span>{t(pending ? "remote.clipboard.pending" : "remote.clipboard.sendBtn")}</span>
            </button>
          </div>
        </div>
      </div>
    </aside>
  );
}
