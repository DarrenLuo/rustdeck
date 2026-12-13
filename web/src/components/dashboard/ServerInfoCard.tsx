import { Database, QrCode, RefreshCw } from "lucide-react";
import type { DbBackend, ServerInfo, UpdateCheckResponse } from "../../api/types";
import { useI18n } from "../../i18n";
import { CopyableValue } from "../CopyableValue";
import type { NavNavigate } from "../SidebarLayout";

interface ServerInfoCardProps {
  serverInfo?: ServerInfo;
  isAdmin?: boolean;
  updateInfo?: UpdateCheckResponse | null;
  checkingUpdates?: boolean;
  onCheckUpdates?: () => void;
  onNavigate: NavNavigate;
}

const DB_ENGINE_LABELS: Record<DbBackend, string> = {
  sqlite: "SQLite",
  postgres: "PostgreSQL",
  mysql: "MySQL",
};

export function ServerInfoCard({
  serverInfo,
  isAdmin = false,
  updateInfo,
  checkingUpdates = false,
  onCheckUpdates,
  onNavigate,
}: ServerInfoCardProps) {
  const { t } = useI18n();
  const dbLabel = serverInfo?.db_backend
    ? DB_ENGINE_LABELS[serverInfo.db_backend] ?? String(serverInfo.db_backend)
    : null;

  const retentionDays = serverInfo?.audit_retention_days;
  const effectiveIdServer =
    serverInfo?.id_server ||
    (serverInfo?.rendezvous_enabled ? window.location.hostname : "");
  const versionText = serverInfo?.version
    ? `v${serverInfo.version.replace(/^v/i, "")}`
    : "";

  const runtimeSummaryParts: string[] = [];
  if (typeof serverInfo?.trust_proxy === "boolean") {
    runtimeSummaryParts.push(
      serverInfo.trust_proxy
        ? t("dashboard.server.trustProxyOn")
        : t("dashboard.server.trustProxyOff"),
    );
  }
  if (typeof retentionDays === "number") {
    runtimeSummaryParts.push(
      retentionDays > 0
        ? t("dashboard.server.auditRetentionDays", { days: retentionDays })
        : t("dashboard.server.auditRetentionForever"),
    );
  }
  if (typeof serverInfo?.encryption_at_rest === "boolean") {
    runtimeSummaryParts.push(
      serverInfo.encryption_at_rest
        ? t("dashboard.server.encryptionOn")
        : t("dashboard.server.encryptionOff"),
    );
  }
  if (serverInfo?.rendezvous_enabled) {
    runtimeSummaryParts.push(
      t("dashboard.server.signalingBuiltin", {
        mode: serverInfo.rendezvous_acl_mode || "permissive",
      }),
    );
  } else if (serverInfo?.hbbs_proxy_enabled) {
    runtimeSummaryParts.push(t("dashboard.server.signalingProxy"));
  }
  if (serverInfo?.builtin_relay_enabled) {
    runtimeSummaryParts.push(t("dashboard.server.relayBuiltin"));
  }

  return (
    <section className="flex h-full flex-col justify-between rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)]">
      <div>
        <div className="flex items-start justify-between gap-3 border-b border-[var(--border-subtle)] px-5 py-3.5">
          <div className="min-w-0">
            <h2 className="text-[15px] font-semibold tracking-[-0.015em] text-slate-100">
              {t("dashboard.server.title")}
            </h2>
            <p className="mt-0.5 text-[13px] text-slate-400">
              {t("dashboard.server.subtitle")}
            </p>
          </div>

          {dbLabel && (
            <span
              title={t("dashboard.server.dbTooltip")}
              className="inline-flex shrink-0 items-center gap-1.5 pt-0.5 text-[13px] font-medium text-slate-300"
            >
              <Database className="h-3.5 w-3.5 text-slate-400" aria-hidden="true" />
              <span>{dbLabel}</span>
            </span>
          )}
        </div>

        <dl className="divide-y divide-[var(--border-subtle)] px-5 text-[13px]">
          {versionText && (
            <div className="flex items-center justify-between gap-2 py-2.5">
              <dt className="text-slate-400">{t("dashboard.server.version")}</dt>
              <dd className="flex items-center gap-1.5">
                <CopyableValue
                  value={versionText}
                  label={t("dashboard.server.version")}
                  className="font-semibold text-[var(--brand-ink)]"
                />
                {updateInfo?.update_available && updateInfo.latest_version && (
                  <a
                    href={updateInfo.release_url}
                    target="_blank"
                    rel="noopener noreferrer"
                    className="font-mono text-[13px] font-semibold text-cyan-300 hover:underline"
                    title={t("dashboard.update.viewRelease")}
                  >
                    → v{updateInfo.latest_version}
                  </a>
                )}
                {isAdmin && onCheckUpdates && (
                  <button
                    type="button"
                    onClick={onCheckUpdates}
                    disabled={checkingUpdates}
                    title={t("dashboard.update.checkNow")}
                    aria-label={t("dashboard.update.checkNow")}
                    className="flex h-6 w-6 items-center justify-center rounded-md text-slate-400 transition-colors hover:bg-[var(--surface-2)] hover:text-slate-100 disabled:opacity-50"
                  >
                    <RefreshCw
                      className={`h-3.5 w-3.5 ${checkingUpdates ? "animate-spin text-[var(--brand-ink)]" : ""}`}
                      aria-hidden="true"
                    />
                  </button>
                )}
              </dd>
            </div>
          )}

          <div className="flex items-center justify-between gap-2 py-2.5">
            <dt className="shrink-0 text-slate-400">
              {t("dashboard.server.apiServer")}
            </dt>
            <dd className="min-w-0">
              <CopyableValue
                value={window.location.origin}
                copiedToast={t("dashboard.copiedLabel", {
                  label: t("dashboard.server.apiUrlLabel"),
                })}
                label={t("dashboard.server.apiUrlLabel")}
                className="max-w-[200px] text-slate-200"
              />
            </dd>
          </div>

          <div className="flex items-center justify-between gap-2 py-2.5">
            <dt className="shrink-0 text-slate-400">
              {t("dashboard.server.idServer")}
            </dt>
            <dd className="min-w-0">
              {effectiveIdServer ? (
                <CopyableValue
                  value={effectiveIdServer}
                  copiedToast={t("dashboard.copiedLabel", {
                    label: t("dashboard.server.idServer"),
                  })}
                  label={t("dashboard.server.idServer")}
                  className="max-w-[200px] text-slate-200"
                />
              ) : (
                <span className="font-mono text-slate-500">
                  {t("dashboard.server.notConfigured")}
                </span>
              )}
            </dd>
          </div>

          <div className="flex items-center justify-between gap-2 py-2.5">
            <dt className="text-slate-400">{t("dashboard.server.autoAddAb")}</dt>
            <dd
              className={`font-medium ${
                serverInfo?.auto_add_ab ? "text-emerald-300" : "text-slate-400"
              }`}
            >
              {serverInfo?.auto_add_ab
                ? t("dashboard.server.on")
                : t("dashboard.server.off")}
            </dd>
          </div>

          {typeof serverInfo?.web_remote_enabled === "boolean" && (
            <div className="flex items-center justify-between gap-2 py-2.5">
              <dt className="text-slate-400">{t("dashboard.server.webRemote")}</dt>
              <dd
                className={`font-medium ${
                  serverInfo.web_remote_enabled ? "text-cyan-300" : "text-slate-400"
                }`}
              >
                {serverInfo.web_remote_enabled
                  ? t("dashboard.server.on")
                  : t("dashboard.server.off")}
              </dd>
            </div>
          )}

          <div className="flex items-center justify-between gap-2 py-2.5">
            <dt className="text-slate-400">
              {t("dashboard.server.onlineTimeout")}
            </dt>
            <dd className="font-mono tabular-nums text-slate-200">
              {t("time.seconds", { n: serverInfo?.online_timeout_secs ?? 90 })}
            </dd>
          </div>

          {runtimeSummaryParts.length > 0 && (
            <div className="py-2.5 text-[13px] leading-relaxed text-slate-400">
              {runtimeSummaryParts.join(" · ")}
            </div>
          )}
        </dl>
      </div>

      <div className="border-t border-[var(--border-subtle)] p-4">
        <button
          type="button"
          onClick={() => onNavigate("setup")}
          className="btn-brand-primary flex w-full items-center justify-center gap-2 rounded-lg px-4 py-2.5 text-sm font-semibold text-white"
        >
          <QrCode className="h-4 w-4" aria-hidden="true" />
          <span>{t("dashboard.server.goSetup")}</span>
        </button>
      </div>
    </section>
  );
}
