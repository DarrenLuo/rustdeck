import { useEffect, useState, type FormEvent } from "react";
import { CheckCircle2, Info, Loader2, Save } from "lucide-react";
import { createWebhook, updateWebhook } from "../../api/system";
import type { WebhookConfig, WebhookProvider } from "../../api/types";
import { useI18n } from "../../i18n";
import { Modal } from "../Modal";
import { PasswordInput } from "../PasswordInput";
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
  const { t } = useI18n();
  const { showToast } = useToast();
  const [name, setName] = useState("");
  const [provider, setProvider] = useState<WebhookProvider>("generic");
  const [url, setUrl] = useState("");
  const [clearSecret, setClearSecret] = useState(false);
  const [secret, setSecret] = useState("");
  const [events, setEvents] = useState<string[]>(DEFAULT_WEBHOOK_EVENT_IDS);
  const [enabled, setEnabled] = useState(true);
  const [formError, setFormError] = useState("");
  const [submitting, setSubmitting] = useState(false);

  useEffect(() => {
    if (!open) return;
    setFormError("");
    setClearSecret(false);
    if (editing) {
      setName(editing.name);
      setProvider(editing.provider);
      setUrl(editing.url);
      setSecret("");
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
      setFormError(t("system.webhook.modal.errNameRequired"));
      return;
    }
    if (!/^https?:\/\//i.test(trimmedUrl)) {
      setFormError(t("system.webhook.modal.errUrlProtocol"));
      return;
    }
    if (provider === "telegram" && !trimmedSecret && (!editing?.has_secret || clearSecret)) {
      setFormError(t("system.webhook.modal.errTelegramChatId"));
      return;
    }
    if (events.length === 0) {
      setFormError(t("system.webhook.modal.errEventsRequired"));
      return;
    }

    setFormError("");
    setSubmitting(true);
    try {
      const payload = {
        name: trimmedName,
        provider,
        url: trimmedUrl,
        secret: clearSecret ? undefined : trimmedSecret || undefined,
        clear_secret: clearSecret || undefined,
        events,
        enabled,
      };
      if (editing) {
        await updateWebhook(editing.id, payload);
        showToast(t("system.webhook.modal.updated"), "success");
      } else {
        await createWebhook(payload);
        showToast(t("system.webhook.modal.created"), "success");
      }
      onClose();
      await onSuccess();
    } catch (err) {
      setFormError(
        err instanceof Error ? err.message : t("system.webhook.modal.saveFailed"),
      );
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <Modal
      open={open}
      onClose={() => {
        if (!submitting) onClose();
      }}
      closeOnBackdrop={false}
      title={
        editing
          ? t("system.webhook.modal.titleEdit", { name: editing.name })
          : t("system.webhook.modal.titleCreate")
      }
      subtitle={t("system.webhook.modal.subtitle")}
      size="lg"
      footer={
        <>
          <button
            type="button"
            disabled={submitting}
            onClick={onClose}
            className="rounded-lg border border-slate-700 bg-slate-800 px-3.5 py-2 text-sm text-slate-200 hover:bg-slate-700 disabled:opacity-50"
          >
            {t("common.cancel")}
          </button>
          <button
            type="submit"
            form="webhook-form"
            disabled={submitting}
            className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-4 py-2 text-sm font-medium text-white hover:bg-blue-500 disabled:opacity-50"
          >
            {submitting ? (
              <Loader2 className="h-4 w-4 animate-spin" />
            ) : (
              <Save className="h-4 w-4" />
            )}
            <span>
              {submitting ? t("common.saving") : t("system.webhook.modal.saveBtn")}
            </span>
          </button>
        </>
      }
    >
      <form id="webhook-form" onSubmit={handleSubmit} className="space-y-4">
        {formError && (
          <div
            role="alert"
            className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3 py-2 text-xs text-rose-300"
          >
            {formError}
          </div>
        )}
        <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("system.webhook.modal.nameLabel")}{" "}
              <span className="text-rose-400">*</span>
            </span>
            <input
              type="text"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={t("system.webhook.modal.namePlaceholder")}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            />
          </label>

          <label className="block">
            <span className="mb-1 block text-xs font-medium text-slate-300">
              {t("system.webhook.modal.providerLabel")}
            </span>
            <select
              value={provider}
              onChange={(e) => {
                setProvider(e.target.value as WebhookProvider);
                setClearSecret(false);
              }}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 text-sm text-slate-100 outline-none focus:border-blue-500"
            >
              {WEBHOOK_PROVIDERS.map((p) => (
                <option key={p.value} value={p.value}>
                  {t(p.labelKey)}
                </option>
              ))}
            </select>
          </label>
        </div>

        <div className="flex items-start gap-2 rounded-xl border border-blue-500/25 bg-blue-500/8 px-3 py-2.5 text-xs leading-5 text-blue-200">
          <Info className="mt-0.5 h-4 w-4 shrink-0 text-blue-400" />
          <span>{t(providerMeta.hintKey)}</span>
        </div>

        <label className="block">
          <span className="mb-1 block text-xs font-medium text-slate-300">
            {t("system.webhook.modal.urlLabel")}{" "}
            <span className="text-rose-400">*</span>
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
            {t(providerMeta.secretLabelKey)}
            {providerMeta.secretRequired && !editing?.has_secret && (
              <span className="ml-1 text-rose-400">*</span>
            )}
          </span>
          {provider === "telegram" ? (
            <input
              type="text"
              autoComplete="off"
              disabled={clearSecret}
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              placeholder={editing?.has_secret ? t("system.webhook.preserve") : t(providerMeta.secretPlaceholderKey)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
            />
          ) : (
            <PasswordInput
              autoComplete="new-password"
              disabled={clearSecret}
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              placeholder={editing?.has_secret ? t("system.webhook.preserve") : t(providerMeta.secretPlaceholderKey)}
              className="w-full rounded-lg border border-slate-700 bg-slate-950 py-2 pr-10 pl-3 font-mono text-xs text-slate-100 outline-none focus:border-blue-500"
            />
          )}
        </label>

        {editing?.has_secret && (
          <div
            className={`flex flex-wrap items-center justify-between gap-2 rounded-lg border px-3 py-2 text-xs transition-colors ${
              clearSecret
                ? "border-amber-500/35 bg-amber-500/10 text-amber-200"
                : "border-emerald-500/25 bg-emerald-500/8 text-emerald-300"
            }`}
          >
            <span className="inline-flex items-center gap-1.5 font-medium">
              <CheckCircle2 className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              <span>{t("system.webhook.configured")}</span>
            </span>
            <label className="inline-flex cursor-pointer items-center gap-2 text-slate-200">
              <input
                type="checkbox"
                checked={clearSecret}
                onChange={(e) => setClearSecret(e.target.checked)}
                className="h-3.5 w-3.5 rounded border-slate-600 bg-slate-950 accent-amber-500"
              />
              <span>{t("system.webhook.clear")}</span>
            </label>
          </div>
        )}

        <fieldset>
          <legend className="mb-2 block text-xs font-medium text-slate-300">
            {t("system.webhook.modal.eventsLabel")}{" "}
            <span className="text-rose-400">*</span>
          </legend>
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
                      {t(ev.labelKey)}
                    </div>
                    <div className="text-[11px] text-slate-400">
                      {t(ev.descKey)}
                    </div>
                  </div>
                </label>
              );
            })}
          </div>
        </fieldset>

        <label className="flex items-center gap-2 text-sm text-slate-300">
          <input
            type="checkbox"
            checked={enabled}
            onChange={(e) => setEnabled(e.target.checked)}
            className="h-4 w-4 rounded border-slate-700 bg-slate-950 text-blue-600"
          />
          <span>{t("system.webhook.modal.enableLabel")}</span>
        </label>
      </form>
    </Modal>
  );
}
