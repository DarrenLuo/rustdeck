import { lazy, Suspense, useCallback, useEffect, useEffectEvent, useRef, useState } from "react";
import { flushSync } from "react-dom";
import { Loader2 } from "lucide-react";
import { listAddressBooks } from "./api/addressbook";
import { getSetupStatus } from "./api/auth";
import {
  apiFetch,
  clearStoredToken,
  getStoredToken,
  isCurrentSession,
  onSessionStorageChange,
  sessionSnapshot,
  setStoredToken,
  setUnauthorizedHandler,
} from "./api/client";
import { listActiveConns, listDevices } from "./api/devices";
import { subscribeConsoleEvents, type ConsoleSseKind } from "./api/events";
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

type ConsoleTopic =
  | ConsoleSseKind
  | "addressBooks"
  | "groups"
  | "strategies"
  | "users";

export default function ConsoleShell() {
  const { showToast } = useToast();
  const { t } = useI18n();

  const notifyToast = useEffectEvent(
    (message: string, type: Parameters<typeof showToast>[1] = "info") => {
      showToast(message, type);
    },
  );
  const translateNow = useEffectEvent(
    (...args: Parameters<typeof t>) => t(...args),
  );

  const [sessionGeneration, setSessionGeneration] = useState(() => sessionSnapshot().generation);
  const unsubscribeRef = useRef<(() => void) | null>(null);
  // Monotonically incremented per refresh so slower background polls
  // never overwrite fresher post-mutation refreshes.
  const fetchSeqRef = useRef(0);
  const inFlightRef = useRef(false);
  const replayTopicsRef = useRef<(() => void) | null>(null);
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
  const [auditRefreshTick, setAuditRefreshTick] = useState(0);
  const [relayRefreshTick, setRelayRefreshTick] = useState(0);
  const [lastUpdatedAt, setLastUpdatedAt] = useState<number | null>(null);
  const [syncError, setSyncError] = useState(false);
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
      notifyToast(translateNow("api.sessionExpired"), "warning");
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

  const refreshData = useCallback(async (
    mode: "silent" | "manual" | "mutation",
    topics?: ReadonlySet<ConsoleTopic>,
  ) => {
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
        !topics || topics.has("devices") ? listDevices() : undefined,
        !topics || topics.has("conns") ? listActiveConns() : undefined,
        !topics || topics.has("addressBooks") ? listAddressBooks() : undefined,
        !topics || topics.has("groups") ? listGroups() : undefined,
        !topics || topics.has("strategies") ? listStrategies() : undefined,
        !topics || topics.has("users") ? listUsers() : undefined,
      ]);

      // Discard results if session changed or a newer fetch superseded this one
      if (!isCurrentSession(session) || seq !== fetchSeqRef.current) {
        return;
      }

      const [ovRes, devRes, connRes, abRes, grpRes, stratRes, usrRes] = results;
      if (ovRes.status === "fulfilled") {
        setOverview(ovRes.value);
        setUser(ovRes.value.user);
      }
      if (devRes.status === "fulfilled" && devRes.value) setDevices(devRes.value);
      if (connRes.status === "fulfilled" && connRes.value) setActiveConns(connRes.value);
      if (abRes.status === "fulfilled" && abRes.value) setAddressBooks(abRes.value);
      if (grpRes.status === "fulfilled" && grpRes.value) setGroups(grpRes.value);
      if (stratRes.status === "fulfilled" && stratRes.value) setStrategies(stratRes.value);
      if (usrRes.status === "fulfilled" && usrRes.value) setUsers(usrRes.value);

      const now = Date.now();
      const failure = results.find((result) => result.status === "rejected");
      if (!failure) {
        setLastUpdatedAt(now);
        setSyncError(false);
      } else {
        setSyncError(true);
        if (mode === "manual") {
          const firstError = failure.reason;
          notifyToast(
            firstError instanceof Error ? firstError.message : translateNow("api.refreshFailed"),
            "error",
          );
        }
      }
      if (!topics) {
        lastFetchedMsRef.current = now;
        setInitialDataLoaded(true);
        setRefreshTick((tick) => tick + 1);
      }
      if (!topics || topics.has("audits")) setAuditRefreshTick((tick) => tick + 1);
      if (!topics || topics.has("relays")) setRelayRefreshTick((tick) => tick + 1);
    } finally {
      if (seq === fetchSeqRef.current) {
        inFlightRef.current = false;
        if (mode === "manual") setManualRefreshing(false);
        replayTopicsRef.current?.();
      }
    }
  }, []);

  const fetchAllData = useCallback((mode: "silent" | "manual" | "mutation" = "silent") =>
    refreshData(mode), [refreshData]);

  const refreshTopics = useCallback(
    (topics: ConsoleTopic[]) => refreshData("mutation", new Set<ConsoleTopic>(topics)),
    [refreshData],
  );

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
        if (error) notifyToast(error, "error");
        else if (code && !params.has("oidc_token")) exchangeRef.current = exchangeWebOidcCode(code);
        if (hashChange && (!code || error || params.has("oidc_token"))) return;
      } else if (hashChange) return;
      const exchange = exchangeRef.current;
      if (exchange) {
        try {
          const result = await exchange;
          if (!active || exchange !== exchangeRef.current || !isCurrentSession(session)) return;
          if (typeof result?.access_token !== "string" || !result.access_token || !result.user) {
            throw new Error(translateNow("api.unauthorized"));
          }
          setStoredToken(result.access_token);
          clearSessionState();
          setUser(result.user);
        } catch (err) {
          if (!active || exchange !== exchangeRef.current || !isCurrentSession(session)) return;
          notifyToast(err instanceof Error ? err.message : translateNow("api.unauthorized"), "error");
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
    let dirtyTopics = new Set<ConsoleSseKind>();
    let debounceTimer: number | undefined;
    let maxWaitTimer: number | undefined;
    let disconnected = false;
    const clearTimers = () => {
      window.clearTimeout(debounceTimer);
      window.clearTimeout(maxWaitTimer);
      maxWaitTimer = undefined;
    };
    const flush = () => {
      clearTimers();
      if (document.visibilityState !== "visible") return;
      if (inFlightRef.current) {
        replayTopicsRef.current = flush;
        return;
      }
      replayTopicsRef.current = null;
      const topics = dirtyTopics;
      dirtyTopics = new Set();
      if (topics.has("all")) void fetchAllData("silent");
      else void refreshData("silent", topics);
    };
    const unsubscribe = subscribeConsoleEvents({
      onStatusChange: (connected) => {
        setSseConnected(connected);
        if (connected && disconnected) {
          dirtyTopics.add("all");
          flush();
        }
        disconnected = !connected;
      },
      onEvent: (kind) => {
        if (kind === "hello") return;
        dirtyTopics.add(kind);
        if (document.visibilityState !== "visible" || replayTopicsRef.current) return;
        window.clearTimeout(debounceTimer);
        debounceTimer = window.setTimeout(flush, 250);
        maxWaitTimer ??= window.setTimeout(flush, 1000);
      },
    });
    const onVisibility = () => {
      if (document.visibilityState !== "visible") return;
      if (Date.now() - lastFetchedMsRef.current >= 15_000) dirtyTopics.add("all");
      if (dirtyTopics.size) flush();
    };
    document.addEventListener("visibilitychange", onVisibility);
    const stop = () => {
      document.removeEventListener("visibilitychange", onVisibility);
      unsubscribeRef.current = null;
      replayTopicsRef.current = null;
      clearTimers();
      unsubscribe();
    };
    unsubscribeRef.current = stop;
    return stop;
  }, [userId, sessionGeneration, autoRefresh, fetchAllData, refreshData]);

  // Safety background poll (60s when SSE is live, 15s fallback when disconnected)
  useEffect(() => {
    if (userId == null || !autoRefresh) return;
    const intervalMs = sseConnected ? 60_000 : 15_000;
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") {
        void fetchAllData("silent");
      }
    }, intervalMs);
    return () => window.clearInterval(id);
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
          notifyToast(translateNow("dashboard.update.disabledToast"), "info");
        } else if (info.offline) {
          notifyToast(translateNow("dashboard.update.offlineToast"), "warning");
        } else if (info.update_available && info.latest_version) {
          notifyToast(
            translateNow("dashboard.update.availableToast", {
              version: `v${info.latest_version}`,
            }),
            "info",
          );
        } else {
          notifyToast(translateNow("dashboard.update.upToDateToast"), "success");
        }
      }
    } catch {
      if (force) {
        notifyToast(translateNow("dashboard.update.offlineToast"), "warning");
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

  const handleLogout = () => {
    const controller = new AbortController();
    const timeout = window.setTimeout(() => controller.abort(), 3000);
    // apiFetch snapshots the token synchronously, before local sign-out.
    void apiFetch("/api/logout", {
      method: "POST",
      body: {},
      signal: controller.signal,
      skipUnauthorizedEvent: true,
    }).catch((err) => {
      if (!controller.signal.aborted) console.warn("Server logout failed", err);
    }).finally(() => window.clearTimeout(timeout));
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
        onLogout={handleLogout}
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
              onRefresh={() => refreshTopics(["devices", "conns"])}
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
              onRefresh={() => refreshTopics(["devices", "conns", "addressBooks"])}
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
              onRefreshList={() => refreshTopics(["addressBooks"])}
            />
          )}
          {effectivePage === "groups" && (
            <GroupsPage
              currentUser={user}
              groups={groups}
              users={users}
              strategies={strategies}
              onNavigate={navigate}
              onRefresh={() => refreshTopics(["groups", "devices"])}
            />
          )}
          {effectivePage === "strategies" && (
            <StrategiesPage
              currentUser={user}
              strategies={strategies}
              onlineTimeoutSecs={overview?.server_info?.online_timeout_secs}
              onRefresh={() => refreshTopics(["strategies", "devices", "groups"])}
            />
          )}
          {effectivePage === "security" && (
            <SecurityPage
              currentUser={user}
              refreshTick={refreshTick}
              onUserUpdated={() => refreshTopics([])}
            />
          )}
          {effectivePage === "users" && (
            <UsersPage
              currentUser={user}
              users={users}
              onRefresh={() => refreshTopics(["users", "groups"])}
            />
          )}
          {effectivePage === "audits" && (
            <AuditsPage
              auditRefreshTick={auditRefreshTick}
              navSeq={navSeq}
              onNavigate={navigate}
            />
          )}
          {effectivePage === "system" && (
            <SystemPage
              refreshTick={refreshTick}
              relayRefreshTick={relayRefreshTick}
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
        onLogout={handleLogout}
      />
    </>
  );
}
