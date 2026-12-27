import { useEffect, useRef, useState, type ReactNode } from "react";
import {
  AlertTriangle,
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
import { copyToClipboard, detectClientOs } from "../utils/format";
import { readStorage, writeStorage } from "../utils/storage";
import { LanguageToggle } from "./LanguageToggle";
import {
  NAV_ITEMS,
  PAGE_TITLE_KEYS,
  PAGE_TO_PATH,
  type NavNavigate,
  type NavPageId,
} from "./navConfig";
import {
  getFocusableElements,
  isTopOverlay,
  lockBodyScroll,
  popOverlay,
  pushOverlay,
  trapFocusKeyDown,
  unlockBodyScroll,
} from "./overlayManager";
import { RustDeckLogo } from "./RustDeckLogo";
import { ThemeToggle } from "./ThemeProvider";
import { useToast } from "./ToastProvider";

export type { NavNavigate, NavPageId };

const SIDEBAR_COLLAPSED_KEY = "rustdeck_sidebar_collapsed";

interface SidebarLayoutProps {
  user: User;
  activePage: NavPageId;
  onNavigate: NavNavigate;
  autoRefresh: boolean;
  sseConnected?: boolean;
  onToggleAutoRefresh: () => void;
  refreshing: boolean;
  onManualRefresh: () => void;
  onOpenCommandPalette: () => void;
  onOpenChangePassword: () => void;
  onLogout: () => void;
  loggingOut?: boolean;
  activeConnCount?: number;
  serverVersion?: string;
  lastUpdatedAt?: number | null;
  syncError?: boolean;
  children: ReactNode;
}

function formatClock(ts: number): string {
  const d = new Date(ts);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function SidebarLayout({
  user,
  activePage,
  onNavigate,
  autoRefresh,
  sseConnected = false,
  onToggleAutoRefresh,
  refreshing,
  onManualRefresh,
  onOpenCommandPalette,
  onOpenChangePassword,
  onLogout,
  loggingOut = false,
  activeConnCount = 0,
  serverVersion,
  lastUpdatedAt,
  syncError = false,
  children,
}: SidebarLayoutProps) {
  const { showToast } = useToast();
  const { t } = useI18n();
  const [collapsed, setCollapsed] = useState<boolean>(() =>
    readStorage(SIDEBAR_COLLAPSED_KEY, false),
  );
  const [mobileOpen, setMobileOpen] = useState(false);
  const drawerRef = useRef<HTMLElement>(null);
  const isMac = detectClientOs() === "macos";

  const origin = window.location.origin;
  const visibleItems = NAV_ITEMS.filter((item) => !item.adminOnly || user.is_admin);
  const currentMetaKeys = PAGE_TITLE_KEYS[activePage];
  const versionBadge = serverVersion ? `v${serverVersion.replace(/^v/i, "")}` : "";

  const toggleCollapsed = () => {
    setCollapsed((prev) => {
      const next = !prev;
      writeStorage(SIDEBAR_COLLAPSED_KEY, next);
      return next;
    });
  };

  useEffect(() => {
    if (!mobileOpen) return;
    const desktop = window.matchMedia("(min-width: 1024px)");
    const closeOnDesktop = () => {
      if (desktop.matches) setMobileOpen(false);
    };
    closeOnDesktop();
    desktop.addEventListener("change", closeOnDesktop);
    return () => desktop.removeEventListener("change", closeOnDesktop);
  }, [mobileOpen]);

  useEffect(() => {
    if (!mobileOpen) return;
    const prevActive = document.activeElement as HTMLElement | null;
    const token = Symbol("mobile-drawer");
    pushOverlay(token);
    lockBodyScroll();

    const frame = window.requestAnimationFrame(() => {
      const focusables = getFocusableElements(drawerRef.current);
      focusables[0]?.focus();
    });

    const onKeyDown = (e: KeyboardEvent) => {
      if (!isTopOverlay(token)) return;
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopImmediatePropagation();
        setMobileOpen(false);
      } else if (e.key === "Tab") {
        trapFocusKeyDown(e, drawerRef.current);
      }
    };
    document.addEventListener("keydown", onKeyDown, true);

    return () => {
      window.cancelAnimationFrame(frame);
      document.removeEventListener("keydown", onKeyDown, true);
      popOverlay(token);
      unlockBodyScroll();
      if (prevActive && document.contains(prevActive)) {
        window.requestAnimationFrame(() => prevActive.focus());
      }
    };
  }, [mobileOpen]);

  const handleCopyOrigin = async () => {
    const ok = await copyToClipboard(origin);
    showToast(
      ok ? t("sidebar.copiedOrigin", { origin }) : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  const renderSidebarBody = (isMobile: boolean) => (
    <div className="flex h-full flex-col bg-[var(--surface-1)]">
      <div className="flex h-16 items-center justify-between border-b border-[var(--border-subtle)] px-4">
        <div
          className="flex min-w-0 items-center gap-2.5"
          title={versionBadge ? `${t("sidebar.versionTitle")}: ${versionBadge}` : undefined}
        >
          <RustDeckLogo className="h-9 w-9 shrink-0" />
          {(!collapsed || isMobile) && (
            <div className="min-w-0">
              <div className="flex items-baseline gap-2">
                <span className="truncate text-[17px] font-bold tracking-[-0.03em] text-slate-100">
                  RustDeck
                </span>
                {versionBadge && (
                  <span
                    title={t("sidebar.versionTitle")}
                    className="shrink-0 text-[13px] font-medium tabular-nums text-slate-400"
                  >
                    {versionBadge}
                  </span>
                )}
              </div>
              <div className="truncate text-[13px] text-slate-400">
                {t("brand.sidebarSubtitle")}
              </div>
            </div>
          )}
        </div>
        {isMobile ? (
          <button
            type="button"
            onClick={() => setMobileOpen(false)}
            className="flex h-9 w-9 items-center justify-center rounded-lg text-slate-400 transition-colors hover:bg-[var(--surface-2)] hover:text-slate-100"
            aria-label={t("sidebar.close")}
          >
            <X className="h-4 w-4" aria-hidden="true" />
          </button>
        ) : (
          <button
            type="button"
            onClick={toggleCollapsed}
            className="flex h-8 w-8 items-center justify-center rounded-lg text-slate-400 transition-colors hover:bg-[var(--surface-2)] hover:text-slate-100"
            title={collapsed ? t("sidebar.expand") : t("sidebar.collapse")}
            aria-label={collapsed ? t("sidebar.expand") : t("sidebar.collapse")}
            aria-expanded={!collapsed}
          >
            {collapsed ? (
              <PanelLeftOpen className="h-4 w-4" aria-hidden="true" />
            ) : (
              <PanelLeftClose className="h-4 w-4" aria-hidden="true" />
            )}
          </button>
        )}
      </div>

      <nav className="sidebar-scroll flex-1 space-y-0.5 overflow-y-auto px-2.5 py-3" aria-label="Main">
        {visibleItems.map((item) => {
          const Icon = item.icon;
          const label = t(item.labelKey);
          const isActive = activePage === item.id;
          const showTwoFaAlert = item.id === "security" && !user.totp_enabled;
          const href = PAGE_TO_PATH[item.id];
          return (
            <a
              key={item.id}
              href={href}
              onClick={(e) => {
                if (e.metaKey || e.ctrlKey || e.shiftKey || e.altKey || e.button !== 0) {
                  return;
                }
                e.preventDefault();
                onNavigate(item.id);
                setMobileOpen(false);
              }}
              aria-current={isActive ? "page" : undefined}
              aria-label={collapsed && !isMobile ? label : undefined}
              title={collapsed && !isMobile ? label : undefined}
              className={`group relative flex w-full items-center gap-3 rounded-lg px-3 py-2 text-sm transition-colors ${
                isActive
                  ? "bg-[var(--surface-2)] font-semibold text-slate-100"
                  : "font-medium text-slate-400 hover:bg-[var(--surface-2)]/70 hover:text-slate-100"
              }`}
            >
              {isActive && (
                <span
                  aria-hidden="true"
                  className="absolute top-2 bottom-2 left-0 w-[2.5px] rounded-r-full bg-[var(--brand-solid)]"
                />
              )}
              <span className="relative shrink-0">
                <Icon
                  className={`h-4 w-4 transition-colors ${
                    isActive
                      ? "text-[var(--brand-ink)]"
                      : showTwoFaAlert
                        ? "text-amber-400"
                        : "text-slate-500 group-hover:text-slate-300"
                  }`}
                  aria-hidden="true"
                />
                {showTwoFaAlert && collapsed && !isMobile && (
                  <span className="absolute -top-0.5 -right-0.5 h-2 w-2 rounded-full bg-amber-400 ring-2 ring-[var(--surface-1)]" />
                )}
              </span>
              {(!collapsed || isMobile) && (
                <>
                  <span className="truncate">{label}</span>
                  {showTwoFaAlert && (
                    <span
                      title={t("sidebar.twoFaAlertTitle")}
                      className="ml-auto h-1.5 w-1.5 shrink-0 rounded-full bg-amber-400"
                    />
                  )}
                  {item.id === "devices" && activeConnCount > 0 && (
                    <span className="ml-auto inline-flex items-center gap-1.5 text-[13px] font-semibold tabular-nums text-cyan-300">
                      <span className="h-1.5 w-1.5 rounded-full bg-cyan-400 animate-live-dot" />
                      {activeConnCount}
                    </span>
                  )}
                </>
              )}
            </a>
          );
        })}
      </nav>

      {/* Mobile-only Preferences & Status controls moved out of crowded mobile header */}
      {isMobile && (
        <div className="space-y-2.5 border-t border-[var(--border-subtle)] px-3 py-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <LanguageToggle />
            <ThemeToggle />
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() => {
                onNavigate("security");
                setMobileOpen(false);
              }}
              className={`inline-flex flex-1 items-center justify-center gap-1.5 rounded-lg border px-2.5 py-2 text-[13px] font-medium whitespace-nowrap transition-colors ${
                user.totp_enabled
                  ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-300"
                  : "border-amber-500/40 bg-amber-500/12 text-amber-300"
              }`}
            >
              {user.totp_enabled ? (
                <ShieldCheck className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              ) : (
                <ShieldAlert className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
              )}
              <span>
                {user.totp_enabled ? t("sidebar.twoFaProtected") : t("sidebar.twoFaOff")}
              </span>
            </button>
            <button
              type="button"
              onClick={onToggleAutoRefresh}
              aria-pressed={autoRefresh}
              className={`inline-flex flex-1 items-center justify-center gap-1.5 rounded-lg border px-2.5 py-2 text-[13px] font-medium whitespace-nowrap transition-colors ${
                autoRefresh
                  ? "border-emerald-500/30 bg-emerald-500/10 text-emerald-300"
                  : "border-[var(--border-subtle)] bg-[var(--surface-2)] text-slate-400"
              }`}
            >
              <span
                className={`h-1.5 w-1.5 rounded-full ${
                  autoRefresh ? "bg-emerald-400 animate-online-dot" : "bg-slate-600"
                }`}
              />
              <span>
                {autoRefresh && sseConnected
                  ? t("sidebar.liveSyncLabel")
                  : t("sidebar.autoRefreshLabel")}
              </span>
            </button>
          </div>
        </div>
      )}

      <div className="border-t border-[var(--border-subtle)] px-3 py-3">
        <div
          className={`flex items-center gap-2.5 px-1 py-1 ${
            collapsed && !isMobile ? "justify-center" : ""
          }`}
        >
          <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-[var(--border-strong)] bg-[var(--surface-2)] text-[13px] font-semibold text-slate-200 uppercase">
            {(user.display_name || user.name).slice(0, 2)}
          </div>
          {(!collapsed || isMobile) && (
            <div className="min-w-0 flex-1">
              <div className="flex items-baseline gap-1.5">
                <span className="truncate text-sm font-semibold text-slate-100">
                  {user.display_name || user.name}
                </span>
                {user.is_admin && (
                  <span className="shrink-0 text-[13px] text-[var(--brand-ink)]">
                    {t("common.admin")}
                  </span>
                )}
              </div>
              <div className="truncate font-mono text-[13px] text-slate-400">
                @{user.name}
              </div>
            </div>
          )}
        </div>

        <div
          className={`mt-2.5 flex gap-1.5 ${
            collapsed && !isMobile ? "flex-col" : "flex-row"
          }`}
        >
          <button
            type="button"
            onClick={() => {
              setMobileOpen(false);
              onOpenChangePassword();
            }}
            title={t("sidebar.changePasswordTitle")}
            aria-label={t("sidebar.changePasswordTitle")}
            className="flex min-h-[34px] flex-1 items-center justify-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-2)]/70 px-2.5 py-1.5 text-[13px] font-medium text-slate-300 transition-colors hover:bg-[var(--surface-3)] hover:text-slate-100"
          >
            <KeyRound className="h-3.5 w-3.5" aria-hidden="true" />
            {(!collapsed || isMobile) && <span>{t("sidebar.changePasswordShort")}</span>}
          </button>
          <button
            type="button"
            disabled={loggingOut}
            onClick={() => {
              setMobileOpen(false);
              onLogout();
            }}
            title={t("sidebar.logoutTitle")}
            aria-label={t("sidebar.logoutTitle")}
            className="flex min-h-[34px] flex-1 items-center justify-center gap-1.5 rounded-lg border border-transparent px-2.5 py-1.5 text-[13px] font-medium text-rose-300 transition-colors hover:border-rose-500/30 hover:bg-rose-500/12 disabled:opacity-50"
          >
            <LogOut className="h-3.5 w-3.5" aria-hidden="true" />
            {(!collapsed || isMobile) && <span>{t("sidebar.logoutShort")}</span>}
          </button>
        </div>

        {collapsed && !isMobile && versionBadge && (
          <div
            title={`${t("sidebar.versionTitle")}: ${versionBadge}`}
            className="mt-2 text-center font-mono text-[12px] text-slate-400 tabular-nums"
          >
            {versionBadge}
          </div>
        )}
      </div>
    </div>
  );

  return (
    <div className="console-bg flex min-h-dvh text-slate-100">
      <a
        href="#main-content"
        className="sr-only fixed top-3 left-3 z-[100] rounded-lg bg-blue-600 px-3 py-2 text-xs font-semibold text-white shadow-lg focus:not-sr-only"
      >
        {t("sidebar.skipToContent")}
      </a>

      {/* Desktop Sidebar */}
      <aside
        className={`hidden shrink-0 border-r border-[var(--border-subtle)] transition-[width] duration-200 lg:block ${
          collapsed ? "w-[74px]" : "w-60"
        }`}
      >
        <div className="sticky top-0 h-dvh">{renderSidebarBody(false)}</div>
      </aside>

      {/* Mobile Drawer */}
      {mobileOpen && (
        <div
          className="modal-scrim fixed inset-0 z-50 flex backdrop-blur-sm lg:hidden"
          onMouseDown={(e) => {
            if (e.target === e.currentTarget) setMobileOpen(false);
          }}
        >
          <aside
            ref={drawerRef}
            role="dialog"
            aria-modal="true"
            aria-label={t("sidebar.openMenu")}
            className="h-full w-72 max-w-[85vw] border-r border-[var(--border-strong)] shadow-2xl"
          >
            {renderSidebarBody(true)}
          </aside>
        </div>
      )}

      {/* Main content */}
      <div className="flex min-w-0 flex-1 flex-col">
        <header className="sticky top-0 z-30 flex h-16 items-center justify-between gap-3 border-b border-[var(--border-subtle)] bg-[var(--surface-0)]/88 px-4 backdrop-blur-xl sm:px-6">
          <div className="flex min-w-0 flex-1 items-center gap-3">
            <button
              type="button"
              onClick={() => setMobileOpen(true)}
              className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-1)] text-slate-300 lg:hidden"
              aria-label={t("sidebar.openMenu")}
              aria-expanded={mobileOpen}
            >
              <Menu className="h-4 w-4" aria-hidden="true" />
            </button>
            <div className="flex min-w-0 flex-1 items-baseline gap-3">
              <h1 className="truncate text-[19px] font-semibold tracking-[-0.025em] text-slate-100 sm:text-[20px]">
                {t(currentMetaKeys.titleKey)}
              </h1>
              <p className="hidden truncate text-[13px] text-slate-400 2xl:block">
                {t(currentMetaKeys.descKey)}
              </p>
            </div>
          </div>

          <div className="flex shrink-0 items-center gap-2">
            {syncError && (
              <button
                type="button"
                onClick={onManualRefresh}
                className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/40 bg-amber-500/12 px-2.5 py-1.5 text-[13px] font-medium text-amber-300 transition-colors hover:bg-amber-500/20"
                title={t("api.refreshFailed")}
              >
                <AlertTriangle className="h-3.5 w-3.5 shrink-0" aria-hidden="true" />
                <span className="hidden md:inline">{t("sidebar.syncDegraded")}</span>
                <span className="underline">{t("sidebar.retry")}</span>
              </button>
            )}

            <button
              type="button"
              onClick={onOpenCommandPalette}
              title={t("sidebar.quickSearchTitle")}
              aria-label={t("sidebar.quickSearchTitle")}
              className="inline-flex h-9 items-center justify-center gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-1)] px-3 text-[13px] text-slate-400 transition-colors hover:border-[var(--border-strong)] hover:text-slate-100"
            >
              <Search className="h-3.5 w-3.5 text-slate-400" aria-hidden="true" />
              <span className="hidden xl:inline">{t("sidebar.quickSearchPlaceholder")}</span>
              <kbd className="hidden rounded border border-[var(--border-subtle)] bg-[var(--surface-2)] px-1.5 py-0.5 font-mono text-[13px] leading-none text-slate-400 sm:inline">
                {isMac ? "⌘K" : "Ctrl K"}
              </kbd>
            </button>

            <div className="hidden items-center gap-2 lg:flex">
              <div className="inline-flex items-center gap-1.5">
                <LanguageToggle />
                <ThemeToggle />
              </div>

              <span className="h-4 w-px bg-[var(--border-subtle)]" aria-hidden="true" />

              <button
                type="button"
                onClick={() => onNavigate("security")}
                title={
                  user.totp_enabled
                    ? t("sidebar.twoFaProtectedTitle")
                    : t("sidebar.twoFaOffTitle")
                }
                className={`inline-flex h-9 items-center gap-1.5 rounded-lg px-2.5 text-[13px] font-medium whitespace-nowrap transition-colors ${
                  user.totp_enabled
                    ? "text-emerald-300 hover:bg-emerald-500/10"
                    : "text-amber-300 hover:bg-amber-500/12"
                }`}
              >
                {user.totp_enabled ? (
                  <>
                    <ShieldCheck className="h-4 w-4 shrink-0" aria-hidden="true" />
                    <span className="hidden xl:inline">{t("sidebar.twoFaProtected")}</span>
                  </>
                ) : (
                  <>
                    <ShieldAlert className="h-4 w-4 shrink-0" aria-hidden="true" />
                    <span>{t("sidebar.twoFaOff")}</span>
                  </>
                )}
              </button>

              <button
                type="button"
                onClick={handleCopyOrigin}
                title={t("sidebar.copyOriginTitle")}
                aria-label={t("sidebar.copyOriginTitle")}
                className="hidden h-9 items-center gap-1.5 rounded-lg px-2.5 font-mono text-[13px] text-slate-400 transition-colors hover:bg-[var(--surface-2)] hover:text-slate-100 2xl:inline-flex"
              >
                <Globe className="h-3.5 w-3.5 text-slate-500" aria-hidden="true" />
                <span className="max-w-[180px] truncate">{origin}</span>
                <Copy className="h-3 w-3 text-slate-500" aria-hidden="true" />
              </button>

              <span className="h-4 w-px bg-[var(--border-subtle)]" aria-hidden="true" />

              <button
                type="button"
                onClick={onToggleAutoRefresh}
                aria-pressed={autoRefresh}
                title={
                  lastUpdatedAt
                    ? `${autoRefresh && sseConnected ? t("sidebar.liveSyncTitle") : t("sidebar.autoRefreshTitle")} · ${t("sidebar.lastUpdated", { time: formatClock(lastUpdatedAt) })}`
                    : autoRefresh && sseConnected
                      ? t("sidebar.liveSyncTitle")
                      : t("sidebar.autoRefreshTitle")
                }
                className={`inline-flex h-9 items-center gap-2 rounded-lg px-2.5 text-[13px] font-medium whitespace-nowrap transition-colors ${
                  autoRefresh
                    ? "text-emerald-300 hover:bg-[var(--surface-2)]"
                    : "text-slate-400 hover:bg-[var(--surface-2)] hover:text-slate-200"
                }`}
              >
                <span
                  className={`h-2 w-2 rounded-full ${
                    autoRefresh ? "bg-emerald-400 animate-online-dot" : "bg-slate-600"
                  }`}
                />
                <span>
                  {autoRefresh && sseConnected
                    ? t("sidebar.liveSyncLabel")
                    : t("sidebar.autoRefreshLabel")}
                </span>
              </button>
            </div>

            <button
              type="button"
              onClick={onManualRefresh}
              disabled={refreshing}
              title={
                lastUpdatedAt
                  ? `${t("sidebar.manualRefreshTitle")} (${t("sidebar.lastUpdated", { time: formatClock(lastUpdatedAt) })})`
                  : t("sidebar.manualRefreshTitle")
              }
              aria-label={t("sidebar.manualRefreshTitle")}
              className="inline-flex h-9 items-center justify-center gap-1.5 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-1)] px-3 text-[13px] font-medium whitespace-nowrap text-slate-200 transition-colors hover:border-[var(--border-strong)] hover:bg-[var(--surface-2)] disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${refreshing ? "animate-spin text-[var(--brand-ink)]" : ""}`}
                aria-hidden="true"
              />
              <span className="hidden sm:inline">{t("common.refresh")}</span>
            </button>
          </div>
        </header>

        <main
          id="main-content"
          tabIndex={-1}
          className="console-main-view mx-auto w-full max-w-[1440px] flex-1 p-4 outline-none sm:p-6"
        >
          {children}
        </main>
      </div>
    </div>
  );
}
