import { translate, type TranslationKey, type TranslationParams } from "../i18n";

export type StrategyTranslator = (
  key: TranslationKey,
  params?: TranslationParams,
) => string;

export interface StrategyPermissionField {
  key: string;
  labelKey: TranslationKey;
}

export interface StrategySelectOption {
  value: string;
  labelKey: TranslationKey;
}

export interface StrategySelectField {
  key: string;
  labelKey: TranslationKey;
  options: StrategySelectOption[];
}

export interface StrategyTextField {
  key: string;
  labelKey: TranslationKey;
  placeholderKey: TranslationKey;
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

/** 14 official permission switches (tri-state: "" = client default, "Y" = allow, "N" = deny) */
export const STRATEGY_PERMISSION_FIELDS: StrategyPermissionField[] = [
  { key: "enable-clipboard", labelKey: "strategies.opt.enableClipboard" },
  { key: "enable-file-transfer", labelKey: "strategies.opt.enableFileTransfer" },
  { key: "enable-audio", labelKey: "strategies.opt.enableAudio" },
  { key: "enable-keyboard", labelKey: "strategies.opt.enableKeyboard" },
  { key: "enable-terminal", labelKey: "strategies.opt.enableTerminal" },
  { key: "enable-tunnel", labelKey: "strategies.opt.enableTunnel" },
  { key: "enable-remote-restart", labelKey: "strategies.opt.enableRemoteRestart" },
  { key: "enable-remote-printer", labelKey: "strategies.opt.enableRemotePrinter" },
  { key: "enable-record-session", labelKey: "strategies.opt.enableRecordSession" },
  { key: "enable-block-input", labelKey: "strategies.opt.enableBlockInput" },
  { key: "enable-privacy-mode", labelKey: "strategies.opt.enablePrivacyMode" },
  { key: "enable-camera", labelKey: "strategies.opt.enableCamera" },
  {
    key: "allow-remote-config-modification",
    labelKey: "strategies.opt.allowRemoteConfigModification",
  },
  { key: "allow-drm-capture", labelKey: "strategies.opt.allowDrmCapture" },
];

/** 6 official access & authentication select controls */
export const STRATEGY_ACCESS_SELECTS: StrategySelectField[] = [
  {
    key: "access-mode",
    labelKey: "strategies.opt.accessMode",
    options: [
      { value: "", labelKey: "strategies.choice.clientDefault" },
      { value: "full", labelKey: "strategies.choice.accessFull" },
      { value: "view", labelKey: "strategies.choice.accessView" },
    ],
  },
  {
    key: "approve-mode",
    labelKey: "strategies.opt.approveMode",
    options: [
      { value: "", labelKey: "strategies.choice.clientDefault" },
      { value: "password", labelKey: "strategies.choice.approvePassword" },
      { value: "click", labelKey: "strategies.choice.approveClick" },
    ],
  },
  {
    key: "verification-method",
    labelKey: "strategies.opt.verificationMethod",
    options: [
      { value: "", labelKey: "strategies.choice.clientDefault" },
      { value: "use-both-passwords", labelKey: "strategies.choice.verifyBoth" },
      { value: "use-temporary-password", labelKey: "strategies.choice.verifyTemp" },
      {
        value: "use-permanent-password",
        labelKey: "strategies.choice.verifyPermanent",
      },
    ],
  },
  {
    key: "temporary-password-length",
    labelKey: "strategies.opt.tempPasswordLength",
    options: [
      { value: "", labelKey: "strategies.choice.clientDefault" },
      { value: "6", labelKey: "strategies.choice.digits6" },
      { value: "8", labelKey: "strategies.choice.digits8" },
      { value: "10", labelKey: "strategies.choice.digits10" },
    ],
  },
  {
    key: "allow-auto-disconnect",
    labelKey: "strategies.opt.allowAutoDisconnect",
    options: [
      { value: "", labelKey: "strategies.choice.clientDefault" },
      { value: "Y", labelKey: "strategies.choice.toggleOn" },
      { value: "N", labelKey: "strategies.choice.toggleOff" },
    ],
  },
  {
    key: "allow-remove-wallpaper",
    labelKey: "strategies.opt.allowRemoveWallpaper",
    options: [
      { value: "", labelKey: "strategies.choice.clientDefault" },
      { value: "Y", labelKey: "strategies.choice.allowYes" },
      { value: "N", labelKey: "strategies.choice.allowNo" },
    ],
  },
];

/** 2 numeric fields + 3 IP/ID list keys (completes all 25 official RustDesk strategy keys) */
export const STRATEGY_TIMEOUT_FIELD: StrategyTextField = {
  key: "auto-disconnect-timeout",
  labelKey: "strategies.opt.autoDisconnectTimeout",
  placeholderKey: "strategies.opt.autoDisconnectTimeoutPlaceholder",
  kind: "number",
};

export const STRATEGY_IDLE_HEARTBEAT_FIELD: StrategyTextField = {
  key: "api-idle-heartbeat-interval-seconds",
  labelKey: "strategies.opt.idleHeartbeatInterval",
  placeholderKey: "strategies.opt.idleHeartbeatIntervalPlaceholder",
  kind: "number",
};

export const STRATEGY_WHITELIST_FIELDS: StrategyTextField[] = [
  {
    key: "whitelist",
    labelKey: "strategies.opt.whitelist",
    placeholderKey: "strategies.opt.whitelistPlaceholder",
    kind: "csv",
  },
  {
    key: "ip-blacklist",
    labelKey: "strategies.opt.ipBlacklist",
    placeholderKey: "strategies.opt.ipBlacklistPlaceholder",
    kind: "csv",
  },
  {
    key: "id-whitelist",
    labelKey: "strategies.opt.idWhitelist",
    placeholderKey: "strategies.opt.idWhitelistPlaceholder",
    kind: "csv",
  },
];

export function describeStrategyOptions(
  configOptions?: Record<string, string> | null,
  t: StrategyTranslator = translate,
): StrategyRuleDescription[] {
  const opts = configOptions && typeof configOptions === "object" ? configOptions : {};
  const items: StrategyRuleDescription[] = [];
  const seen = new Set<string>();

  for (const field of STRATEGY_PERMISSION_FIELDS) {
    const val = String(opts[field.key] ?? "").trim();
    if (!val) continue;
    seen.add(field.key);
    const label = t(field.labelKey);
    if (val === "Y") {
      items.push({
        key: field.key,
        label,
        value: val,
        text: t("strategies.rule.allow", { label }),
        tone: "emerald",
      });
    } else if (val === "N") {
      items.push({
        key: field.key,
        label,
        value: val,
        text: t("strategies.rule.deny", { label }),
        tone: "rose",
      });
    } else {
      items.push({
        key: field.key,
        label,
        value: val,
        text: `${label}: ${val}`,
        tone: "slate",
      });
    }
  }

  for (const sel of STRATEGY_ACCESS_SELECTS) {
    const val = String(opts[sel.key] ?? "").trim();
    if (!val) continue;
    seen.add(sel.key);
    const label = t(sel.labelKey);
    const matched = sel.options.find((o) => o.value === val);
    const displayVal = matched ? t(matched.labelKey) : val;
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
      label,
      value: val,
      text: `${label}: ${displayVal}`,
      tone,
    });
  }

  const timeoutVal = String(opts[STRATEGY_TIMEOUT_FIELD.key] ?? "").trim();
  if (timeoutVal) {
    seen.add(STRATEGY_TIMEOUT_FIELD.key);
    items.push({
      key: STRATEGY_TIMEOUT_FIELD.key,
      label: t("strategies.rule.timeoutLabel"),
      value: timeoutVal,
      text: t("strategies.rule.timeoutText", { minutes: timeoutVal }),
      tone: "amber",
    });
  }

  const idleHeartbeatVal = String(
    opts[STRATEGY_IDLE_HEARTBEAT_FIELD.key] ?? "",
  ).trim();
  if (idleHeartbeatVal) {
    seen.add(STRATEGY_IDLE_HEARTBEAT_FIELD.key);
    items.push({
      key: STRATEGY_IDLE_HEARTBEAT_FIELD.key,
      label: t("strategies.rule.idleHeartbeatLabel"),
      value: idleHeartbeatVal,
      text: t("strategies.rule.idleHeartbeatText", { seconds: idleHeartbeatVal }),
      tone: "blue",
    });
  }

  const ipWl = String(opts["whitelist"] ?? "").trim();
  if (ipWl) {
    seen.add("whitelist");
    const count = ipWl.split(",").map((s) => s.trim()).filter(Boolean).length;
    items.push({
      key: "whitelist",
      label: t("strategies.rule.ipWhitelistLabel"),
      value: ipWl,
      text: t("strategies.rule.ipWhitelistText", { count }),
      tone: "violet",
    });
  }

  const ipBl = String(opts["ip-blacklist"] ?? "").trim();
  if (ipBl) {
    seen.add("ip-blacklist");
    const count = ipBl.split(",").map((s) => s.trim()).filter(Boolean).length;
    items.push({
      key: "ip-blacklist",
      label: t("strategies.rule.ipBlacklistLabel"),
      value: ipBl,
      text: t("strategies.rule.ipBlacklistText", { count }),
      tone: "rose",
    });
  }

  const idWl = String(opts["id-whitelist"] ?? "").trim();
  if (idWl) {
    seen.add("id-whitelist");
    const count = idWl.split(",").map((s) => s.trim()).filter(Boolean).length;
    items.push({
      key: "id-whitelist",
      label: t("strategies.rule.idWhitelistLabel"),
      value: idWl,
      text: t("strategies.rule.idWhitelistText", { count }),
      tone: "violet",
    });
  }

  for (const [k, rawV] of Object.entries(opts).sort(([a], [b]) => a.localeCompare(b))) {
    if (seen.has(k)) continue;
    const v = String(rawV ?? "").trim();
    if (!v) continue;
    items.push({ key: k, label: k, value: v, text: `${k}=${v}`, tone: "slate" });
  }

  return items;
}
