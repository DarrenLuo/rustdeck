import { Copy, Info, Smartphone } from "lucide-react";
import type { ClientConfigResponse } from "../../api/types";
import { useI18n } from "../../i18n";
import { QrBox } from "../QrBox";
import { ToneBadge } from "../StatusBadge";

interface SetupMobileQrCardProps {
  config: ClientConfigResponse | null;
  loading: boolean;
  onCopyConfig: () => void;
  onDownloaded: () => void;
}

export function SetupMobileQrCard({
  config,
  loading,
  onCopyConfig,
  onDownloaded,
}: SetupMobileQrCardProps) {
  const { t } = useI18n();
  const safeFileHost =
    (config?.host || "rustdesk")
      .replace(/[^a-zA-Z0-9._-]+/g, "_")
      .replace(/^_+|_+$/g, "") || "rustdesk";

  return (
    <section className="flex flex-col rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
      <div className="mb-4 flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Smartphone className="h-4 w-4 text-cyan-400" />
          <h3 className="text-sm font-semibold text-slate-100">
            {t("setup.mobile.title")}
          </h3>
        </div>
        <ToneBadge tone="cyan">{t("setup.mobile.protocolBadge")}</ToneBadge>
      </div>

      <QrBox
        svg={config?.qr_svg}
        loading={loading}
        ariaLabel={t("setup.mobile.qrAria")}
        caption={
          config?.host
            ? t("setup.mobile.qrCaption", { host: config.host })
            : undefined
        }
        emptyText={t("setup.mobile.qrEmpty")}
        downloadFilename={
          config?.qr_svg ? `rustdesk-qr-${safeFileHost}.svg` : undefined
        }
        onDownloaded={onDownloaded}
      />

      <div className="mt-3 flex justify-center">
        <button
          type="button"
          disabled={!config?.config_string}
          onClick={onCopyConfig}
          className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600/90 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-blue-500 disabled:opacity-40"
        >
          <Copy className="h-3.5 w-3.5" />
          <span>{t("setup.copyConfigShortBtn")}</span>
        </button>
      </div>

      <ol className="mt-5 space-y-2 border-t border-slate-800/80 pt-4 text-xs leading-5 text-slate-300">
        <li>{t("setup.mobile.step1")}</li>
        <li>{t("setup.mobile.step2")}</li>
        <li>{t("setup.mobile.step3")}</li>
      </ol>

      <div className="mt-4 flex items-start gap-2 rounded-xl border border-cyan-500/25 bg-cyan-500/8 p-3 text-xs leading-5 text-cyan-200">
        <Info className="mt-0.5 h-4 w-4 shrink-0 text-cyan-400" />
        <span>
          <strong>{t("setup.mobile.iosTipTitle")}</strong>
          {t("setup.mobile.iosTipBefore")}
          <code className="font-mono">hbbs</code>
          {t("setup.mobile.iosTipAfter")}
        </span>
      </div>
    </section>
  );
}
