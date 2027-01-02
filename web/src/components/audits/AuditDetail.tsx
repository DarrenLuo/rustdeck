import { Copy } from "lucide-react";
import type { AuditLog } from "../../api/types";
import { useI18n } from "../../i18n";
import { copyToClipboard, formatRustDeskId, formatTime, formatUtcTime } from "../../utils/format";
import { CopyableValue } from "../CopyableValue";
import { Modal } from "../Modal";
import type { NavNavigate } from "../navConfig";
import { useToast } from "../ToastProvider";
import { AuditBadges, formatControllerIdentity, formatSummary } from "./AuditEntry";

interface AuditDetailProps {
  audit: AuditLog | null;
  tzLabel: string;
  onClose: () => void;
  onNavigate: NavNavigate;
}

export function AuditDetail({ audit, tzLabel, onClose, onNavigate }: AuditDetailProps) {
  const { t } = useI18n();
  const { showToast } = useToast();

  const handleCopyJson = async (audit: AuditLog) => {
    const ok = await copyToClipboard(JSON.stringify(audit, null, 2));
    showToast(
      ok ? t("audits.copiedJson") : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  return (
    <Modal
      open={Boolean(audit)}
      onClose={onClose}
      title={t("audits.detailTitle", { id: audit?.id ?? "" })}
      subtitle={
        audit
          ? `${formatTime(audit.created_at)} (${tzLabel})`
          : ""
      }
      size="lg"
      footer={
        audit && (
          <>
            <button
              type="button"
              onClick={() => void handleCopyJson(audit)}
              className="inline-flex items-center gap-1.5 rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
            >
              <Copy className="h-3.5 w-3.5" />
              <span>{t("audits.copyJson")}</span>
            </button>
            <button
              type="button"
              onClick={onClose}
              className="rounded-lg bg-blue-600 px-4 py-2 text-xs font-medium text-white hover:bg-blue-500"
            >
              {t("common.close")}
            </button>
          </>
        )
      }
    >
      {audit && (
        <div className="space-y-4">
          <dl className="grid grid-cols-1 gap-3 rounded-xl border border-slate-800 bg-slate-950/60 p-4 text-xs sm:grid-cols-2">
            <div>
              <dt className="text-slate-500">{t("audits.detail.localTime")}</dt>
              <dd className="mt-1 font-mono tabular-nums text-slate-200">
                {formatTime(audit.created_at)} ({tzLabel})
              </dd>
            </div>
            <div>
              <dt className="text-slate-500">{t("audits.detail.utcTime")}</dt>
              <dd className="mt-1 font-mono tabular-nums text-slate-300">
                {formatUtcTime(audit.created_at)}
              </dd>
            </div>
            <div>
              <dt className="text-slate-500">{t("audits.detail.typeAction")}</dt>
              <dd className="mt-1 flex flex-wrap items-center gap-1.5">
                <AuditBadges audit={audit} />
              </dd>
            </div>
            <div>
              <dt className="text-slate-500">{t("audits.detail.device")}</dt>
              <dd className="mt-1 font-mono text-slate-200">
                {audit.device_id ? (
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => {
                        const id = audit.device_id;
                        onClose();
                        onNavigate("devices", { q: id });
                      }}
                      className="font-semibold text-blue-300 hover:underline"
                    >
                      {formatRustDeskId(audit.device_id)}
                    </button>
                    <CopyableValue
                      value={audit.device_id}
                      display=""
                      className="text-slate-500 hover:text-slate-200"
                    />
                  </div>
                ) : (
                  "-"
                )}
              </dd>
            </div>
            <div>
              <dt className="text-slate-500">{t("audits.detail.controller")}</dt>
              <dd className="mt-1 font-mono text-slate-200">
                {formatControllerIdentity(audit, t) ||
                  (typeof audit.info?.username === "string"
                    ? audit.info.username
                    : "-")}
              </dd>
            </div>
            <div>
              <dt className="text-slate-500">{t("audits.detail.sourceIp")}</dt>
              <dd className="mt-1 font-mono text-slate-200">
                {audit.ip ? (
                  <CopyableValue
                    value={audit.ip}
                    className="font-mono text-xs text-slate-200"
                  />
                ) : (
                  "-"
                )}
              </dd>
            </div>
            {(typeof audit.info?.transport === "string" ||
              audit.info?.read_only === true ||
              audit.conn_id > 0) && (
              <div>
                <dt className="text-slate-500">
                  {t("audits.detail.transport")}
                </dt>
                <dd className="mt-1 font-mono text-slate-300">
                  {[
                    typeof audit.info?.transport === "string"
                      ? audit.info.transport
                      : "",
                    audit.info?.read_only === true
                      ? t("dashboard.activeConns.readOnlyBadge")
                      : "",
                    audit.conn_id > 0
                      ? `conn #${audit.conn_id}`
                      : "",
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </dd>
              </div>
            )}
            <div className="sm:col-span-2">
              <dt className="text-slate-500">{t("audits.detail.note")}</dt>
              <dd className="mt-1 break-words text-slate-200">
                {formatSummary(audit, t)}
              </dd>
            </div>
          </dl>

          <details className="rounded-xl border border-slate-800 bg-slate-950/70">
            <summary className="cursor-pointer px-4 py-2.5 text-xs font-medium text-slate-300 select-none hover:text-slate-100">
              {t("audits.detail.rawJson")}
            </summary>
            <pre className="max-h-[42vh] overflow-auto border-t border-slate-800 p-4 font-mono text-xs leading-5 text-cyan-200">
              {JSON.stringify(audit, null, 2)}
            </pre>
          </details>
        </div>
      )}
    </Modal>
  );
}
