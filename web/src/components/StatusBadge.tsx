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
  emerald: "border-emerald-500/28 bg-emerald-500/10 text-emerald-300",
  rose: "border-rose-500/28 bg-rose-500/10 text-rose-300",
  amber: "border-amber-500/28 bg-amber-500/10 text-amber-300",
  blue: "border-[var(--brand-border)] bg-[var(--brand-soft)] text-[var(--brand-ink)]",
  cyan: "border-cyan-500/28 bg-cyan-500/10 text-cyan-300",
  violet: "border-violet-500/28 bg-violet-500/10 text-violet-300",
  slate: "border-[var(--border-subtle)] bg-[var(--surface-2)] text-slate-300",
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
      className={`inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-[13px] font-medium whitespace-nowrap ${TONE_CLASSES[tone]} ${className}`}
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
    <span className="inline-flex items-center gap-1.5 text-[13px] font-medium whitespace-nowrap">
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
      <span className="inline-flex items-center gap-1.5 text-[13px] font-medium text-slate-400 whitespace-nowrap">
        <Laptop className="h-3.5 w-3.5 text-slate-500" aria-hidden="true" />
        <span>{t("common.unknownOs")}</span>
      </span>
    );
  }
  if (label === "Windows") {
    return (
      <span
        title={os || label}
        className="inline-flex items-center gap-1.5 text-[13px] font-medium text-slate-300 whitespace-nowrap"
      >
        <Monitor className="h-3.5 w-3.5 text-slate-400" aria-hidden="true" />
        <span>Windows</span>
      </span>
    );
  }
  if (label === "Mac OS") {
    return (
      <span
        title={os || label}
        className="inline-flex items-center gap-1.5 text-[13px] font-medium text-slate-300 whitespace-nowrap"
      >
        <Apple className="h-3.5 w-3.5 text-slate-400" aria-hidden="true" />
        <span>Mac OS</span>
      </span>
    );
  }
  if (label === "Android") {
    return (
      <span
        title={os || label}
        className="inline-flex items-center gap-1.5 text-[13px] font-medium text-emerald-300 whitespace-nowrap"
      >
        <Smartphone className="h-3.5 w-3.5 text-emerald-400" aria-hidden="true" />
        <span>Android</span>
      </span>
    );
  }
  return (
    <span
      title={os || label}
      className="inline-flex items-center gap-1.5 text-[13px] font-medium text-slate-300 whitespace-nowrap"
    >
      <Terminal className="h-3.5 w-3.5 text-amber-400" aria-hidden="true" />
      <span>Linux</span>
    </span>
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
