import { Copy, Info, Smartphone } from "lucide-react";
import type { ClientConfigResponse } from "../../api/types";
import { useI18n } from "../../i18n";
import { QrBox } from "../QrBox";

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
    <section className="flex flex-col rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)] p-5">
      <div className="mb-4 flex items-center justify-between gap-2 border-b border-[var(--border-subtle)] pb-3.5">
        <div className="flex items-center gap-2">
          <Smartphone className="h-4 w-4 text-[var(--brand-ink)]" aria-hidden="true" />
          <h2 className="text-[15px] font-semibold tracking-[-0.015em] text-slate-100">
            {t("setup.mobile.title")}
          </h2>
        </div>
        <span className="font-mono text-[13px] text-slate-400">
          {t("setup.mobile.protocolBadge")}
        </span>
      </div>

      <QrBox
        svg={loading ? undefined : config?.qr_svg}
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
          disabled={loading || !config?.config_string}
          onClick={onCopyConfig}
          className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--border-strong)] bg-[var(--surface-2)] px-3.5 py-1.5 text-[13px] font-medium text-slate-200 transition-colors hover:bg-[var(--surface-3)] hover:text-slate-100 disabled:opacity-40"
        >
          <Copy className="h-3.5 w-3.5" />
          <span>{t("setup.copyConfigShortBtn")}</span>
        </button>
      </div>

      <ol className="mt-5 space-y-2 border-t border-[var(--border-subtle)] pt-4 text-[13px] leading-relaxed text-slate-300">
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
