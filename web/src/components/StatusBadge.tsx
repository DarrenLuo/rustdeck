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
          {online ? "在线" : "离线"}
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
  const label = normalizePlatformLabel(platform, os);
  if (!label) {
    return (
      <ToneBadge tone="slate">
        <Laptop className="h-3 w-3" />
        <span>未知系统</span>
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
  if (enabled) {
    return (
      <ToneBadge tone="emerald">
        <ShieldCheck className="h-3 w-3" />
        <span>已启用 2FA</span>
      </ToneBadge>
    );
  }
  return (
    <ToneBadge tone="slate">
      <ShieldOff className="h-3 w-3" />
      <span>未启用</span>
    </ToneBadge>
  );
}

export function AuditTypeBadge({ type }: { type: string }) {
  const t = (type || "").toLowerCase();
  if (t === "login") return <ToneBadge tone="blue">登录 login</ToneBadge>;
  if (t === "conn") return <ToneBadge tone="cyan">连接 conn</ToneBadge>;
  if (t === "file") return <ToneBadge tone="violet">文件 file</ToneBadge>;
  if (t === "alarm") return <ToneBadge tone="rose">告警 alarm</ToneBadge>;
  return <ToneBadge tone="slate">{type || "未知"}</ToneBadge>;
}

export function ShareRuleBadge({ rule }: { rule: number }) {
  if (rule >= 3) return <ToneBadge tone="violet">完全控制 (F)</ToneBadge>;
  if (rule === 2) return <ToneBadge tone="blue">读写 (RW)</ToneBadge>;
  return <ToneBadge tone="slate">只读 (R)</ToneBadge>;
}
