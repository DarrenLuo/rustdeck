export interface StrategyPermissionField {
  key: string;
  label: string;
}

export interface StrategySelectOption {
  value: string;
  label: string;
}

export interface StrategySelectField {
  key: string;
  label: string;
  options: StrategySelectOption[];
}

export interface StrategyTextField {
  key: string;
  label: string;
  placeholder: string;
  kind: "number" | "csv";
}

export type RuleTone = "emerald" | "rose" | "amber" | "blue" | "violet" | "slate";

export interface StrategyRuleDescription {
  key: string;
  label: string;
  value: string;
  text: string;
  tone: RuleTone;
}

/** 13 official permission switches (tri-state: "" = client default, "Y" = allow, "N" = deny) */
export const STRATEGY_PERMISSION_FIELDS: StrategyPermissionField[] = [
  { key: "enable-clipboard", label: "剪贴板" },
  { key: "enable-file-transfer", label: "文件传输" },
  { key: "enable-audio", label: "音频传输" },
  { key: "enable-keyboard", label: "键鼠控制" },
  { key: "enable-terminal", label: "远程终端" },
  { key: "enable-tunnel", label: "TCP 隧道" },
  { key: "enable-remote-restart", label: "远程重启" },
  { key: "enable-remote-printer", label: "远程打印" },
  { key: "enable-record-session", label: "会话录屏" },
  { key: "enable-block-input", label: "阻止对方输入" },
  { key: "enable-privacy-mode", label: "隐私模式" },
  { key: "enable-camera", label: "摄像头" },
  { key: "allow-remote-config-modification", label: "远程改配置" },
];

/** 6 official access & authentication select controls */
export const STRATEGY_ACCESS_SELECTS: StrategySelectField[] = [
  {
    key: "access-mode",
    label: "访问模式",
    options: [
      { value: "", label: "沿用客户端默认" },
      { value: "full", label: "完全访问 (full)" },
      { value: "view", label: "仅查看 (view)" },
    ],
  },
  {
    key: "approve-mode",
    label: "连接审批方式",
    options: [
      { value: "", label: "沿用客户端默认" },
      { value: "password", label: "仅密码验证 (password)" },
      { value: "click", label: "仅点击接受 (click)" },
    ],
  },
  {
    key: "verification-method",
    label: "密码认证方式",
    options: [
      { value: "", label: "沿用客户端默认" },
      { value: "use-both-passwords", label: "临时 + 固定密码" },
      { value: "use-temporary-password", label: "仅临时密码" },
      { value: "use-permanent-password", label: "仅固定密码" },
    ],
  },
  {
    key: "temporary-password-length",
    label: "临时密码长度",
    options: [
      { value: "", label: "沿用客户端默认" },
      { value: "6", label: "6 位" },
      { value: "8", label: "8 位" },
      { value: "10", label: "10 位" },
    ],
  },
  {
    key: "allow-auto-disconnect",
    label: "空闲自动断开",
    options: [
      { value: "", label: "沿用客户端默认" },
      { value: "Y", label: "开启 (Y)" },
      { value: "N", label: "关闭 (N)" },
    ],
  },
  {
    key: "allow-remove-wallpaper",
    label: "连接时移除壁纸",
    options: [
      { value: "", label: "沿用客户端默认" },
      { value: "Y", label: "允许 (Y)" },
      { value: "N", label: "禁止 (N)" },
    ],
  },
];

/** 1 timeout + 2 whitelist keys (completes all 22 official RustDesk strategy keys) */
export const STRATEGY_TIMEOUT_FIELD: StrategyTextField = {
  key: "auto-disconnect-timeout",
  label: "空闲自动断开超时（分钟）",
  placeholder: "留空沿用默认，例如 15",
  kind: "number",
};

export const STRATEGY_WHITELIST_FIELDS: StrategyTextField[] = [
  {
    key: "whitelist",
    label: "IP 白名单 (whitelist)",
    placeholder: "例如 192.168.1.0/24, 10.0.0.5",
    kind: "csv",
  },
  {
    key: "id-whitelist",
    label: "允许连接的 ID 白名单 (id-whitelist)",
    placeholder: "例如 123456789, 987654321",
    kind: "csv",
  },
];

export function describeStrategyOptions(
  configOptions?: Record<string, string> | null,
): StrategyRuleDescription[] {
  const opts = configOptions && typeof configOptions === "object" ? configOptions : {};
  const items: StrategyRuleDescription[] = [];
  const seen = new Set<string>();

  for (const field of STRATEGY_PERMISSION_FIELDS) {
    const val = String(opts[field.key] ?? "").trim();
    if (!val) continue;
    seen.add(field.key);
    if (val === "Y") {
      items.push({
        key: field.key,
        label: field.label,
        value: val,
        text: `允许 ${field.label}`,
        tone: "emerald",
      });
    } else if (val === "N") {
      items.push({
        key: field.key,
        label: field.label,
        value: val,
        text: `禁止 ${field.label}`,
        tone: "rose",
      });
    } else {
      items.push({
        key: field.key,
        label: field.label,
        value: val,
        text: `${field.label}: ${val}`,
        tone: "slate",
      });
    }
  }

  for (const sel of STRATEGY_ACCESS_SELECTS) {
    const val = String(opts[sel.key] ?? "").trim();
    if (!val) continue;
    seen.add(sel.key);
    const matched = sel.options.find((o) => o.value === val);
    const displayVal = matched ? matched.label : val;
    const tone: RuleTone =
      sel.key === "access-mode" && val === "view"
        ? "amber"
        : val === "N"
          ? "rose"
          : val === "Y"
            ? "emerald"
            : "blue";
    items.push({
      key: sel.key,
      label: sel.label,
      value: val,
      text: `${sel.label}: ${displayVal}`,
      tone,
    });
  }

  const timeoutVal = String(opts[STRATEGY_TIMEOUT_FIELD.key] ?? "").trim();
  if (timeoutVal) {
    seen.add(STRATEGY_TIMEOUT_FIELD.key);
    items.push({
      key: STRATEGY_TIMEOUT_FIELD.key,
      label: "空闲断开超时",
      value: timeoutVal,
      text: `空闲断开: ${timeoutVal} 分钟`,
      tone: "amber",
    });
  }

  const ipWl = String(opts["whitelist"] ?? "").trim();
  if (ipWl) {
    seen.add("whitelist");
    const count = ipWl.split(",").map((s) => s.trim()).filter(Boolean).length;
    items.push({
      key: "whitelist",
      label: "IP 白名单",
      value: ipWl,
      text: `IP 白名单 (${count})`,
      tone: "violet",
    });
  }

  const idWl = String(opts["id-whitelist"] ?? "").trim();
  if (idWl) {
    seen.add("id-whitelist");
    const count = idWl.split(",").map((s) => s.trim()).filter(Boolean).length;
    items.push({
      key: "id-whitelist",
      label: "ID 白名单",
      value: idWl,
      text: `ID 白名单 (${count})`,
      tone: "violet",
    });
  }

  for (const [k, rawV] of Object.entries(opts)) {
    if (seen.has(k)) continue;
    const v = String(rawV ?? "").trim();
    if (!v) continue;
    items.push({ key: k, label: k, value: v, text: `${k}=${v}`, tone: "slate" });
  }

  return items;
}
