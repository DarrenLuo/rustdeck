import { Check, Clipboard as ClipboardIcon, Copy, Send, X } from "lucide-react";
import { useI18n } from "../../i18n";

interface RemoteClipboardDrawerProps {
  remoteClipboard: string;
  localClipboardDraft: string;
  copiedRemoteClip: boolean;
  onChangeLocalDraft: (val: string) => void;
  onCopyRemote: () => void;
  onReadLocal: () => void;
  onPush: () => void;
  onClose: () => void;
}

export function RemoteClipboardDrawer({
  remoteClipboard,
  localClipboardDraft,
  copiedRemoteClip,
  onChangeLocalDraft,
  onCopyRemote,
  onReadLocal,
  onPush,
  onClose,
}: RemoteClipboardDrawerProps) {
  const { t } = useI18n();

  return (
    <aside
      aria-label={t("remote.clipboard.title")}
      className="fixed top-16 right-4 z-40 w-[340px] max-w-[92vw] rounded-2xl border border-slate-700/80 bg-slate-900/95 p-4 shadow-2xl backdrop-blur-xl select-text"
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
              onClick={onCopyRemote}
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
                onClick={onReadLocal}
                className="rounded-md px-1.5 py-0.5 text-slate-300 hover:bg-slate-800"
              >
                {t("remote.clipboard.readLocal")}
              </button>
            )}
          </div>
          <textarea
            rows={3}
            value={localClipboardDraft}
            onChange={(e) => onChangeLocalDraft(e.target.value)}
            placeholder={t("remote.clipboard.sendPlaceholder")}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-2.5 py-2 text-xs text-slate-100 placeholder-slate-500 focus:border-blue-500 focus:outline-none"
          />
          <button
            type="button"
            disabled={!localClipboardDraft}
            onClick={onPush}
            className="mt-2 inline-flex w-full items-center justify-center gap-1.5 rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white transition hover:bg-blue-500 disabled:opacity-40"
          >
            <Send className="h-3.5 w-3.5" />
            <span>{t("remote.clipboard.sendBtn")}</span>
          </button>
        </div>
      </div>
    </aside>
  );
}
