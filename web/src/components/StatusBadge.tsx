import type { ReactNode } from "react";
import {
  Apple,
  Laptop,
  Monitor,
  ShieldCheck,
  ShieldOff,
  Smartphone,
  Terminal,
} from "lucide-react";
import { useI18n } from "../i18n";
import { normalizePlatformLabel } from "../utils/format";

export type BadgeTone =
  | "emerald"
  | "rose"
  | "amber"
  | "blue"
  | "cyan"
  | "violet"
  | "slate";

const TONE_CLASSES: Record<BadgeTone, string> = {
  emerald: "border-emerald-500/30 bg-emerald-500/12 text-emerald-300",
  rose: "border-rose-500/30 bg-rose-500/12 text-rose-300",
  amber: "border-amber-500/30 bg-amber-500/12 text-amber-300",
  blue: "border-blue-500/30 bg-blue-500/12 text-blue-300",
  cyan: "border-cyan-500/30 bg-cyan-500/12 text-cyan-300",
  violet: "border-violet-500/30 bg-violet-500/12 text-violet-300",
  slate: "border-slate-700 bg-slate-800/80 text-slate-300",
};

export function ToneBadge({
  tone = "slate",
  className = "",
  title,
  children,
}: {
  tone?: BadgeTone;
  className?: string;
  title?: string;
  children: ReactNode;
}) {
  return (
    <span
      title={title}
      className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-xs font-medium whitespace-nowrap ${TONE_CLASSES[tone]} ${className}`}
    >
      {children}
    </span>
  );
}

export function OnlineDot({
  online,
  showLabel = false,
}: {
  online: boolean;
  showLabel?: boolean;
}) {
  const { t } = useI18n();
  return (
    <span className="inline-flex items-center gap-1.5 text-xs font-medium whitespace-nowrap">
      <span
        className={`h-2 w-2 rounded-full ${
          online
            ? "animate-online-dot bg-emerald-400"
            : "bg-slate-600"
        }`}
      />
      {showLabel && (
        <span className={online ? "text-emerald-300" : "text-slate-400"}>
          {online ? t("common.online") : t("common.offline")}
        </span>
      )}
    </span>
  );
}

export function PlatformBadge({
  platform,
  os,
}: {
  platform?: string;
  os?: string;
}) {
  const { t } = useI18n();
  const label = normalizePlatformLabel(platform, os);
  if (!label) {
    return (
      <ToneBadge tone="slate">
        <Laptop className="h-3 w-3" />
        <span>{t("common.unknownOs")}</span>
      </ToneBadge>
    );
  }
  if (label === "Windows") {
    return (
      <ToneBadge tone="blue" title={os || label}>
        <Monitor className="h-3 w-3" />
        <span>Windows</span>
      </ToneBadge>
    );
  }
  if (label === "Mac OS") {
    return (
      <ToneBadge tone="slate" title={os || label}>
        <Apple className="h-3 w-3" />
        <span>Mac OS</span>
      </ToneBadge>
    );
  }
  if (label === "Android") {
    return (
      <ToneBadge tone="emerald" title={os || label}>
        <Smartphone className="h-3 w-3" />
        <span>Android</span>
      </ToneBadge>
    );
  }
  return (
    <ToneBadge tone="amber" title={os || label}>
      <Terminal className="h-3 w-3" />
      <span>Linux</span>
    </ToneBadge>
  );
}

export function TwoFaBadge({ enabled }: { enabled?: boolean }) {
  const { t } = useI18n();
  if (enabled) {
    return (
      <ToneBadge tone="emerald">
        <ShieldCheck className="h-3 w-3" />
        <span>{t("badge.twoFaEnabled")}</span>
      </ToneBadge>
    );
  }
  return (
    <ToneBadge tone="slate">
      <ShieldOff className="h-3 w-3" />
      <span>{t("badge.twoFaDisabled")}</span>
    </ToneBadge>
  );
}

export function AuditTypeBadge({ type }: { type: string }) {
  const { t } = useI18n();
  const normalized = (type || "").toLowerCase();
  if (normalized === "login") return <ToneBadge tone="blue">{t("badge.auditLogin")}</ToneBadge>;
  if (normalized === "conn") return <ToneBadge tone="cyan">{t("badge.auditConn")}</ToneBadge>;
  if (normalized === "file") return <ToneBadge tone="violet">{t("badge.auditFile")}</ToneBadge>;
  if (normalized === "alarm") return <ToneBadge tone="rose">{t("badge.auditAlarm")}</ToneBadge>;
  if (normalized === "relay_node") return <ToneBadge tone="amber">{t("badge.auditRelayNode")}</ToneBadge>;
  if (normalized === "relay_stream") return <ToneBadge tone="emerald">{t("badge.auditRelayStream")}</ToneBadge>;
  return <ToneBadge tone="slate">{type || t("common.unknown")}</ToneBadge>;
}

export function ShareRuleBadge({ rule }: { rule: number }) {
  const { t } = useI18n();
  if (rule >= 3) return <ToneBadge tone="violet">{t("badge.shareFull")}</ToneBadge>;
  if (rule === 2) return <ToneBadge tone="blue">{t("badge.shareReadWrite")}</ToneBadge>;
  return <ToneBadge tone="slate">{t("badge.shareReadOnly")}</ToneBadge>;
}
