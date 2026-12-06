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
  label: string;
  icon: typeof LayoutDashboard;
  adminOnly?: boolean;
  keywords: string;
}

export const NAV_ITEMS: NavItem[] = [
  {
    id: "dashboard",
    label: "总览仪表盘",
    icon: LayoutDashboard,
    keywords: "dashboard overview home stats 首页 总览 仪表盘",
  },
  {
    id: "devices",
    label: "设备管理",
    icon: Monitor,
    keywords: "devices hosts machines wol 设备 主机 唤醒",
  },
  {
    id: "address-books",
    label: "地址簿",
    icon: BookUser,
    keywords: "address book ab peers tags 通讯录 地址簿 标签",
  },
  {
    id: "groups",
    label: "设备群组",
    icon: FolderKanban,
    keywords: "groups team 群组 分组 权限",
  },
  {
    id: "strategies",
    label: "策略模板",
    icon: SlidersHorizontal,
    keywords: "strategies policy config 策略 模板",
  },
  {
    id: "security",
    label: "安全与 2FA",
    icon: ShieldCheck,
    keywords: "security totp 2fa mfa sessions 安全 双因素 会话",
  },
  {
    id: "users",
    label: "用户管理",
    icon: Users,
    adminOnly: true,
    keywords: "users accounts members admin 用户 账号 成员",
  },
  {
    id: "audits",
    label: "审计日志",
    icon: FileSearch,
    keywords: "audits logs csv history 审计 日志 导出",
  },
  {
    id: "system",
    label: "通知与备份",
    icon: BellRing,
    adminOnly: true,
    keywords: "system webhook backup cli 通知 备份 告警",
  },
  {
    id: "setup",
    label: "客户端接入",
    icon: QrCode,
    keywords: "setup qr install config 接入 指南 扫码 配置",
  },
];

export const PAGE_TITLES: Record<NavPageId, { title: string; desc: string }> = {
  dashboard: { title: "总览仪表盘", desc: "在线状态、实时远控连接与快捷操作" },
  devices: { title: "设备管理", desc: "设备在线监控、WOL 唤醒、策略绑定与强断" },
  "address-books": {
    title: "地址簿管理",
    desc: "个人与共享地址簿、彩色标签与主机同步",
  },
  groups: { title: "设备群组", desc: "跨成员设备授权与群组策略继承" },
  strategies: { title: "策略模板", desc: "集中下发客户端权限、认证方式与白名单" },
  security: {
    title: "安全与 2FA",
    desc: "TOTP 双因素认证 (2FA) 与已登录终端会话",
  },
  users: { title: "用户管理", desc: "账号创建、角色权限、状态启停与 2FA 重置" },
  audits: { title: "审计日志", desc: "登录、远控连接、文件传输与安全告警记录" },
  system: {
    title: "通知与备份",
    desc: "Webhook 实时告警通知、数据备份导入与 CLI 速查",
  },
  setup: {
    title: "客户端接入",
    desc: "一键生成多端导入配置串与手机扫码二维码",
  },
};
