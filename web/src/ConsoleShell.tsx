import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { Loader2 } from "lucide-react";
import { listAddressBooks } from "./api/addressbook";
import { getSetupStatus, logout } from "./api/auth";
import {
  clearStoredToken,
  getStoredToken,
  setStoredToken,
  setUnauthorizedHandler,
} from "./api/client";
import { listActiveConns, listDevices } from "./api/devices";
import { subscribeConsoleEvents } from "./api/events";
import { listGroups } from "./api/groups";
import { checkForUpdates, getOverview } from "./api/overview";
import { listStrategies } from "./api/strategies";
import type {
  ActiveConnection,
  AddressBook,
  Device,
  DeviceGroup,
  OverviewResponse,
  Strategy,
  UpdateCheckResponse,
  User,
} from "./api/types";
import { listUsers } from "./api/users";
import { ChangePasswordModal } from "./components/ChangePasswordModal";
import { CommandPalette } from "./components/CommandPalette";
import {
  PAGE_TITLE_KEYS,
  PAGE_TO_PATH,
  PATH_TO_PAGE,
  type NavNavigate,
  type NavPageId,
} from "./components/navConfig";
import { hasOpenOverlay } from "./components/overlayManager";
import { SidebarLayout } from "./components/SidebarLayout";
import { useToast } from "./components/ToastProvider";
import { useI18n } from "./i18n";
import { readStorage, writeStorage } from "./utils/storage";

const AddressBooksPage = lazy(() =>
  import("./pages/AddressBooksPage").then((m) => ({ default: m.AddressBooksPage })),
);
const AuditsPage = lazy(() =>
  import("./pages/AuditsPage").then((m) => ({ default: m.AuditsPage })),
);
const DashboardPage = lazy(() =>
  import("./pages/DashboardPage").then((m) => ({ default: m.DashboardPage })),
);
const DevicesPage = lazy(() =>
  import("./pages/DevicesPage").then((m) => ({ default: m.DevicesPage })),
);
const FirstRunSetupPage = lazy(() =>
  import("./pages/FirstRunSetupPage").then((m) => ({ default: m.FirstRunSetupPage })),
);
const GroupsPage = lazy(() =>
  import("./pages/GroupsPage").then((m) => ({ default: m.GroupsPage })),
);
const LoginPage = lazy(() =>
  import("./pages/LoginPage").then((m) => ({ default: m.LoginPage })),
);
const SecurityPage = lazy(() =>
  import("./pages/SecurityPage").then((m) => ({ default: m.SecurityPage })),
);
const SetupPage = lazy(() =>
  import("./pages/SetupPage").then((m) => ({ default: m.SetupPage })),
);
const StrategiesPage = lazy(() =>
  import("./pages/StrategiesPage").then((m) => ({ default: m.StrategiesPage })),
);
const SystemPage = lazy(() =>
  import("./pages/SystemPage").then((m) => ({ default: m.SystemPage })),
);
const UsersPage = lazy(() =>
  import("./pages/UsersPage").then((m) => ({ default: m.UsersPage })),
);

const AUTO_REFRESH_KEY = "rustdeck_auto_refresh";

function resolvePageFromPath(pathname: string): NavPageId {
  const clean = pathname.replace(/\/+$/, "") || "/";
  return PATH_TO_PAGE[clean] ?? "dashboard";
}

function PageFallback() {
  return (
    <div
      role="status"
      className="flex min-h-[260px] items-center justify-center text-slate-400"
    >
      <Loader2 className="h-5 w-5 animate-spin text-blue-400" aria-hidden="true" />
      <span className="sr-only">Loading...</span>
    </div>
  );
}

export default function ConsoleShell() {
  const { showToast } = useToast();
  const { t } = useI18n();

  const tRef = useRef(t);
  tRef.current = t;
  const showToastRef = useRef(showToast);
  showToastRef.current = showToast;

  // Monotonically incremented on login, logout, and 401 so stale in-flight
  // fetchAllData responses never resurrect a cleared session.
  const sessionGenRef = useRef(0);
  // Monotonically incremented per fetchAllData call so slower background polls
  // never overwrite fresher post-mutation refreshes.
  const fetchSeqRef = useRef(0);
  const inFlightRef = useRef(false);
  const lastFetchedMsRef = useRef(0);

  const [bootstrapping, setBootstrapping] = useState(true);
  const [initialDataLoaded, setInitialDataLoaded] = useState(false);
  const [needsSetup, setNeedsSetup] = useState(false);
  const [user, setUser] = useState<User | null>(null);
  const [activePage, setActivePage] = useState<NavPageId>(() =>
    resolvePageFromPath(window.location.pathname),
  );
  const [navSeq, setNavSeq] = useState(0);
  const [autoRefresh, setAutoRefresh] = useState<boolean>(() =>
    readStorage(AUTO_REFRESH_KEY, true),
  );
  const [manualRefreshing, setManualRefreshing] = useState(false);
  const [refreshTick, setRefreshTick] = useState(0);
  const [lastUpdatedAt, setLastUpdatedAt] = useState<number | null>(null);
  const [syncError, setSyncError] = useState(false);
  const [loggingOut, setLoggingOut] = useState(false);
  const [changePwdOpen, setChangePwdOpen] = useState(false);
  const [cmdPaletteOpen, setCmdPaletteOpen] = useState(false);

  const [overview, setOverview] = useState<OverviewResponse | null>(null);
  const [updateInfo, setUpdateInfo] = useState<UpdateCheckResponse | null>(null);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [sseConnected, setSseConnected] = useState(false);
  const [devices, setDevices] = useState<Device[]>([]);
  const [activeConns, setActiveConns] = useState<ActiveConnection[]>([]);
  const [addressBooks, setAddressBooks] = useState<AddressBook[]>([]);
  const [groups, setGroups] = useState<DeviceGroup[]>([]);
  const [strategies, setStrategies] = useState<Strategy[]>([]);
  const [users, setUsers] = useState<User[]>([]);

  const clearSessionState = useCallback(() => {
    sessionGenRef.current += 1;
    fetchSeqRef.current += 1;
    inFlightRef.current = false;
    clearStoredToken();
    setUser(null);
    setInitialDataLoaded(false);
    setOverview(null);
    setUpdateInfo(null);
    setSseConnected(false);
    setDevices([]);
    setActiveConns([]);
    setAddressBooks([]);
    setGroups([]);
    setStrategies([]);
    setUsers([]);
    setLastUpdatedAt(null);
    setSyncError(false);
  }, []);

  useEffect(() => {
    setUnauthorizedHandler(() => {
      clearSessionState();
      showToastRef.current(tRef.current("api.sessionExpired"), "warning");
    });
    return () => setUnauthorizedHandler(null);
  }, [clearSessionState]);

  useEffect(() => {
    const onPopState = () => {
      setActivePage(resolvePageFromPath(window.location.pathname));
      setNavSeq((s) => s + 1);
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  const navigate = useCallback<NavNavigate>((page, params) => {
    const basePath = PAGE_TO_PATH[page];
    const qs = new URLSearchParams();
    if (params) {
      for (const [k, v] of Object.entries(params)) {
        if (v != null && String(v).trim() !== "") {
          qs.set(k, String(v).trim());
        }
      }
    }
    const queryStr = qs.toString();
    const targetUrl = queryStr ? `${basePath}?${queryStr}` : basePath;
    const currentUrl = `${window.location.pathname}${window.location.search}`;
    const isCrossPage = resolvePageFromPath(window.location.pathname) !== page;
    if (currentUrl !== targetUrl) {
      window.history.pushState(null, "", targetUrl);
    }

    const commitUpdate = () => {
      setActivePage(page);
      setNavSeq((s) => s + 1);
    };

    const focusMain = () => {
      window.scrollTo({ top: 0 });
      if (isCrossPage) {
        document.getElementById("main-content")?.focus({ preventScroll: true });
      }
    };

    const reducedMotion =
      typeof window !== "undefined" &&
      window.matchMedia?.("(prefers-reduced-motion: reduce)").matches;
    const startViewTransition = (
      document as Document & {
        startViewTransition?: (cb: () => void) => { finished: Promise<void> };
      }
    ).startViewTransition;

    if (isCrossPage && typeof startViewTransition === "function" && !reducedMotion) {
      const vt = startViewTransition.call(document, () => {
        flushSync(commitUpdate);
      });
      vt.finished.finally(focusMain);
    } else {
      commitUpdate();
      focusMain();
    }
  }, []);

  const toggleAutoRefresh = useCallback(() => {
    setAutoRefresh((prev) => {
      const next = !prev;
      writeStorage(AUTO_REFRESH_KEY, next);
      return next;
    });
  }, []);

  const fetchAllData = useCallback(async (mode: "silent" | "manual" | "mutation" = "silent") => {
    if (!getStoredToken()) return;
    // Skip overlapping background polls while another fetch is already in flight
    if (mode === "silent" && inFlightRef.current) return;

    const gen = sessionGenRef.current;
    const seq = ++fetchSeqRef.current;
    inFlightRef.current = true;
    if (mode === "manual") setManualRefreshing(true);

    try {
      const results = await Promise.allSettled([
        getOverview(),
        listDevices(),
        listActiveConns(),
        listAddressBooks(),
        listGroups(),
        listStrategies(),
        listUsers(),
      ]);

      // Discard results if session changed or a newer fetch superseded this one
      if (gen !== sessionGenRef.current || seq !== fetchSeqRef.current || !getStoredToken()) {
        return;
      }

      const [ovRes, devRes, connRes, abRes, grpRes, stratRes, usrRes] = results;
      let anyFailed = false;
      let firstError: unknown = null;

      if (ovRes.status === "fulfilled") {
        setOverview(ovRes.value);
        setUser(ovRes.value.user);
      } else {
        anyFailed = true;
        firstError ??= ovRes.reason;
      }
      if (devRes.status === "fulfilled") setDevices(devRes.value);
      else {
        anyFailed = true;
        firstError ??= devRes.reason;
      }
      if (connRes.status === "fulfilled") setActiveConns(connRes.value);
      else {
        anyFailed = true;
        firstError ??= connRes.reason;
      }
      if (abRes.status === "fulfilled") setAddressBooks(abRes.value);
      else {
        anyFailed = true;
        firstError ??= abRes.reason;
      }
      if (grpRes.status === "fulfilled") setGroups(grpRes.value);
      else {
        anyFailed = true;
        firstError ??= grpRes.reason;
      }
      if (stratRes.status === "fulfilled") setStrategies(stratRes.value);
      else {
        anyFailed = true;
        firstError ??= stratRes.reason;
      }
      if (usrRes.status === "fulfilled") setUsers(usrRes.value);
      else {
        anyFailed = true;
        firstError ??= usrRes.reason;
      }

      const now = Date.now();
      lastFetchedMsRef.current = now;
      if (!anyFailed) {
        setLastUpdatedAt(now);
        setSyncError(false);
      } else {
        setSyncError(true);
        if (mode === "manual") {
          showToastRef.current(
            firstError instanceof Error ? firstError.message : tRef.current("api.refreshFailed"),
            "error",
          );
        }
      }
      setInitialDataLoaded(true);
      setRefreshTick((tick) => tick + 1);
    } finally {
      if (seq === fetchSeqRef.current) {
        inFlightRef.current = false;
        if (mode === "manual") setManualRefreshing(false);
      }
    }
  }, []);

  // Initial session bootstrap & first-run setup detection
  useEffect(() => {
    let active = true;
    const init = async () => {
      try {
        // Handle Web OIDC callback token/error delivered strictly in URL fragment (#)
        if (window.location.hash && window.location.hash.length > 1) {
          const hashParams = new URLSearchParams(window.location.hash.slice(1));
          const oidcToken = hashParams.get("oidc_token");
          const oidcError = hashParams.get("oidc_error");
          if (oidcToken || oidcError) {
            window.history.replaceState(
              null,
              "",
              `${window.location.pathname}${window.location.search}`,
            );
            if (oidcToken) {
              setStoredToken(oidcToken);
            } else if (oidcError) {
              showToastRef.current(oidcError, "error");
            }
          }
        }

        const token = getStoredToken();
        if (token) {
          await fetchAllData("mutation");
        }
        if (!getStoredToken()) {
          try {
            const status = await getSetupStatus();
            if (active) setNeedsSetup(!status.initialized);
          } catch {
            // Fall back to LoginPage if status endpoint is unreachable
          }
        }
      } finally {
        if (active) setBootstrapping(false);
      }
    };
    void init();
    return () => {
      active = false;
    };
  }, [fetchAllData]);

  // Global Ctrl+K / Cmd+K shortcut for Command Palette (suppressed when another modal is open)
  useEffect(() => {
    if (!user) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        if (!cmdPaletteOpen && hasOpenOverlay()) return;
        e.preventDefault();
        setCmdPaletteOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [user, cmdPaletteOpen]);

  // Real-time SSE event stream (instant updates on device/session/relay changes)
  useEffect(() => {
    if (!user || !autoRefresh) {
      setSseConnected(false);
      return;
    }
    let debounceTimer: number | null = null;
    const unsubscribe = subscribeConsoleEvents({
      onStatusChange: (connected) => setSseConnected(connected),
      onEvent: (kind) => {
        if (kind === "hello") return;
        if (document.visibilityState !== "visible") return;
        if (debounceTimer !== null) window.clearTimeout(debounceTimer);
        debounceTimer = window.setTimeout(() => {
          debounceTimer = null;
          void fetchAllData("silent");
        }, 250);
      },
    });
    return () => {
      if (debounceTimer !== null) window.clearTimeout(debounceTimer);
      unsubscribe();
    };
  }, [user, autoRefresh, fetchAllData]);

  // Safety background poll (60s when SSE is live, 15s fallback when disconnected) + tab resume refresh
  useEffect(() => {
    if (!user || !autoRefresh) return;
    const intervalMs = sseConnected ? 60_000 : 15_000;
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") {
        void fetchAllData("silent");
      }
    }, intervalMs);
    const onVisibility = () => {
      if (
        document.visibilityState === "visible" &&
        Date.now() - lastFetchedMsRef.current >= 15_000
      ) {
        void fetchAllData("silent");
      }
    };
    document.addEventListener("visibilitychange", onVisibility);
    return () => {
      window.clearInterval(id);
      document.removeEventListener("visibilitychange", onVisibility);
    };
  }, [user, autoRefresh, sseConnected, fetchAllData]);

  // Optional non-blocking admin check for newer GitHub releases
  const handleCheckUpdates = useCallback(async (force = false) => {
    setCheckingUpdates(true);
    try {
      const info = await checkForUpdates(force);
      setUpdateInfo(info);
      if (force) {
        if (!info.enabled) {
          showToastRef.current(tRef.current("dashboard.update.disabledToast"), "info");
        } else if (info.offline) {
          showToastRef.current(tRef.current("dashboard.update.offlineToast"), "warning");
        } else if (info.update_available && info.latest_version) {
          showToastRef.current(
            tRef.current("dashboard.update.availableToast", {
              version: `v${info.latest_version}`,
            }),
            "info",
          );
        } else {
          showToastRef.current(tRef.current("dashboard.update.upToDateToast"), "success");
        }
      }
    } catch {
      if (force) {
        showToastRef.current(tRef.current("dashboard.update.offlineToast"), "warning");
      }
    } finally {
      setCheckingUpdates(false);
    }
  }, []);

  useEffect(() => {
    if (!user?.is_admin) {
      setUpdateInfo(null);
      return;
    }
    void handleCheckUpdates(false);
  }, [user?.id, user?.is_admin, handleCheckUpdates]);

  const effectivePage: NavPageId =
    user && (activePage === "users" || activePage === "system") && !user.is_admin
      ? "dashboard"
      : activePage;

  // Normalize unknown or unauthorized URLs back to their resolved path
  useEffect(() => {
    if (!user) return;
    const expectedPath = PAGE_TO_PATH[effectivePage];
    const cleanCurrent = window.location.pathname.replace(/\/+$/, "") || "/";
    if (
      cleanCurrent !== expectedPath &&
      !(effectivePage === "dashboard" && cleanCurrent === "/dashboard")
    ) {
      window.history.replaceState(null, "", expectedPath);
    }
  }, [user, effectivePage]);

  // Keep browser document.title synced with active console page & locale
  useEffect(() => {
    if (!user) {
      document.title = t("brand.documentTitle");
      return;
    }
    const pageTitle = t(PAGE_TITLE_KEYS[effectivePage].titleKey);
    document.title = `${pageTitle} — RustDeck`;
  }, [user, effectivePage, t]);

  const handleAuthenticated = async (token: string, authedUser: User) => {
    sessionGenRef.current += 1;
    setNeedsSetup(false);
    setInitialDataLoaded(false);
    setStoredToken(token);
    setUser(authedUser);
    showToast(
      t("auth.welcomeBack", { name: authedUser.display_name || authedUser.name }),
      "success",
    );
    await fetchAllData("mutation");
  };

  const handleInitialSetupComplete = async (token: string, authedUser: User) => {
    sessionGenRef.current += 1;
    setNeedsSetup(false);
    setInitialDataLoaded(false);
    setStoredToken(token);
    setUser(authedUser);
    showToast(
      t("firstRun.successToast", {
        name: authedUser.display_name || authedUser.name,
      }),
      "success",
    );
    await fetchAllData("mutation");
  };

  const handleLogout = async () => {
    if (loggingOut) return;
    setLoggingOut(true);
    sessionGenRef.current += 1;
    try {
      await logout();
    } catch {
      // Clear local session regardless of network failure
    } finally {
      setLoggingOut(false);
    }
    clearSessionState();
    showToast(t("auth.loggedOut"), "info");
  };

  if (bootstrapping) {
    return (
      <div
        role="status"
        className="console-bg flex min-h-dvh items-center justify-center text-slate-300"
      >
        <div className="flex items-center gap-2.5 text-sm">
          <Loader2 className="h-5 w-5 animate-spin text-blue-400" aria-hidden="true" />
          <span>{t("common.loadingConsole")}</span>
        </div>
      </div>
    );
  }

  if (!user) {
    return (
      <Suspense fallback={<PageFallback />}>
        {needsSetup ? (
          <FirstRunSetupPage
            onInitialized={handleInitialSetupComplete}
            onAlreadyInitialized={() => setNeedsSetup(false)}
          />
        ) : (
          <LoginPage onAuthenticated={handleAuthenticated} />
        )}
      </Suspense>
    );
  }

  const webRemoteEnabled = overview?.server_info?.web_remote_enabled !== false;

  return (
    <>
      <SidebarLayout
        user={user}
        activePage={effectivePage}
        onNavigate={navigate}
        autoRefresh={autoRefresh}
        sseConnected={sseConnected}
        onToggleAutoRefresh={toggleAutoRefresh}
        refreshing={manualRefreshing}
        onManualRefresh={() => void fetchAllData("manual")}
        onOpenCommandPalette={() => setCmdPaletteOpen(true)}
        onOpenChangePassword={() => setChangePwdOpen(true)}
        onLogout={() => void handleLogout()}
        loggingOut={loggingOut}
        activeConnCount={activeConns.length}
        serverVersion={overview?.server_info?.version}
        lastUpdatedAt={lastUpdatedAt}
        syncError={syncError}
      >
        <Suspense fallback={<PageFallback />}>
          {effectivePage === "dashboard" && (
            <DashboardPage
              overview={overview}
              updateInfo={updateInfo}
              checkingUpdates={checkingUpdates}
              onCheckUpdates={() => void handleCheckUpdates(true)}
              devices={devices}
              activeConns={activeConns}
              initialLoading={!initialDataLoaded}
              onNavigate={navigate}
              onRefresh={() => fetchAllData("mutation")}
            />
          )}
          {effectivePage === "devices" && (
            <DevicesPage
              currentUser={user}
              devices={devices}
              activeConns={activeConns}
              users={users}
              groups={groups}
              strategies={strategies}
              addressBooks={addressBooks}
              webRemoteEnabled={webRemoteEnabled}
              initialLoading={!initialDataLoaded}
              navSeq={navSeq}
              onNavigate={navigate}
              onRefresh={() => fetchAllData("mutation")}
            />
          )}
          {effectivePage === "address-books" && (
            <AddressBooksPage
              currentUser={user}
              addressBooks={addressBooks}
              devices={devices}
              users={users}
              webRemoteEnabled={webRemoteEnabled}
              refreshTick={refreshTick}
              onNavigate={navigate}
              onRefreshList={() => fetchAllData("mutation")}
            />
          )}
          {effectivePage === "groups" && (
            <GroupsPage
              currentUser={user}
              groups={groups}
              users={users}
              strategies={strategies}
              onNavigate={navigate}
              onRefresh={() => fetchAllData("mutation")}
            />
          )}
          {effectivePage === "strategies" && (
            <StrategiesPage
              currentUser={user}
              strategies={strategies}
              onlineTimeoutSecs={overview?.server_info?.online_timeout_secs}
              onRefresh={() => fetchAllData("mutation")}
            />
          )}
          {effectivePage === "security" && (
            <SecurityPage
              currentUser={user}
              refreshTick={refreshTick}
              onUserUpdated={() => fetchAllData("mutation")}
            />
          )}
          {effectivePage === "users" && (
            <UsersPage
              currentUser={user}
              users={users}
              onRefresh={() => fetchAllData("mutation")}
            />
          )}
          {effectivePage === "audits" && (
            <AuditsPage
              refreshTick={refreshTick}
              navSeq={navSeq}
              onNavigate={navigate}
            />
          )}
          {effectivePage === "system" && (
            <SystemPage
              refreshTick={refreshTick}
              onBackupImported={() => fetchAllData("mutation")}
            />
          )}
          {effectivePage === "setup" && (
            <SetupPage serverInfo={overview?.server_info} />
          )}
        </Suspense>
      </SidebarLayout>

      <ChangePasswordModal
        open={changePwdOpen}
        onClose={() => setChangePwdOpen(false)}
      />

      <CommandPalette
        open={cmdPaletteOpen}
        onClose={() => setCmdPaletteOpen(false)}
        user={user}
        devices={devices}
        webRemoteEnabled={webRemoteEnabled}
        autoRefresh={autoRefresh}
        onNavigate={(page) => navigate(page)}
        onJumpToDevice={(dev) => navigate("devices", { q: dev.id })}
        onOpenChangePassword={() => setChangePwdOpen(true)}
        onManualRefresh={() => void fetchAllData("manual")}
        onToggleAutoRefresh={toggleAutoRefresh}
        onLogout={() => void handleLogout()}
      />
    </>
  );
}
