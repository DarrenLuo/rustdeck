import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { Loader2 } from "lucide-react";
import { listAddressBooks } from "./api/addressbook";
import { getSetupStatus, logout } from "./api/auth";
import {
  clearStoredToken,
  getStoredToken,
  isCurrentSession,
  onSessionStorageChange,
  sessionSnapshot,
  setStoredToken,
  setUnauthorizedHandler,
} from "./api/client";
import { listActiveConns, listDevices } from "./api/devices";
import { subscribeConsoleEvents } from "./api/events";
import { listGroups } from "./api/groups";
import { exchangeWebOidcCode } from "./api/oidc";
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
import { ConfirmProvider } from "./components/ConfirmDialog";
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

  const [sessionGeneration, setSessionGeneration] = useState(() => sessionSnapshot().generation);
  const unsubscribeRef = useRef<(() => void) | null>(null);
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
    unsubscribeRef.current?.();
    setSessionGeneration(sessionSnapshot().generation);
    fetchSeqRef.current += 1;
    inFlightRef.current = false;
    setManualRefreshing(false);
    setCheckingUpdates(false);
    setChangePwdOpen(false);
    setCmdPaletteOpen(false);
    setNeedsSetup(false);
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
    const session = sessionSnapshot();
    if (!session.token) return;
    // Skip overlapping background polls while another fetch is already in flight
    if (mode === "silent" && inFlightRef.current) return;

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
      if (!isCurrentSession(session) || seq !== fetchSeqRef.current) {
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
        setManualRefreshing(false);
      }
    }
  }, []);

  useEffect(() => onSessionStorageChange(() => {
    clearSessionState();
    setBootstrapping(false);
    if (getStoredToken()) void fetchAllData("mutation");
  }), [clearSessionState, fetchAllData]);

  // Reuse the one-time exchange across Strict Mode's effect cleanup/replay.
  const exchangeRef = useRef<ReturnType<typeof exchangeWebOidcCode> | null>(null);
  useEffect(() => {
    let active = true;
    const init = async (hashChange = false) => {
      const session = sessionSnapshot();
      const params = new URLSearchParams(window.location.hash.slice(1));
      if (params.has("oidc_code") || params.has("oidc_error") || params.has("oidc_token")) {
        window.history.replaceState(null, "", window.location.pathname + window.location.search);
        const code = params.get("oidc_code");
        const error = params.get("oidc_error");
        if (error) showToastRef.current(error, "error");
        else if (code && !params.has("oidc_token")) exchangeRef.current = exchangeWebOidcCode(code);
        if (hashChange && (!code || error || params.has("oidc_token"))) return;
      } else if (hashChange) return;
      const exchange = exchangeRef.current;
      if (exchange) {
        try {
          const result = await exchange;
          if (!active || exchange !== exchangeRef.current || !isCurrentSession(session)) return;
          if (typeof result?.access_token !== "string" || !result.access_token || !result.user) {
            throw new Error(tRef.current("api.unauthorized"));
          }
          setStoredToken(result.access_token);
          clearSessionState();
          setUser(result.user);
        } catch (err) {
          if (!active || exchange !== exchangeRef.current || !isCurrentSession(session)) return;
          showToastRef.current(err instanceof Error ? err.message : tRef.current("api.unauthorized"), "error");
        } finally {
          if (active && exchange === exchangeRef.current) exchangeRef.current = null;
        }
      }
      if (getStoredToken()) {
        await fetchAllData("mutation");
      } else {
        try {
          const status = await getSetupStatus();
          if (active && isCurrentSession(session)) setNeedsSetup(!status.initialized);
        } catch {
          // Fall back to login if setup status is unreachable.
        }
      }
    };
    void init().finally(() => {
      if (active) setBootstrapping(false);
    });
    const onHashChange = () => { void init(true); };
    window.addEventListener("hashchange", onHashChange);
    return () => {
      active = false;
      window.removeEventListener("hashchange", onHashChange);
    };
  }, [clearSessionState, fetchAllData]);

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

  const userId = user?.id;
  // Real-time SSE event stream (instant updates on device/session/relay changes)
  useEffect(() => {
    if (userId == null || !autoRefresh) {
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
    unsubscribeRef.current = unsubscribe;
    return () => {
      unsubscribeRef.current = null;
      if (debounceTimer !== null) window.clearTimeout(debounceTimer);
      unsubscribe();
    };
  }, [userId, sessionGeneration, autoRefresh, fetchAllData]);

  // Safety background poll (60s when SSE is live, 15s fallback when disconnected) + tab resume refresh
  useEffect(() => {
    if (userId == null || !autoRefresh) return;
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
  }, [userId, sessionGeneration, autoRefresh, sseConnected, fetchAllData]);

  // Optional non-blocking admin check for newer GitHub releases
  const handleCheckUpdates = useCallback(async (force = false) => {
    const session = sessionSnapshot();
    setCheckingUpdates(true);
    try {
      const info = await checkForUpdates(force);
      if (!isCurrentSession(session)) return;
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
      if (isCurrentSession(session)) setCheckingUpdates(false);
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

  const handleAuthenticated = async (token: string, authedUser: User, firstRun = false) => {
    if (sessionGeneration !== sessionSnapshot().generation) return;
    try {
      setStoredToken(token);
    } catch (err) {
      showToast(err instanceof Error ? err.message : t("api.storageFailed"), "error");
      return;
    }
    clearSessionState();
    setUser(authedUser);
    showToast(
      t(firstRun ? "firstRun.successToast" : "auth.welcomeBack", {
        name: authedUser.display_name || authedUser.name,
      }),
      "success",
    );
    await fetchAllData("mutation");
  };

  const handleLogout = async () => {
    if (loggingOut) return;
    setLoggingOut(true);
    const session = sessionSnapshot();
    try {
      await logout();
    } catch {
      // Clear local session regardless of network failure
    } finally {
      setLoggingOut(false);
    }
    if (!isCurrentSession(session)) return;
    clearStoredToken();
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
            onInitialized={(token, account) => void handleAuthenticated(token, account, true)}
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
    <ConfirmProvider key={sessionGeneration}>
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
    </ConfirmProvider>
  );
}
