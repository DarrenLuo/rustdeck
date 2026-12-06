import type { WebhookProvider } from "../../api/types";
import type { BadgeTone } from "../StatusBadge";

export interface ProviderMeta {
  value: WebhookProvider;
  label: string;
  tone: BadgeTone;
  urlPlaceholder: string;
  secretLabel: string;
  secretPlaceholder: string;
  secretRequired?: boolean;
  hint: string;
}

export const WEBHOOK_PROVIDERS: ProviderMeta[] = [
  {
    value: "generic",
    label: "通用",
    tone: "slate",
    urlPlaceholder: "https://example.com/webhook",
    secretLabel: "签名密钥 Secret (可选)",
    secretPlaceholder: "将作为 X-Webhook-Secret 请求头发送",
    hint: "发送标准 JSON：{ event, title, message, timestamp, data }；填写 Secret 时自动附带 X-Webhook-Secret 请求头。",
  },
  {
    value: "bark",
    label: "Bark",
    tone: "cyan",
    urlPlaceholder: "https://api.day.app/<YOUR_DEVICE_KEY>",
    secretLabel: "自定义请求头 Secret (可选)",
    secretPlaceholder: "可选，附带在 X-Webhook-Secret",
    hint: "填写 Bark 推送地址（例如 https://api.day.app/<KEY> 或自建 Bark 服务地址），服务端将以 JSON POST 推送至 RustDesk 分组。",
  },
  {
    value: "telegram",
    label: "Telegram",
    tone: "blue",
    urlPlaceholder: "https://api.telegram.org/bot<BOT_TOKEN>/sendMessage",
    secretLabel: "Telegram Chat ID",
    secretPlaceholder: "例如 123456789 或群组 -1001234567890",
    secretRequired: true,
    hint: "URL 填写 https://api.telegram.org/bot<TOKEN>/sendMessage，并在下方 Secret 栏填写接收消息的 chat_id。",
  },
  {
    value: "feishu",
    label: "飞书",
    tone: "violet",
    urlPlaceholder: "https://open.feishu.cn/open-apis/bot/v2/hook/xxxxxxxx",
    secretLabel: "请求头 Secret (可选)",
    secretPlaceholder: "可选",
    hint: "在飞书群组添加「自定义机器人」并复制 Webhook URL，服务端以 text 文本格式推送告警。",
  },
  {
    value: "dingtalk",
    label: "钉钉",
    tone: "blue",
    urlPlaceholder: "https://oapi.dingtalk.com/robot/send?access_token=xxxxxxxx",
    secretLabel: "请求头 Secret (可选)",
    secretPlaceholder: "可选",
    hint: "在钉钉群组添加自定义机器人，建议在机器人安全设置中添加关键词「RustDesk」并粘贴完整 Webhook URL。",
  },
  {
    value: "wecom",
    label: "企业微信",
    tone: "emerald",
    urlPlaceholder: "https://qyapi.weixin.qq.com/cgi-bin/webhook/send?key=xxxxxxxx",
    secretLabel: "请求头 Secret (可选)",
    secretPlaceholder: "可选",
    hint: "在企业微信群聊添加群机器人并复制 Webhook URL，服务端以文本消息实时推送。",
  },
];

export function getProviderMeta(provider: string): ProviderMeta {
  return (
    WEBHOOK_PROVIDERS.find((p) => p.value === provider) ?? WEBHOOK_PROVIDERS[0]
  );
}

export interface WebhookEventOption {
  id: string;
  label: string;
  desc: string;
}

export const WEBHOOK_EVENTS: WebhookEventOption[] = [
  {
    id: "conn_incoming",
    label: "远控连入提醒",
    desc: "设备收到新的远程桌面/文件连入时触发",
  },
  {
    id: "login_success",
    label: "账号登录通知",
    desc: "Web 控制台或 RustDesk 客户端登录成功时触发",
  },
  {
    id: "login_rate_limited",
    label: "防爆破限流告警",
    desc: "登录失败次数超限触发 429 限流时告警",
  },
  {
    id: "device_offline",
    label: "重点设备离线",
    desc: "已开启「离线告警关注」的设备心跳超时离线时告警",
  },
  {
    id: "device_online",
    label: "重点设备恢复上线",
    desc: "已告警的关注设备重新上报心跳恢复在线时通知",
  },
];

export const DEFAULT_WEBHOOK_EVENT_IDS = WEBHOOK_EVENTS.map((e) => e.id);

export function getEventLabel(eventId: string): string {
  return WEBHOOK_EVENTS.find((e) => e.id === eventId)?.label ?? eventId;
}
