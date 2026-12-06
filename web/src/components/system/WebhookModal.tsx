import { useEffect, useState, type FormEvent } from "react";
import { Info, Save } from "lucide-react";
import { createWebhook, updateWebhook } from "../../api/system";
import type { WebhookConfig, WebhookProvider } from "../../api/types";
import { Modal } from "../Modal";
import { useToast } from "../ToastProvider";
import {
  DEFAULT_WEBHOOK_EVENT_IDS,
  getProviderMeta,
  WEBHOOK_EVENTS,
  WEBHOOK_PROVIDERS,
} from "./webhookMeta";

interface WebhookModalProps {
  open: boolean;
  editing: WebhookConfig | null;
  onClose: () => void;
  onSuccess: () => Promise<void>;
}

export function WebhookModal({
  open,
  editing,
  onClose,
  onSuccess,
}: WebhookModalProps) {
  const { showToast } = useToast();
  const [name, setName] = useState("");
  const [provider, setProvider] = useState<WebhookProvider>("generic");
  const [url, setUrl] = useState("");
  const [secret, setSecret] = useState("");
  const [events, setEvents] = useState<string[]>(DEFAULT_WEBHOOK_EVENT_IDS);
  const [enabled, setEnabled] = useState(true);
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    if (editing) {
      setName(editing.name);
      setProvider(editing.provider);
      setUrl(editing.url);
      setSecret(editing.secret || "");
      setEvents(editing.events.length > 0 ? editing.events : []);
      setEnabled(editing.enabled);
    } else {
      setName("");
      setProvider("generic");
      setUrl("");
      setSecret("");
      setEvents(DEFAULT_WEBHOOK_EVENT_IDS);
      setEnabled(true);
    }
  }, [open, editing]);

  const providerMeta = getProviderMeta(provider);

  const toggleEvent = (eventId: string) => {
    setEvents((prev) =>
      prev.includes(eventId)
        ? prev.filter((id) => id !== eventId)
        : [...prev, eventId],
    );
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    const trimmedName = name.trim();
    const trimmedUrl = url.trim();
    const trimmedSecret = secret.trim();

    if (!trimmedName) {
      showToast("请输入 Webhook 名称", "warning");
      return;
    }
    if (!/^https?:\/\//i.test(trimmedUrl)) {
      showToast("推送 URL 必须以 http:// 或 https:// 开头", "warning");
      return;
    }
    if (provider === "telegram" && !trimmedSecret) {
      showToast("Telegram 推送需要填写接收目标的 Chat ID", "warning");
      return;
    }
    if (events.length === 0) {
      showToast("请至少选择一个触发事件", "warning");
      return;
    }

    setSubmitting(true);
    try {
      const payload = {
        name: trimmedName,
        provider,
        url: trimmedUrl,
        secret: trimmedSecret,
        events,
        enabled,
      };
      if (editing) {
        await updateWebhook(editing.id, payload);
        showToast("Webhook 配置已更新", "success");
      } else {
        await createWebhook(payload);
        showToast("Webhook 通知渠道已创建", "success");
      }
      onClose();
      await onSuccess();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "保存失败", "error");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={onClose}
      title={editing ? `编辑 Webhook · ${editing.name}` : "新建 Webhook 通知渠道"}
      subtitle="配置安全告警、远控连入与重点设备上下线实时推送"
      size="lg"
      footer={
        <>
          <button
            type="button"
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700"
          >
            取消
          </button>
          <button
            type="submit"
            form="webhook-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            <Save className="h-4 w-4" />
            <span>{submitting ? "保存中..." : "保存配置"}</span>
          </button>
        </>
      }
    >
      <form id="webhook-form" onSubmit={handleSubmit} className="space-y-4">
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              渠道名称 <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder="例如 运维告警群 / 我的 Bark"
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>

          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              推送平台
            </span>
            <select
              value={provider}
              onChange={(e) => setProvider(e.target.value as WebhookProvider)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            >
              {WEBHOOK_PROVIDERS.map((p) => (
                <option key={p.value} value={p.value}>
                  {p.label}
                </option>
              ))}
            </select>
          </label>
        </div>

        <div className="flex items-start gap-2 rounded-xl border border-blue-500/25 bg-blue-500/8 px-3 py-2.5 text-xs leading-5 text-blue-200">
          <Info className="mt-0.5 h-4 w-4 shrink-0 text-blue-400" />
          <span>{providerMeta.hint}</span>
        </div>

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            Webhook URL <span className="text-rose-400">*</span>
          </span>
          <input
            type="url"
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            placeholder={providerMeta.urlPlaceholder}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
          />
        </label>

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {providerMeta.secretLabel}
            {providerMeta.secretRequired && (
              <span className="ml-1 text-rose-400">*</span>
            )}
          </span>
          <input
            type="text"
            value={secret}
            onChange={(e) => setSecret(e.target.value)}
            placeholder={providerMeta.secretPlaceholder}
            className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
          />
        </label>

        <div>
          <span className="mb-2 block text-xs font-medium text-slate-300">
            订阅事件 <span className="text-rose-400">*</span>
          </span>
          <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
            {WEBHOOK_EVENTS.map((ev) => {
              const checked = events.includes(ev.id);
              return (
                <label
                  key={ev.id}
                  className={`flex cursor-pointer items-start gap-2.5 rounded-xl border px-3 py-2.5 transition ${
                    checked
                      ? "border-blue-500/40 bg-blue-500/10"
                      : "border-slate-800 bg-slate-950/60 hover:border-slate-700"
                  }`}
                >
                  <input
                    type="checkbox"
                    checked={checked}
                    onChange={() => toggleEvent(ev.id)}
                    className="mt-0.5 h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
                  />
                  <div className="min-w-0">
                    <div className="text-xs font-medium text-slate-100">
                      {ev.label}
                    </div>
                    <div className="text-[11px] text-slate-400">{ev.desc}</div>
                  </div>
                </label>
              );
            })}
          </div>
        </div>

        <label className="flex items-center gap-2 text-sm text-slate-300">
          <input
            type="checkbox"
            checked={enabled}
            onChange={(e) => setEnabled(e.target.checked)}
            className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
          />
          <span>启用此通知渠道</span>
        </label>
      </form>
    </Modal>
  );
}
