import { useState, type ReactNode } from "react";
import {
  Copy,
  Globe,
  KeyRound,
  LogOut,
  Menu,
  PanelLeftClose,
  PanelLeftOpen,
  RefreshCw,
  Search,
  ShieldAlert,
  ShieldCheck,
  X,
} from "lucide-react";
import type { User } from "../api/types";
import { useI18n } from "../i18n";
import { copyToClipboard } from "../utils/format";
import { LanguageToggle } from "./LanguageToggle";
import { NAV_ITEMS, PAGE_TITLE_KEYS, type NavPageId } from "./navConfig";
import { RustDeckLogo } from "./RustDeckLogo";
import { ThemeToggle } from "./ThemeProvider";
import { useToast } from "./ToastProvider";

export type { NavPageId };

interface SidebarLayoutProps {
  user: User;
  activePage: NavPageId;
  onNavigate: (page: NavPageId) => void;
  autoRefresh: boolean;
  onToggleAutoRefresh: () => void;
  refreshing: boolean;
  onManualRefresh: () => void;
  onOpenCommandPalette: () => void;
  onOpenChangePassword: () => void;
  onLogout: () => void;
  activeConnCount?: number;
  children: ReactNode;
}

export function SidebarLayout({
  user,
  activePage,
  onNavigate,
  autoRefresh,
  onToggleAutoRefresh,
  refreshing,
  onManualRefresh,
  onOpenCommandPalette,
  onOpenChangePassword,
  onLogout,
  activeConnCount = 0,
  children,
}: SidebarLayoutProps) {
  const { showToast } = useToast();
  const { t } = useI18n();
  const [collapsed, setCollapsed] = useState(false);
  const [mobileOpen, setMobileOpen] = useState(false);

  const origin = window.location.origin;
  const visibleItems = NAV_ITEMS.filter((item) => !item.adminOnly || user.is_admin);
  const currentMetaKeys = PAGE_TITLE_KEYS[activePage];

  const handleCopyOrigin = async () => {
    const ok = await copyToClipboard(origin);
    showToast(
      ok ? t("sidebar.copiedOrigin", { origin }) : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  const renderSidebarBody = (isMobile: boolean) => (
    <div className="flex h-full flex-col bg-slate-950/95">
      <div className="flex h-16 items-center justify-between border-b border-slate-800/80 px-4">
        <div className="flex min-w-0 items-center gap-2.5">
          <RustDeckLogo className="h-9 w-9 shrink-0 drop-shadow-[0_4px_12px_rgba(34,211,238,0.18)]" />
          {(!collapsed || isMobile) && (
            <div className="min-w-0">
              <div className="truncate text-sm font-bold tracking-tight text-slate-100">
                RustDeck
              </div>
              <div className="truncate text-[11px] text-slate-400">
                {t("brand.sidebarSubtitle")}
              </div>
            </div>
          )}
        </div>
        {isMobile ? (
          <button
            type="button"
            onClick={() => setMobileOpen(false)}
            className="rounded-lg p-1.5 text-slate-400 hover:bg-slate-800 hover:text-slate-100"
            aria-label={t("sidebar.close")}
          >
            <X className="h-4 w-4" />
          </button>
        ) : (
          <button
            type="button"
            onClick={() => setCollapsed((v) => !v)}
            className="rounded-lg p-1.5 text-slate-400 transition hover:bg-slate-800 hover:text-slate-100"
            title={collapsed ? t("sidebar.expand") : t("sidebar.collapse")}
          >
            {collapsed ? (
              <PanelLeftOpen className="h-4 w-4" />
            ) : (
              <PanelLeftClose className="h-4 w-4" />
            )}
          </button>
        )}
      </div>

      <nav className="flex-1 space-y-1 overflow-y-auto px-2.5 py-3">
        {visibleItems.map((item) => {
          const Icon = item.icon;
          const label = t(item.labelKey);
          const isActive = activePage === item.id;
          const showTwoFaAlert = item.id === "security" && !user.totp_enabled;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => {
                onNavigate(item.id);
                setMobileOpen(false);
              }}
              title={collapsed && !isMobile ? label : undefined}
              className={`group flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-sm font-medium transition ${
                isActive
                  ? "bg-blue-500/15 text-blue-300 ring-1 ring-inset ring-blue-500/30"
                  : "text-slate-400 hover:bg-slate-900 hover:text-slate-100"
              }`}
            >
              <span className="relative shrink-0">
                <Icon
                  className={`h-4 w-4 ${
                    isActive
                      ? "text-blue-400"
                      : showTwoFaAlert
                        ? "text-amber-400"
                        : "text-slate-500 group-hover:text-slate-300"
                  }`}
                />
                {showTwoFaAlert && collapsed && !isMobile && (
                  <span className="absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full bg-amber-400 ring-2 ring-slate-950" />
                )}
              </span>
              {(!collapsed || isMobile) && (
                <>
                  <span className="truncate">{label}</span>
                  {showTwoFaAlert && (
                    <span
                      title={t("sidebar.twoFaAlertTitle")}
                      className="ml-auto h-2 w-2 shrink-0 rounded-full bg-amber-400 shadow-[0_0_8px_rgba(251,191,36,0.75)]"
                    />
                  )}
                  {item.id === "devices" && activeConnCount > 0 && (
                    <span className="ml-auto inline-flex items-center gap-1 rounded-full bg-cyan-500/15 px-2 py-0.5 font-mono text-[11px] text-cyan-300">
                      <span className="h-1.5 w-1.5 rounded-full bg-cyan-400 animate-live-dot" />
                      {activeConnCount}
                    </span>
                  )}
                </>
              )}
            </button>
          );
        })}
      </nav>

      <div className="border-t border-slate-800/80 p-3">
        <div
          className={`flex items-center gap-2.5 rounded-xl border border-slate-800/80 bg-slate-900/70 p-2.5 ${
            collapsed && !isMobile ? "justify-center" : ""
          }`}
        >
          <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-blue-500/20 text-xs font-bold text-blue-300 uppercase">
            {(user.display_name || user.name).slice(0, 2)}
          </div>
          {(!collapsed || isMobile) && (
            <div className="min-w-0 flex-1">
              <div className="flex items-center gap-1.5">
                <span className="truncate text-xs font-semibold text-slate-100">
                  {user.display_name || user.name}
                </span>
                {user.is_admin && (
                  <span className="rounded bg-blue-500/20 px-1.5 py-0.5 text-[10px] font-medium text-blue-300">
                    {t("common.admin")}
                  </span>
                )}
              </div>
              <div className="truncate font-mono text-[11px] text-slate-400">
                @{user.name}
              </div>
            </div>
          )}
        </div>

        <div
          className={`mt-2 flex gap-1.5 ${
            collapsed && !isMobile ? "flex-col" : "flex-row"
          }`}
        >
          <button
            type="button"
            onClick={onOpenChangePassword}
            title={t("sidebar.changePasswordTitle")}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-lg border border-slate-800 bg-slate-900/80 px-2.5 py-1.5 text-xs text-slate-300 transition hover:bg-slate-800 hover:text-slate-100"
          >
            <KeyRound className="h-3.5 w-3.5" />
            {(!collapsed || isMobile) && <span>{t("sidebar.changePasswordShort")}</span>}
          </button>
          <button
            type="button"
            onClick={onLogout}
            title={t("sidebar.logoutTitle")}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-lg border border-rose-500/25 bg-rose-500/10 px-2.5 py-1.5 text-xs text-rose-300 transition hover:bg-rose-500/20"
          >
            <LogOut className="h-3.5 w-3.5" />
            {(!collapsed || isMobile) && <span>{t("sidebar.logoutShort")}</span>}
          </button>
        </div>
      </div>
    </div>
  );

  return (
    <div className="console-bg flex min-h-screen text-slate-100">
      {/* Desktop Sidebar */}
      <aside
        className={`hidden shrink-0 border-r border-slate-800/80 transition-[width] duration-200 lg:block ${
          collapsed ? "w-[74px]" : "w-60"
        }`}
      >
        <div className="sticky top-0 h-screen">{renderSidebarBody(false)}</div>
      </aside>

      {/* Mobile Drawer */}
      {mobileOpen && (
        <div
          className="modal-scrim fixed inset-0 z-50 flex backdrop-blur-sm lg:hidden"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setMobileOpen(false);
          }}
        >
          <aside className="h-full w-64 border-r border-slate-800 shadow-2xl">
            {renderSidebarBody(true)}
          </aside>
        </div>
      )}

      {/* Main content */}
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="sticky top-0 z-30 flex h-16 items-center justify-between gap-3 border-b border-slate-800/80 bg-slate-950/80 px-4 backdrop-blur-md sm:px-6">
          <div className="flex min-w-0 items-center gap-3">
            <button
              type="button"
              onClick={() => setMobileOpen(true)}
              className="rounded-lg border border-slate-800 bg-slate-900 p-2 text-slate-300 lg:hidden"
              aria-label={t("sidebar.openMenu")}
            >
              <Menu className="h-4 w-4" />
            </button>
            <div className="min-w-0">
              <h1 className="truncate text-base font-semibold text-slate-100">
                {t(currentMetaKeys.titleKey)}
              </h1>
              <p className="hidden truncate text-xs text-slate-400 sm:block">
                {t(currentMetaKeys.descKey)}
              </p>
            </div>
          </div>

          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onOpenCommandPalette}
              title={t("sidebar.quickSearchTitle")}
              className="inline-flex items-center gap-2 rounded-lg border border-slate-800 bg-slate-900/90 px-2.5 py-1.5 text-xs text-slate-400 transition hover:border-blue-500/40 hover:text-slate-200"
            >
              <Search className="h-3.5 w-3.5 text-slate-400" />
              <span className="hidden xl:inline">{t("sidebar.quickSearchPlaceholder")}</span>
              <kbd className="rounded border border-slate-700 bg-slate-950 px-1.5 py-0.5 font-mono text-[10px] text-slate-400">
                ⌘K
              </kbd>
            </button>

            <LanguageToggle />
            <ThemeToggle />

            <button
              type="button"
              onClick={() => onNavigate("security")}
              title={
                user.totp_enabled
                  ? t("sidebar.twoFaProtectedTitle")
                  : t("sidebar.twoFaOffTitle")
              }
              className={`inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs font-medium whitespace-nowrap transition ${
                user.totp_enabled
                  ? "border-emerald-500/35 bg-emerald-500/12 text-emerald-300 hover:bg-emerald-500/20"
                  : "border-amber-500/45 bg-amber-500/15 text-amber-300 hover:bg-amber-500/25"
              }`}
            >
              {user.totp_enabled ? (
                <>
                  <ShieldCheck className="h-3.5 w-3.5 shrink-0" />
                  <span>{t("sidebar.twoFaProtected")}</span>
                </>
              ) : (
                <>
                  <ShieldAlert className="h-3.5 w-3.5 shrink-0" />
                  <span>{t("sidebar.twoFaOff")}</span>
                </>
              )}
            </button>

            <button
              type="button"
              onClick={handleCopyOrigin}
              title={t("sidebar.copyOriginTitle")}
              className="hidden items-center gap-1.5 rounded-lg border border-slate-800 bg-slate-900/90 px-2.5 py-1.5 font-mono text-xs text-slate-300 transition hover:border-blue-500/40 hover:text-blue-300 2xl:inline-flex"
            >
              <Globe className="h-3.5 w-3.5 text-cyan-400" />
              <span className="max-w-[180px] truncate">{origin}</span>
              <Copy className="h-3 w-3 text-slate-500" />
            </button>

            <button
              type="button"
              onClick={onToggleAutoRefresh}
              title={t("sidebar.autoRefreshTitle")}
              className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1.5 text-xs font-medium whitespace-nowrap transition ${
                autoRefresh
                  ? "border-emerald-500/35 bg-emerald-500/12 text-emerald-300"
                  : "border-slate-800 bg-slate-900 text-slate-400 hover:text-slate-200"
              }`}
            >
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  autoRefresh ? "bg-emerald-400 animate-online-dot" : "bg-slate-600"
                }`}
              />
              <span className="hidden sm:inline">{t("sidebar.autoRefreshLabel")}</span>
              <span className="sm:hidden">{t("sidebar.autoRefreshShort")}</span>
            </button>

            <button
              type="button"
              onClick={onManualRefresh}
              disabled={refreshing}
              title={t("sidebar.manualRefreshTitle")}
              className="inline-flex items-center gap-1.5 rounded-lg border border-slate-800 bg-slate-900 px-2.5 py-1.5 text-xs font-medium whitespace-nowrap text-slate-200 transition hover:bg-slate-800 disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${refreshing ? "animate-spin text-blue-400" : ""}`}
              />
              <span className="hidden sm:inline">{t("common.refresh")}</span>
            </button>
          </div>
        </header>

        <main className="mx-auto w-full max-w-[1440px] flex-1 p-4 sm:p-6">
          {children}
        </main>
      </div>
    </div>
  );
}
