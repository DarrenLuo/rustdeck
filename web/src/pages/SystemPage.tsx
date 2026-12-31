import { useCallback, useEffect, useRef, useState } from "react";
import {
  BellRing,
  Loader2,
  Pencil,
  Plus,
  Send,
  Trash2,
} from "lucide-react";
import {
  deleteWebhook,
  listWebhooks,
  testWebhook,
  updateWebhook,
} from "../api/system";
import type { WebhookConfig } from "../api/types";
import { useConfirm } from "../components/ConfirmDialog";
import { ToneBadge } from "../components/StatusBadge";
import { BackupAndCliSection } from "../components/system/BackupAndCliSection";
import { OidcProvidersSection } from "../components/system/OidcProvidersSection";
import { SignalingRelaySection } from "../components/system/SignalingRelaySection";
import {
  getEventLabel,
  getProviderMeta,
} from "../components/system/webhookMeta";
import { WebhookModal } from "../components/system/WebhookModal";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";

interface SystemPageProps {
  refreshTick: number;
  relayRefreshTick: number;
  onBackupImported: () => Promise<void>;
}

export function SystemPage({
  refreshTick,
  relayRefreshTick,
  onBackupImported,
}: SystemPageProps) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();

  const tRef = useRef(t);
  tRef.current = t;
  const toastRef = useRef(showToast);
  toastRef.current = showToast;
  const reqSeqRef = useRef(0);
  const initializedRef = useRef(false);

  const [webhooks, setWebhooks] = useState<WebhookConfig[]>([]);
  const [loading, setLoading] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<WebhookConfig | null>(null);
  const [testingIds, setTestingIds] = useState<Set<number>>(() => new Set());
  const [togglingIds, setTogglingIds] = useState<Set<number>>(() => new Set());
  const [deletingIds, setDeletingIds] = useState<Set<number>>(() => new Set());

  const loadWebhooks = useCallback(async (silent = false) => {
    const seq = ++reqSeqRef.current;
    if (!silent) setLoading(true);
    try {
      const data = await listWebhooks();
      if (seq !== reqSeqRef.current) return;
      setWebhooks(data);
    } catch (err) {
      if (seq !== reqSeqRef.current) return;
      if (!silent) {
        toastRef.current(
          err instanceof Error
            ? err.message
            : tRef.current("system.webhook.loadFailed"),
          "error",
        );
      }
    } finally {
      if (seq === reqSeqRef.current) setLoading(false);
    }
  }, []);

  useEffect(() => {
    const silent = initializedRef.current;
    initializedRef.current = true;
    void loadWebhooks(silent);
  }, [loadWebhooks, refreshTick]);

  const handleToggleEnabled = async (wh: WebhookConfig) => {
    setTogglingIds((prev) => new Set(prev).add(wh.id));
    try {
      await updateWebhook(wh.id, {
        name: wh.name,
        provider: wh.provider,
        url: wh.url,
        events: wh.events,
        enabled: !wh.enabled,
      });
      showToast(
        !wh.enabled
          ? t("system.webhook.enabledToast", { name: wh.name })
          : t("system.webhook.disabledToast", { name: wh.name }),
        "success",
      );
      await loadWebhooks(true);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.webhook.toggleFailed"),
        "error",
      );
    } finally {
      setTogglingIds((prev) => {
        const next = new Set(prev);
        next.delete(wh.id);
        return next;
      });
    }
  };

  const handleTest = async (wh: WebhookConfig) => {
    setTestingIds((prev) => new Set(prev).add(wh.id));
    try {
      const res = await testWebhook(wh.id);
      showToast(
        t("system.webhook.testSuccess", { name: wh.name, status: res.status }),
        "success",
      );
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.webhook.testFailed"),
        "error",
      );
    } finally {
      setTestingIds((prev) => {
        const next = new Set(prev);
        next.delete(wh.id);
        return next;
      });
    }
  };

  const handleDelete = async (wh: WebhookConfig) => {
    const ok = await confirm({
      title: t("system.webhook.deleteTitle"),
      message: t("system.webhook.deleteConfirm", { name: wh.name }),
      confirmText: t("common.delete"),
      danger: true,
    });
    if (!ok) return;
    setDeletingIds((prev) => new Set(prev).add(wh.id));
    try {
      await deleteWebhook(wh.id);
      showToast(t("system.webhook.deleted"), "success");
      await loadWebhooks(true);
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.webhook.deleteFailed"),
        "error",
      );
    } finally {
      setDeletingIds((prev) => {
        const next = new Set(prev);
        next.delete(wh.id);
        return next;
      });
    }
  };

  const handleBackupImported = async () => {
    await Promise.all([loadWebhooks(), onBackupImported()]);
  };

  return (
    <div className="space-y-6">
      {/* Section A: Webhook Realtime Notifications */}
      <section className="overflow-hidden rounded-2xl border border-slate-800/90 bg-slate-900/75">
        <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800/80 px-5 py-4">
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-amber-500/30 bg-amber-500/12 text-amber-400">
              <BellRing className="h-4 w-4" />
            </div>
            <div>
              <h2 className="text-sm font-semibold text-slate-100">
                {t("system.webhook.sectionTitle", { count: webhooks.length })}
              </h2>
              <p className="text-xs text-slate-400">
                {t("system.webhook.sectionSubtitle")}
              </p>
            </div>
          </div>

          <button
            type="button"
            onClick={() => {
              setEditing(null);
              setModalOpen(true);
            }}
            className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-xs font-medium text-white transition hover:bg-blue-500"
          >
            <Plus className="h-4 w-4" />
            <span>{t("system.webhook.createBtn")}</span>
          </button>
        </div>

        {loading && webhooks.length === 0 ? (
          <div className="px-5 py-10 text-center text-sm text-slate-500">
            {t("system.webhook.loading")}
          </div>
        ) : webhooks.length === 0 ? (
          <div className="px-5 py-10 text-center text-sm text-slate-500">
            {t("system.webhook.empty")}
          </div>
        ) : (
          <div className="divide-y divide-slate-800/70">
            {webhooks.map((wh) => {
              const pMeta = getProviderMeta(wh.provider);
              return (
                <div
                  key={wh.id}
                  className="flex flex-col gap-3 px-5 py-4 transition-colors hover:bg-slate-800/25 sm:flex-row sm:items-start sm:justify-between sm:gap-4"
                >
                  <div className="min-w-0 flex-1 space-y-2">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium text-slate-100">
                        {wh.name}
                      </span>
                      {wh.has_secret && (
                        <ToneBadge tone="emerald">
                          {t("system.webhook.configured")}
                        </ToneBadge>
                      )}
                      <ToneBadge tone={pMeta.tone}>
                        {t(pMeta.labelKey)}
                      </ToneBadge>
                      <button
                        type="button"
                        aria-pressed={wh.enabled}
                        disabled={togglingIds.has(wh.id)}
                        onClick={() => void handleToggleEnabled(wh)}
                        className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition disabled:opacity-50 ${
                          wh.enabled
                            ? "border-emerald-500/35 bg-emerald-500/12 text-emerald-300 hover:bg-emerald-500/20"
                            : "border-slate-700 bg-slate-800/80 text-slate-400 hover:text-slate-200"
                        }`}
                        title={t("system.webhook.toggleTitle")}
                      >
                        <span
                          className={`h-1.5 w-1.5 rounded-full ${
                            wh.enabled ? "bg-emerald-400" : "bg-slate-500"
                          }`}
                        />
                        <span>
                          {wh.enabled
                            ? t("common.enabled")
                            : t("system.webhook.statusDisabled")}
                        </span>
                      </button>
                    </div>

                    <div
                      className="max-w-xl truncate font-mono text-xs text-slate-400"
                      title={wh.url}
                    >
                      {wh.url}
                    </div>

                    <div className="flex flex-wrap gap-1.5">
                      {wh.events.length === 0 ? (
                        <ToneBadge tone="slate">
                          {t("system.webhook.noEvents")}
                        </ToneBadge>
                      ) : (
                        wh.events.map((ev) => (
                          <ToneBadge key={ev} tone="slate">
                            {getEventLabel(ev, t)}
                          </ToneBadge>
                        ))
                      )}
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      disabled={testingIds.has(wh.id)}
                      onClick={() => void handleTest(wh)}
                      className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/35 bg-cyan-500/12 px-2.5 py-1.5 text-xs font-medium text-cyan-300 transition hover:bg-cyan-500/20 disabled:opacity-50"
                    >
                      {testingIds.has(wh.id) ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Send className="h-3.5 w-3.5" />
                      )}
                      <span>{t("system.webhook.testBtn")}</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        setEditing(wh);
                        setModalOpen(true);
                      }}
                      className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-800/80 px-2.5 py-1.5 text-xs text-slate-200 transition hover:bg-slate-700"
                    >
                      <Pencil className="h-3.5 w-3.5" />
                      <span>{t("common.edit")}</span>
                    </button>
                    <button
                      type="button"
                      disabled={deletingIds.has(wh.id)}
                      onClick={() => void handleDelete(wh)}
                      className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 transition hover:bg-rose-500/20 disabled:opacity-50"
                    >
                      {deletingIds.has(wh.id) ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Trash2 className="h-3.5 w-3.5" />
                      )}
                      <span>{t("common.delete")}</span>
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Section B: Built-in Signaling Engine & Multi-hbbr Relay Pool */}
      <SignalingRelaySection refreshTick={relayRefreshTick} />

      {/* Section C: OIDC / OAuth2 Enterprise SSO Providers */}
      <OidcProvidersSection refreshTick={refreshTick} />

      {/* Section D: Backup Export/Import + CLI Cheat Sheet */}
      <BackupAndCliSection onBackupImported={handleBackupImported} />

      <WebhookModal
        open={modalOpen}
        editing={editing}
        onClose={() => {
          setModalOpen(false);
          setEditing(null);
        }}
        onSuccess={loadWebhooks}
      />
    </div>
  );
}
