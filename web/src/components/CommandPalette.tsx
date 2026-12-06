import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import {
  ArrowRight,
  Check,
  Copy,
  Globe,
  KeyRound,
  Monitor,
  Moon,
  Search,
  Sun,
  X,
} from "lucide-react";
import type { Device, User } from "../api/types";
import {
  cleanDeviceId,
  copyToClipboard,
  formatRustDeskId,
} from "../utils/format";
import { NAV_ITEMS, PAGE_TITLES, type NavPageId } from "./navConfig";
import { useTheme, type ThemeMode } from "./ThemeProvider";
import { useToast } from "./ToastProvider";

interface CommandPaletteProps {
  open: boolean;
  onClose: () => void;
  user: User;
  devices: Device[];
  onNavigate: (page: NavPageId) => void;
  onJumpToDevice: (device: Device) => void;
  onOpenChangePassword: () => void;
}

type PaletteGroup = "页面导航" | "设备快捷跳转" | "外观主题" | "快捷操作";

interface PaletteItem {
  id: string;
  group: PaletteGroup;
  title: string;
  subtitle?: string;
  badge?: string;
  icon: ReactNode;
  device?: Device;
  onSelect: () => void;
}

const GROUP_ORDER: PaletteGroup[] = [
  "页面导航",
  "设备快捷跳转",
  "外观主题",
  "快捷操作",
];

const THEME_ITEMS: Array<{
  mode: ThemeMode;
  title: string;
  subtitle: string;
  keywords: string;
  Icon: typeof Sun;
}> = [
  { mode: "light", title: "切换为浅色主题", subtitle: "清爽高对比亮色控制台界面", keywords: "theme light sun bright 浅色 亮色 主题 白天", Icon: Sun },
  { mode: "dark", title: "切换为深色主题", subtitle: "沉稳黑曜石暗色控制台界面", keywords: "theme dark moon night 深色 暗色 主题 夜间", Icon: Moon },
  { mode: "system", title: "主题跟随系统自动切换", subtitle: "实时响应操作系统浅色 / 深色偏好", keywords: "theme system auto os 跟随系统 自动 主题", Icon: Monitor },
];

function badgeClass(badge: string): string {
  if (badge === "在线") return "bg-emerald-500/15 text-emerald-300";
  if (badge === "当前") return "bg-blue-500/15 text-blue-300";
  return "bg-slate-800 text-slate-400";
}

export function CommandPalette({
  open,
  onClose,
  user,
  devices,
  onNavigate,
  onJumpToDevice,
  onOpenChangePassword,
}: CommandPaletteProps) {
  const { mode, setMode } = useTheme();
  const { showToast } = useToast();
  const [query, setQuery] = useState("");
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement | null>(null);
  const itemRefs = useRef<Array<HTMLDivElement | null>>([]);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActiveIndex(0);
    const timer = window.setTimeout(() => inputRef.current?.focus(), 10);
    const prevOverflow = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    return () => {
      window.clearTimeout(timer);
      document.body.style.overflow = prevOverflow;
    };
  }, [open]);

  const items = useMemo<PaletteItem[]>(() => {
    const kw = query.trim().toLowerCase();
    const kwCompact = kw.replace(/\s+/g, "");
    const list: PaletteItem[] = [];

    for (const nav of NAV_ITEMS) {
      if (nav.adminOnly && !user.is_admin) continue;
      const meta = PAGE_TITLES[nav.id];
      const hay = `${nav.label} ${meta.title} ${meta.desc} ${nav.keywords}`.toLowerCase();
      if (kw && !hay.includes(kw)) continue;
      const Icon = nav.icon;
      list.push({
        id: `nav:${nav.id}`,
        group: "页面导航",
        title: meta.title,
        subtitle: meta.desc,
        icon: <Icon className="h-4 w-4 text-blue-400" />,
        onSelect: () => {
          onNavigate(nav.id);
          onClose();
        },
      });
    }

    const matchedDevices = [...devices]
      .sort((a, b) =>
        a.online !== b.online ? (a.online ? -1 : 1) : b.last_seen_at - a.last_seen_at,
      )
      .filter((dev) => {
        if (!kw) return true;
        const cleanId = cleanDeviceId(dev.id).toLowerCase();
        const hay = `${dev.id} ${formatRustDeskId(dev.id)} ${dev.hostname} ${dev.ip} ${dev.os} ${dev.platform} ${dev.user_name} ${dev.note}`.toLowerCase();
        return hay.includes(kw) || (kwCompact.length > 0 && cleanId.includes(kwCompact));
      })
      .slice(0, kw ? 8 : 5);

    for (const dev of matchedDevices) {
      list.push({
        id: `dev:${dev.id}`,
        group: "设备快捷跳转",
        title: dev.hostname || "未命名设备",
        subtitle: [formatRustDeskId(dev.id), dev.ip, dev.user_name].filter(Boolean).join(" · "),
        badge: dev.online ? "在线" : "离线",
        device: dev,
        icon: <span className={`h-2.5 w-2.5 rounded-full ${dev.online ? "bg-emerald-400" : "bg-slate-600"}`} />,
        onSelect: () => {
          onJumpToDevice(dev);
          onClose();
        },
      });
    }

    for (const t of THEME_ITEMS) {
      const hay = `${t.title} ${t.subtitle} ${t.keywords}`.toLowerCase();
      if (kw && !hay.includes(kw)) continue;
      const Icon = t.Icon;
      list.push({
        id: `theme:${t.mode}`,
        group: "外观主题",
        title: t.title,
        subtitle: t.subtitle,
        badge: mode === t.mode ? "当前" : undefined,
        icon: <Icon className="h-4 w-4 text-cyan-400" />,
        onSelect: () => {
          setMode(t.mode);
          showToast(`外观已切换：${t.title.replace("切换为", "")}`, "info");
          onClose();
        },
      });
    }

    if (!kw || "change password pwd 修改密码 改密码 账号安全".includes(kw)) {
      list.push({
        id: "action:change-password",
        group: "快捷操作",
        title: "修改登录密码",
        subtitle: "更新当前控制台账号密码",
        icon: <KeyRound className="h-4 w-4 text-amber-400" />,
        onSelect: () => {
          onClose();
          onOpenChangePassword();
        },
      });
    }

    if (!kw || "copy api server origin url 复制 api 地址".includes(kw)) {
      const origin = window.location.origin;
      list.push({
        id: "action:copy-origin",
        group: "快捷操作",
        title: "复制当前 API 服务器地址",
        subtitle: origin,
        icon: <Globe className="h-4 w-4 text-emerald-400" />,
        onSelect: () => {
          void copyToClipboard(origin).then((ok) =>
            showToast(ok ? `已复制 API 地址：${origin}` : "复制失败", ok ? "success" : "error"),
          );
          onClose();
        },
      });
    }

    return list;
  }, [query, user.is_admin, devices, mode, setMode, onNavigate, onJumpToDevice, onOpenChangePassword, onClose, showToast]);

  useEffect(() => {
    setActiveIndex(0);
  }, [query, open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        onClose();
      } else if (e.key === "ArrowDown") {
        e.preventDefault();
        setActiveIndex((prev) => (items.length === 0 ? 0 : (prev + 1) % items.length));
      } else if (e.key === "ArrowUp") {
        e.preventDefault();
        setActiveIndex((prev) =>
          items.length === 0 ? 0 : (prev - 1 + items.length) % items.length,
        );
      } else if (e.key === "Enter" && items[activeIndex]) {
        e.preventDefault();
        items[activeIndex].onSelect();
      }
    };
    document.addEventListener("keydown", onKeyDown);
    return () => document.removeEventListener("keydown", onKeyDown);
  }, [open, items, activeIndex, onClose]);

  useEffect(() => {
    itemRefs.current[activeIndex]?.scrollIntoView({ block: "nearest" });
  }, [activeIndex]);

  if (!open) return null;

  const grouped = GROUP_ORDER.map((group) => ({
    group,
    entries: items
      .map((item, idx) => ({ item, idx }))
      .filter((entry) => entry.item.group === group),
  })).filter((section) => section.entries.length > 0);

  const handleCopyDeviceId = async (dev: Device) => {
    const ok = await copyToClipboard(dev.id);
    showToast(ok ? `已复制设备 ID：${dev.id}` : "复制失败", ok ? "success" : "error");
    if (ok) onClose();
  };

  return (
    <div
      className="modal-scrim fixed inset-0 z-[70] flex items-start justify-center p-4 pt-[11vh] backdrop-blur-sm"
      role="dialog"
      aria-modal="true"
      aria-label="命令面板"
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) onClose();
      }}
    >
      <div className="animate-modal-in flex max-h-[72vh] w-full max-w-xl flex-col overflow-hidden rounded-2xl border border-slate-700/80 bg-slate-900 shadow-2xl shadow-black/60">
        <div className="flex items-center gap-2.5 border-b border-slate-800 px-4 py-3">
          <Search className="h-4 w-4 shrink-0 text-slate-400" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="搜索页面、设备主机名/ID、主题或快捷操作..."
            className="min-w-0 flex-1 bg-transparent text-sm text-slate-100 placeholder:text-slate-500 outline-none"
          />
          {query && (
            <button
              type="button"
              onClick={() => setQuery("")}
              className="rounded-md p-1 text-slate-400 transition hover:bg-slate-800 hover:text-slate-200"
              aria-label="清空搜索"
            >
              <X className="h-3.5 w-3.5" />
            </button>
          )}
          <kbd className="hidden rounded-md border border-slate-700 bg-slate-950 px-1.5 py-0.5 font-mono text-[10px] text-slate-400 sm:inline">
            ESC
          </kbd>
        </div>

        <div className="flex-1 overflow-y-auto p-2" role="listbox">
          {grouped.length === 0 ? (
            <div className="px-4 py-10 text-center text-sm text-slate-500">
              未找到匹配「{query}」的页面、设备或操作
            </div>
          ) : (
            <div className="space-y-3">
              {grouped.map(({ group, entries }) => (
                <div key={group}>
                  <div className="px-2.5 pb-1 text-[11px] font-semibold tracking-wide text-slate-500">
                    {group}
                  </div>
                  <div className="space-y-0.5">
                    {entries.map(({ item, idx }) => {
                      const active = idx === activeIndex;
                      return (
                        <div
                          key={item.id}
                          ref={(node) => {
                            itemRefs.current[idx] = node;
                          }}
                          onMouseEnter={() => setActiveIndex(idx)}
                          onClick={item.onSelect}
                          role="option"
                          aria-selected={active}
                          className={`flex cursor-pointer items-center justify-between gap-2.5 rounded-xl px-3 py-2 text-left transition ${
                            active
                              ? "bg-blue-500/15 text-slate-100 ring-1 ring-inset ring-blue-500/35"
                              : "text-slate-300 hover:bg-slate-800/60"
                          }`}
                        >
                          <div className="flex min-w-0 items-center gap-3">
                            <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-slate-800 bg-slate-950/80">
                              {item.icon}
                            </span>
                            <div className="min-w-0">
                              <div className="flex items-center gap-2">
                                <span className="truncate text-sm font-medium text-slate-100">
                                  {item.title}
                                </span>
                                {item.badge && (
                                  <span
                                    className={`inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 text-[10px] font-medium ${badgeClass(item.badge)}`}
                                  >
                                    {item.badge === "当前" && <Check className="h-2.5 w-2.5" />}
                                    {item.badge}
                                  </span>
                                )}
                              </div>
                              {item.subtitle && (
                                <div className="truncate font-mono text-[11px] text-slate-400">
                                  {item.subtitle}
                                </div>
                              )}
                            </div>
                          </div>

                          <div className="flex shrink-0 items-center gap-1.5">
                            {item.device && (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  void handleCopyDeviceId(item.device!);
                                }}
                                className="inline-flex items-center gap-1 rounded-lg border border-slate-700 bg-slate-950/80 px-2 py-1 text-[11px] font-medium text-slate-300 transition hover:border-blue-500/40 hover:text-blue-300"
                                title="复制设备 ID"
                              >
                                <Copy className="h-3 w-3" />
                                <span>复制 ID</span>
                              </button>
                            )}
                            {active && <ArrowRight className="h-3.5 w-3.5 text-blue-400" />}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="flex items-center justify-between border-t border-slate-800 bg-slate-950/60 px-4 py-2 text-[11px] text-slate-500">
          <div className="flex items-center gap-3">
            <span>↑↓ 选择</span>
            <span>↵ 执行</span>
            <span>ESC 关闭</span>
          </div>
          <span className="font-mono text-slate-400">RustDeck Command</span>
        </div>
      </div>
    </div>
  );
}
