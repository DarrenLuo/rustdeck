import {
  BellRing,
  BookUser,
  FileSearch,
  FolderKanban,
  LayoutDashboard,
  Monitor,
  QrCode,
  ShieldCheck,
  SlidersHorizontal,
  Users,
} from "lucide-react";
import type { TranslationKey } from "../i18n";

export type NavPageId =
  | "dashboard"
  | "devices"
  | "address-books"
  | "groups"
  | "strategies"
  | "security"
  | "users"
  | "audits"
  | "system"
  | "setup";

export interface NavItem {
  id: NavPageId;
  labelKey: TranslationKey;
  icon: typeof LayoutDashboard;
  adminOnly?: boolean;
  keywords: string;
}

export const NAV_ITEMS: NavItem[] = [
  {
    id: "dashboard",
    labelKey: "nav.dashboard",
    icon: LayoutDashboard,
    keywords: "dashboard overview home stats 首页 总览 仪表盘",
  },
  {
    id: "devices",
    labelKey: "nav.devices",
    icon: Monitor,
    keywords: "devices hosts machines wol 设备 主机 唤醒",
  },
  {
    id: "address-books",
    labelKey: "nav.addressBooks",
    icon: BookUser,
    keywords: "address book ab peers tags 通讯录 地址簿 标签",
  },
  {
    id: "groups",
    labelKey: "nav.groups",
    icon: FolderKanban,
    keywords: "groups team 群组 分组 权限",
  },
  {
    id: "strategies",
    labelKey: "nav.strategies",
    icon: SlidersHorizontal,
    keywords: "strategies policy config 策略 模板",
  },
  {
    id: "security",
    labelKey: "nav.security",
    icon: ShieldCheck,
    keywords: "security totp 2fa mfa sessions 安全 双因素 会话",
  },
  {
    id: "users",
    labelKey: "nav.users",
    icon: Users,
    adminOnly: true,
    keywords: "users accounts members admin 用户 账号 成员",
  },
  {
    id: "audits",
    labelKey: "nav.audits",
    icon: FileSearch,
    keywords: "audits logs csv history 审计 日志 导出",
  },
  {
    id: "system",
    labelKey: "nav.system",
    icon: BellRing,
    adminOnly: true,
    keywords:
      "system signaling relay hbbr hbbs oidc sso webhook backup cli alerts 系统 集成 信令 中继 单点登录 通知 备份 告警",
  },
  {
    id: "setup",
    labelKey: "nav.setup",
    icon: QrCode,
    keywords: "setup qr install config client 接入 指南 扫码 配置",
  },
];

export type NavNavigate = (
  page: NavPageId,
  params?: Record<string, string | null | undefined>,
) => void;

export const PAGE_TO_PATH: Record<NavPageId, string> = {
  dashboard: "/",
  devices: "/devices",
  "address-books": "/address-books",
  groups: "/groups",
  strategies: "/strategies",
  security: "/security",
  users: "/users",
  audits: "/audits",
  system: "/system",
  setup: "/setup",
};

export const PATH_TO_PAGE: Record<string, NavPageId> = {
  "/": "dashboard",
  "/dashboard": "dashboard",
  "/devices": "devices",
  "/address-books": "address-books",
  "/groups": "groups",
  "/strategies": "strategies",
  "/security": "security",
  "/users": "users",
  "/audits": "audits",
  "/system": "system",
  "/setup": "setup",
};

export const PAGE_TITLE_KEYS: Record<
  NavPageId,
  { titleKey: TranslationKey; descKey: TranslationKey }
> = {
  dashboard: { titleKey: "nav.dashboard.title", descKey: "nav.dashboard.desc" },
  devices: { titleKey: "nav.devices.title", descKey: "nav.devices.desc" },
  "address-books": {
    titleKey: "nav.addressBooks.title",
    descKey: "nav.addressBooks.desc",
  },
  groups: { titleKey: "nav.groups.title", descKey: "nav.groups.desc" },
  strategies: {
    titleKey: "nav.strategies.title",
    descKey: "nav.strategies.desc",
  },
  security: { titleKey: "nav.security.title", descKey: "nav.security.desc" },
  users: { titleKey: "nav.users.title", descKey: "nav.users.desc" },
  audits: { titleKey: "nav.audits.title", descKey: "nav.audits.desc" },
  system: { titleKey: "nav.system.title", descKey: "nav.system.desc" },
  setup: { titleKey: "nav.setup.title", descKey: "nav.setup.desc" },
};
