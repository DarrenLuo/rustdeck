import { useEffect, useRef } from "react";
import { Download, Loader2, QrCode } from "lucide-react";
import { useI18n } from "../i18n";
import {
  downloadTextFile,
  sanitizeQrSvg,
  serializeSafeQrSvg,
} from "../utils/format";

interface QrBoxProps {
  svg?: string | null;
  ariaLabel?: string;
  loading?: boolean;
  caption?: string;
  emptyText?: string;
  downloadFilename?: string;
  onDownloaded?: () => void;
  sizeClass?: string;
}

export function QrBox({
  svg,
  ariaLabel = "QR Code",
  loading = false,
  caption,
  emptyText,
  downloadFilename,
  onDownloaded,
  sizeClass = "w-56 h-56",
}: QrBoxProps) {
  const { t } = useI18n();
  const mountRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const container = mountRef.current;
    if (!container) return;
    container.replaceChildren();
    if (!svg) return;
    const safeEl = sanitizeQrSvg(svg, ariaLabel);
    if (safeEl) {
      safeEl.setAttribute("width", "100%");
      safeEl.setAttribute("height", "100%");
      container.appendChild(safeEl);
    } else {
      container.textContent = t("qr.invalidSvg");
    }
  }, [svg, ariaLabel, t]);

  const handleDownload = () => {
    if (!svg || !downloadFilename) return;
    const serialized = serializeSafeQrSvg(svg, ariaLabel);
    if (!serialized) return;
    downloadTextFile(
      serialized,
      downloadFilename,
      "image/svg+xml;charset=utf-8",
    );
    onDownloaded?.();
  };

  return (
    <div className="flex flex-col items-center gap-3">
      {svg ? (
        <div className="qr-white-box relative rounded-2xl border-2 border-slate-200/90 bg-white p-3.5 shadow-xl shadow-black/40">
          <div
            ref={mountRef}
            className={`qr-svg-container flex items-center justify-center text-xs text-slate-600 ${sizeClass}`}
          />
          {loading && (
            <div className="absolute inset-0 flex items-center justify-center rounded-2xl bg-white/80 backdrop-blur-[1px]">
              <Loader2 className="h-7 w-7 animate-spin text-blue-600" />
            </div>
          )}
        </div>
      ) : (
        <div
          className={`flex flex-col items-center justify-center gap-2.5 rounded-2xl border border-dashed border-slate-700 bg-slate-950/70 p-5 text-center ${sizeClass}`}
        >
          {loading ? (
            <Loader2 className="h-7 w-7 animate-spin text-blue-400" />
          ) : (
            <QrCode className="h-9 w-9 text-slate-600" />
          )}
          <p className="text-xs leading-5 text-slate-400">
            {loading ? t("qr.generating") : (emptyText ?? t("qr.empty"))}
          </p>
        </div>
      )}

      {caption && (
        <p className="text-center text-xs text-slate-400">{caption}</p>
      )}

      {downloadFilename && svg && (
        <button
          type="button"
          onClick={handleDownload}
          className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800/80 px-3 py-1.5 text-xs font-medium text-slate-200 transition hover:bg-slate-700"
        >
          <Download className="h-3.5 w-3.5" />
          <span>{t("qr.downloadSvg")}</span>
        </button>
      )}
    </div>
  );
}
