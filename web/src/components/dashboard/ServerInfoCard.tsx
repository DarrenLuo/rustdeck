import { Database, Globe, Lock, QrCode, Radio, ShieldCheck } from "lucide-react";
import type { DbBackend, ServerInfo } from "../../api/types";
import { useI18n } from "../../i18n";
import { CopyableValue } from "../CopyableValue";
import type { NavNavigate } from "../SidebarLayout";
import { ToneBadge, type BadgeTone } from "../StatusBadge";

interface ServerInfoCardProps {
  serverInfo?: ServerInfo;
  onNavigate: NavNavigate;
}

const DB_ENGINE_META: Record<DbBackend, { label: string; tone: BadgeTone }> = {
  sqlite: { label: "SQLite", tone: "cyan" },
  postgres: { label: "PostgreSQL", tone: "blue" },
  mysql: { label: "MySQL", tone: "amber" },
};

export function ServerInfoCard({ serverInfo, onNavigate }: ServerInfoCardProps) {
  const { t } = useI18n();
  const dbMeta = serverInfo?.db_backend
    ? DB_ENGINE_META[serverInfo.db_backend] ?? {
        label: String(serverInfo.db_backend),
        tone: "slate" as BadgeTone,
      }
    : null;

  const retentionDays = serverInfo?.audit_retention_days;
  const effectiveIdServer =
    serverInfo?.id_server ||
    (serverInfo?.rendezvous_enabled ? window.location.hostname : "");
  const versionText = serverInfo?.version
    ? `v${serverInfo.version.replace(/^v/i, "")}`
    : "";

  return (
    <section className="flex flex-col justify-between rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
      <div className="space-y-4">
        <div className="flex items-start justify-between gap-2.5">
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-blue-500/30 bg-blue-500/12 text-blue-400">
              <QrCode className="h-4 w-4" aria-hidden="true" />
            </div>
            <div>
              <h2 className="text-sm font-semibold text-slate-100">
                {t("dashboard.server.title")}
              </h2>
              <p className="text-xs text-slate-400">
                {t("dashboard.server.subtitle")}
              </p>
            </div>
          </div>

          {dbMeta && (
            <ToneBadge tone={dbMeta.tone} title={t("dashboard.server.dbTooltip")}>
              <Database className="h-3 w-3" aria-hidden="true" />
              <span>{dbMeta.label}</span>
            </ToneBadge>
          )}
        </div>

        <div className="flex flex-wrap gap-1.5">
          {typeof serverInfo?.trust_proxy === "boolean" && (
            <ToneBadge
              tone={serverInfo.trust_proxy ? "blue" : "slate"}
              title={
                serverInfo.trust_proxy
                  ? t("dashboard.server.trustProxyEnabledTip")
                  : t("dashboard.server.trustProxyDirectTip")
              }
            >
              <ShieldCheck className="h-3 w-3" aria-hidden="true" />
              <span>
                {serverInfo.trust_proxy
                  ? t("dashboard.server.trustProxyOn")
                  : t("dashboard.server.trustProxyOff")}
              </span>
            </ToneBadge>
          )}
          {typeof retentionDays === "number" && (
            <ToneBadge tone="slate" title={t("dashboard.server.auditRetentionTip")}>
              <span>
                {retentionDays > 0
                  ? t("dashboard.server.auditRetentionDays", { days: retentionDays })
                  : t("dashboard.server.auditRetentionForever")}
              </span>
            </ToneBadge>
          )}
          {typeof serverInfo?.allow_unbound_register === "boolean" && (
            <ToneBadge
              tone={serverInfo.allow_unbound_register ? "slate" : "emerald"}
              title={
                serverInfo.allow_unbound_register
                  ? t("dashboard.server.unboundAllowTip")
                  : t("dashboard.server.unboundDenyTip")
              }
            >
              <span>
                {serverInfo.allow_unbound_register
                  ? t("dashboard.server.unboundAllow")
                  : t("dashboard.server.unboundDeny")}
              </span>
            </ToneBadge>
          )}
          {typeof serverInfo?.encryption_at_rest === "boolean" && (
            <ToneBadge
              tone={serverInfo.encryption_at_rest ? "emerald" : "slate"}
              title={
                serverInfo.encryption_at_rest
                  ? t("dashboard.server.encryptionOnTip")
                  : t("dashboard.server.encryptionOffTip")
              }
            >
              <Lock className="h-3 w-3" aria-hidden="true" />
              <span>
                {serverInfo.encryption_at_rest
                  ? t("dashboard.server.encryptionOn")
                  : t("dashboard.server.encryptionOff")}
              </span>
            </ToneBadge>
          )}
          {serverInfo?.rendezvous_enabled && (
            <ToneBadge
              tone="cyan"
              title={t("dashboard.server.signalingBuiltinTip")}
            >
              <Radio className="h-3 w-3" aria-hidden="true" />
              <span>
                {t("dashboard.server.signalingBuiltin", {
                  mode: serverInfo.rendezvous_acl_mode || "permissive",
                })}
              </span>
            </ToneBadge>
          )}
          {!serverInfo?.rendezvous_enabled && serverInfo?.hbbs_proxy_enabled && (
            <ToneBadge
              tone="blue"
              title={t("dashboard.server.signalingProxyTip")}
            >
              <Radio className="h-3 w-3" aria-hidden="true" />
              <span>{t("dashboard.server.signalingProxy")}</span>
            </ToneBadge>
          )}
          {serverInfo?.builtin_relay_enabled && (
            <ToneBadge
              tone="violet"
              title={t("dashboard.server.relayBuiltinTip")}
            >
              <Globe className="h-3 w-3" aria-hidden="true" />
              <span>{t("dashboard.server.relayBuiltin")}</span>
            </ToneBadge>
          )}
        </div>

        <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/70 p-3.5 text-xs">
          {versionText && (
            <div className="flex items-center justify-between gap-2">
              <span className="text-slate-400">{t("dashboard.server.version")}</span>
              <CopyableValue
                value={versionText}
                label={t("dashboard.server.version")}
                className="font-semibold text-cyan-300"
              />
            </div>
          )}
          <div className="flex items-center justify-between gap-2">
            <span className="shrink-0 text-slate-400">
              {t("dashboard.server.apiServer")}
            </span>
            <CopyableValue
              value={window.location.origin}
              copiedToast={t("dashboard.copiedLabel", {
                label: t("dashboard.server.apiUrlLabel"),
              })}
              label={t("dashboard.server.apiUrlLabel")}
              className="max-w-[190px] text-cyan-300"
            />
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="shrink-0 text-slate-400">
              {t("dashboard.server.idServer")}
            </span>
            {effectiveIdServer ? (
              <CopyableValue
                value={effectiveIdServer}
                copiedToast={t("dashboard.copiedLabel", {
                  label: t("dashboard.server.idServer"),
                })}
                label={t("dashboard.server.idServer")}
                className="max-w-[190px] text-slate-200"
              />
            ) : (
              <span className="font-mono text-slate-500">
                {t("dashboard.server.notConfigured")}
              </span>
            )}
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="text-slate-400">{t("dashboard.server.autoAddAb")}</span>
            <ToneBadge tone={serverInfo?.auto_add_ab ? "emerald" : "slate"}>
              {serverInfo?.auto_add_ab
                ? t("dashboard.server.on")
                : t("dashboard.server.off")}
            </ToneBadge>
          </div>
          {typeof serverInfo?.web_remote_enabled === "boolean" && (
            <div className="flex items-center justify-between gap-2">
              <span className="text-slate-400">{t("dashboard.server.webRemote")}</span>
              <ToneBadge tone={serverInfo.web_remote_enabled ? "cyan" : "slate"}>
                {serverInfo.web_remote_enabled
                  ? t("dashboard.server.on")
                  : t("dashboard.server.off")}
              </ToneBadge>
            </div>
          )}
          <div className="flex items-center justify-between gap-2">
            <span className="text-slate-400">
              {t("dashboard.server.onlineTimeout")}
            </span>
            <span className="font-mono tabular-nums text-slate-300">
              {t("time.seconds", { n: serverInfo?.online_timeout_secs ?? 90 })}
            </span>
          </div>
        </div>
      </div>

      <button
        type="button"
        onClick={() => onNavigate("setup")}
        className="mt-5 flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-medium text-white transition hover:bg-blue-700"
      >
        <QrCode className="h-4 w-4" aria-hidden="true" />
        <span>{t("dashboard.server.goSetup")}</span>
      </button>
    </section>
  );
}
