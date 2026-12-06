import type { WebhookProvider } from "../../api/types";
import { translate, type TranslationKey } from "../../i18n";
import type { BadgeTone } from "../StatusBadge";

export interface ProviderMeta {
  value: WebhookProvider;
  labelKey: TranslationKey;
  tone: BadgeTone;
  urlPlaceholder: string;
  secretLabelKey: TranslationKey;
  secretPlaceholderKey: TranslationKey;
  secretRequired?: boolean;
  hintKey: TranslationKey;
}

export const WEBHOOK_PROVIDERS: ProviderMeta[] = [
  {
    value: "generic",
    labelKey: "system.webhook.provider.generic.label",
    tone: "slate",
    urlPlaceholder: "https://example.com/webhook",
    secretLabelKey: "system.webhook.provider.generic.secretLabel",
    secretPlaceholderKey: "system.webhook.provider.generic.secretPlaceholder",
    hintKey: "system.webhook.provider.generic.hint",
  },
  {
    value: "bark",
    labelKey: "system.webhook.provider.bark.label",
    tone: "cyan",
    urlPlaceholder: "https://api.day.app/<YOUR_DEVICE_KEY>",
    secretLabelKey: "system.webhook.provider.bark.secretLabel",
    secretPlaceholderKey: "system.webhook.provider.bark.secretPlaceholder",
    hintKey: "system.webhook.provider.bark.hint",
  },
  {
    value: "telegram",
    labelKey: "system.webhook.provider.telegram.label",
    tone: "blue",
    urlPlaceholder: "https://api.telegram.org/bot<BOT_TOKEN>/sendMessage",
    secretLabelKey: "system.webhook.provider.telegram.secretLabel",
    secretPlaceholderKey: "system.webhook.provider.telegram.secretPlaceholder",
    secretRequired: true,
    hintKey: "system.webhook.provider.telegram.hint",
  },
  {
    value: "feishu",
    labelKey: "system.webhook.provider.feishu.label",
    tone: "violet",
    urlPlaceholder: "https://open.feishu.cn/open-apis/bot/v2/hook/xxxxxxxx",
    secretLabelKey: "system.webhook.provider.feishu.secretLabel",
    secretPlaceholderKey: "system.webhook.provider.feishu.secretPlaceholder",
    hintKey: "system.webhook.provider.feishu.hint",
  },
  {
    value: "dingtalk",
    labelKey: "system.webhook.provider.dingtalk.label",
    tone: "blue",
    urlPlaceholder: "https://oapi.dingtalk.com/robot/send?access_token=xxxxxxxx",
    secretLabelKey: "system.webhook.provider.dingtalk.secretLabel",
    secretPlaceholderKey: "system.webhook.provider.dingtalk.secretPlaceholder",
    hintKey: "system.webhook.provider.dingtalk.hint",
  },
  {
    value: "wecom",
    labelKey: "system.webhook.provider.wecom.label",
    tone: "emerald",
    urlPlaceholder: "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=xxxxxxxx",
    secretLabelKey: "system.webhook.provider.wecom.secretLabel",
    secretPlaceholderKey: "system.webhook.provider.wecom.secretPlaceholder",
    hintKey: "system.webhook.provider.wecom.hint",
  },
];

export function getProviderMeta(provider: string): ProviderMeta {
  return (
    WEBHOOK_PROVIDERS.find((p) => p.value === provider) ?? WEBHOOK_PROVIDERS[0]
  );
}

export interface WebhookEventOption {
  id: string;
  labelKey: TranslationKey;
  descKey: TranslationKey;
}

export const WEBHOOK_EVENTS: WebhookEventOption[] = [
  {
    id: "conn_incoming",
    labelKey: "system.webhook.event.conn_incoming.label",
    descKey: "system.webhook.event.conn_incoming.desc",
  },
  {
    id: "login_success",
    labelKey: "system.webhook.event.login_success.label",
    descKey: "system.webhook.event.login_success.desc",
  },
  {
    id: "login_rate_limited",
    labelKey: "system.webhook.event.login_rate_limited.label",
    descKey: "system.webhook.event.login_rate_limited.desc",
  },
  {
    id: "device_offline",
    labelKey: "system.webhook.event.device_offline.label",
    descKey: "system.webhook.event.device_offline.desc",
  },
  {
    id: "device_online",
    labelKey: "system.webhook.event.device_online.label",
    descKey: "system.webhook.event.device_online.desc",
  },
];

export const DEFAULT_WEBHOOK_EVENT_IDS = WEBHOOK_EVENTS.map((e) => e.id);

export function getEventLabel(
  eventId: string,
  t: (key: TranslationKey) => string = translate,
): string {
  const ev = WEBHOOK_EVENTS.find((e) => e.id === eventId);
  return ev ? t(ev.labelKey) : eventId;
}
