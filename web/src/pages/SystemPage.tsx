import { useCallback, useEffect, useState } from "react";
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
import {
  getEventLabel,
  getProviderMeta,
} from "../components/system/webhookMeta";
import { WebhookModal } from "../components/system/WebhookModal";
import { useToast } from "../components/ToastProvider";

interface SystemPageProps {
  refreshTick: number;
  onBackupImported: () => Promise<void>;
}

export function SystemPage({
  refreshTick,
  onBackupImported,
}: SystemPageProps) {
  const { showToast } = useToast();
  const confirm = useConfirm();

  const [webhooks, setWebhooks] = useState<WebhookConfig[]>([]);
  const [loading, setLoading] = useState(false);
  const [modalOpen, setModalOpen] = useState(false);
  const [editing, setEditing] = useState<WebhookConfig | null>(null);
  const [testingId, setTestingId] = useState<number | null>(null);
  const [togglingId, setTogglingId] = useState<number | null>(null);

  const loadWebhooks = useCallback(async () => {
    setLoading(true);
    try {
      const data = await listWebhooks();
      setWebhooks(data);
    } catch (err) {
      showToast(err instanceof Error ? err.message : "加载 Webhook 列表失败", "error");
    } finally {
      setLoading(false);
    }
  }, [showToast]);

  useEffect(() => {
    void loadWebhooks();
  }, [loadWebhooks, refreshTick]);

  const handleToggleEnabled = async (wh: WebhookConfig) => {
    setTogglingId(wh.id);
    try {
      await updateWebhook(wh.id, {
        name: wh.name,
        provider: wh.provider,
        url: wh.url,
        secret: wh.secret,
        events: wh.events,
        enabled: !wh.enabled,
      });
      showToast(
        !wh.enabled ? `已启用通知渠道「${wh.name}」` : `已停用通知渠道「${wh.name}」`,
        "success",
      );
      await loadWebhooks();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "更新状态失败", "error");
    } finally {
      setTogglingId(null);
    }
  };

  const handleTest = async (wh: WebhookConfig) => {
    setTestingId(wh.id);
    try {
      const res = await testWebhook(wh.id);
      showToast(
        `测试通知已送达「${wh.name}」(HTTP ${res.status})`,
        "success",
      );
    } catch (err) {
      showToast(err instanceof Error ? err.message : "发送测试通知失败", "error");
    } finally {
      setTestingId(null);
    }
  };

  const handleDelete = async (wh: WebhookConfig) => {
    const ok = await confirm({
      title: "删除 Webhook 通知渠道",
      message: `确定永久删除通知渠道「${wh.name}」？删除后将不再接收实时告警推送。`,
      confirmText: "删除",
      danger: true,
    });
    if (!ok) return;
    try {
      await deleteWebhook(wh.id);
      showToast("Webhook 已删除", "success");
      await loadWebhooks();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "删除失败", "error");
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
                Webhook 实时通知 ({webhooks.length})
              </h2>
              <p className="text-xs text-slate-400">
                支持通用 JSON、Bark、Telegram、飞书、钉钉、企业微信机器人实时告警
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
            <span>新建 Webhook</span>
          </button>
        </div>

        {loading && webhooks.length === 0 ? (
          <div className="px-5 py-10 text-center text-sm text-slate-500">
            加载通知渠道中...
          </div>
        ) : webhooks.length === 0 ? (
          <div className="px-5 py-10 text-center text-sm text-slate-500">
            尚未配置任何 Webhook 通知渠道，点击右上角「新建 Webhook」即可开启实时安全提醒
          </div>
        ) : (
          <div className="divide-y divide-slate-800/70">
            {webhooks.map((wh) => {
              const pMeta = getProviderMeta(wh.provider);
              return (
                <div
                  key={wh.id}
                  className="flex flex-wrap items-start justify-between gap-4 px-5 py-4 transition hover:bg-slate-800/25"
                >
                  <div className="min-w-0 flex-1 space-y-2">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="font-medium text-slate-100">
                        {wh.name}
                      </span>
                      <ToneBadge tone={pMeta.tone}>{pMeta.label}</ToneBadge>
                      <button
                        type="button"
                        disabled={togglingId === wh.id}
                        onClick={() => void handleToggleEnabled(wh)}
                        className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-0.5 text-[11px] font-medium transition disabled:opacity-50 ${
                          wh.enabled
                            ? "border-emerald-500/35 bg-emerald-500/12 text-emerald-300 hover:bg-emerald-500/20"
                            : "border-slate-700 bg-slate-800/80 text-slate-400 hover:text-slate-200"
                        }`}
                        title="点击切换启用/停用"
                      >
                        <span
                          className={`h-1.5 w-1.5 rounded-full ${
                            wh.enabled ? "bg-emerald-400" : "bg-slate-500"
                          }`}
                        />
                        <span>{wh.enabled ? "已启用" : "已停用"}</span>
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
                        <ToneBadge tone="slate">未订阅事件</ToneBadge>
                      ) : (
                        wh.events.map((ev) => (
                          <ToneBadge key={ev} tone="slate">
                            {getEventLabel(ev)}
                          </ToneBadge>
                        ))
                      )}
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center gap-1.5">
                    <button
                      type="button"
                      disabled={testingId === wh.id}
                      onClick={() => void handleTest(wh)}
                      className="inline-flex items-center gap-1 rounded-lg border border-cyan-500/35 bg-cyan-500/12 px-2.5 py-1.5 text-xs font-medium text-cyan-300 transition hover:bg-cyan-500/20 disabled:opacity-50"
                    >
                      {testingId === wh.id ? (
                        <Loader2 className="h-3.5 w-3.5 animate-spin" />
                      ) : (
                        <Send className="h-3.5 w-3.5" />
                      )}
                      <span>发送测试</span>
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
                      <span>编辑</span>
                    </button>
                    <button
                      type="button"
                      onClick={() => void handleDelete(wh)}
                      className="inline-flex items-center gap-1 rounded-lg border border-rose-500/30 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 transition hover:bg-rose-500/20"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      <span>删除</span>
                    </button>
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* Section B: Backup Export/Import + CLI Cheat Sheet */}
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
