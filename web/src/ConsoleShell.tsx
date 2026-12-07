import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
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
import { listGroups } from "./api/groups";
import { getOverview } from "./api/overview";
import { listStrategies } from "./api/strategies";
import type {
  ActiveConnection,
  AddressBook,
  Device,
  DeviceGroup,
  OverviewResponse,
  Strategy,
  User,
} from "./api/types";
import { listUsers } from "./api/users";
import { ChangePasswordModal } from "./components/ChangePasswordModal";
import { CommandPalette } from "./components/CommandPalette";
import { SidebarLayout, type NavPageId } from "./components/SidebarLayout";
import { useToast } from "./components/ToastProvider";
import { useI18n } from "./i18n";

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

const PATH_TO_PAGE: Record<string, NavPageId> = {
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

const PAGE_TO_PATH: Record<NavPageId, string> = {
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

function resolvePageFromPath(pathname: string): NavPageId {
  const clean = pathname.replace(/\/+$/, "") || "/";
  return PATH_TO_PAGE[clean] ?? "dashboard";
}

function PageFallback() {
  return (
    <div className="flex min-h-[260px] items-center justify-center text-slate-400">
      <Loader2 className="h-5 w-5 animate-spin text-blue-400" />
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

  const [bootstrapping, setBootstrapping] = useState(true);
  const [needsSetup, setNeedsSetup] = useState(false);
  const [user, setUser] = useState<User | null>(null);
  const [activePage, setActivePage] = useState<NavPageId>(() =>
    resolvePageFromPath(window.location.pathname),
  );
  const [autoRefresh, setAutoRefresh] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [refreshTick, setRefreshTick] = useState(0);
  const [changePwdOpen, setChangePwdOpen] = useState(false);
  const [cmdPaletteOpen, setCmdPaletteOpen] = useState(false);
  const [deviceJump, setDeviceJump] = useState<{
    query: string;
    seq: number;
  } | null>(null);

  const [overview, setOverview] = useState<OverviewResponse | null>(null);
  const [devices, setDevices] = useState<Device[]>([]);
  const [activeConns, setActiveConns] = useState<ActiveConnection[]>([]);
  const [addressBooks, setAddressBooks] = useState<AddressBook[]>([]);
  const [groups, setGroups] = useState<DeviceGroup[]>([]);
  const [strategies, setStrategies] = useState<Strategy[]>([]);
  const [users, setUsers] = useState<User[]>([]);

  const clearSessionState = useCallback(() => {
    sessionGenRef.current += 1;
    clearStoredToken();
    setUser(null);
    setOverview(null);
    setDevices([]);
    setActiveConns([]);
    setAddressBooks([]);
    setGroups([]);
    setStrategies([]);
    setUsers([]);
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
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  const navigate = useCallback((page: NavPageId) => {
    setActivePage(page);
    const targetPath = PAGE_TO_PATH[page];
    if (window.location.pathname !== targetPath) {
      window.history.pushState(null, "", targetPath);
    }
  }, []);

  const fetchAllData = useCallback(async (silent = false) => {
    if (!getStoredToken()) return;
    const gen = sessionGenRef.current;
    setRefreshing(true);
    try {
      const [ov, devs, conns, abs, grps, strats, usrs] = await Promise.all([
        getOverview(),
        listDevices(),
        listActiveConns(),
        listAddressBooks(),
        listGroups(),
        listStrategies(),
        listUsers(),
      ]);
      // Discard results if user logged out or switched session while requests were in flight
      if (gen !== sessionGenRef.current || !getStoredToken()) {
        return;
      }
      setOverview(ov);
      setUser(ov.user);
      setDevices(devs);
      setActiveConns(conns);
      setAddressBooks(abs);
      setGroups(grps);
      setStrategies(strats);
      setUsers(usrs);
      setRefreshTick((tick) => tick + 1);
    } catch (err) {
      if (gen === sessionGenRef.current && !silent) {
        showToastRef.current(
          err instanceof Error ? err.message : tRef.current("api.refreshFailed"),
          "error",
        );
      }
    } finally {
      if (gen === sessionGenRef.current) {
        setRefreshing(false);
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
          await fetchAllData(true);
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

  // Global Ctrl+K / Cmd+K shortcut for Command Palette
  useEffect(() => {
    if (!user) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        setCmdPaletteOpen((v) => !v);
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [user]);

  // 15s auto-refresh loop when logged in
  useEffect(() => {
    if (!user || !autoRefresh) return;
    const id = window.setInterval(() => {
      if (document.visibilityState === "visible") {
        void fetchAllData(true);
      }
    }, 15_000);
    return () => window.clearInterval(id);
  }, [user, autoRefresh, fetchAllData]);

  const handleAuthenticated = async (token: string, authedUser: User) => {
    sessionGenRef.current += 1;
    setNeedsSetup(false);
    setStoredToken(token);
    setUser(authedUser);
    showToast(
      t("auth.welcomeBack", { name: authedUser.display_name || authedUser.name }),
      "success",
    );
    await fetchAllData(true);
  };

  const handleInitialSetupComplete = async (token: string, authedUser: User) => {
    sessionGenRef.current += 1;
    setNeedsSetup(false);
    setStoredToken(token);
    setUser(authedUser);
    showToast(
      t("firstRun.successToast", {
        name: authedUser.display_name || authedUser.name,
      }),
      "success",
    );
    await fetchAllData(true);
  };

  const handleLogout = async () => {
    // Advance generation immediately so any in-flight refresh cannot restore state
    sessionGenRef.current += 1;
    try {
      await logout();
    } catch {
      // Clear local session regardless of network failure
    }
    clearSessionState();
    showToast(t("auth.loggedOut"), "info");
  };

  if (bootstrapping) {
    return (
      <div className="console-bg flex min-h-screen items-center justify-center text-slate-300">
        <div className="flex items-center gap-2.5 text-sm">
          <Loader2 className="h-5 w-5 animate-spin text-blue-400" />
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

  const effectivePage: NavPageId =
    (activePage === "users" || activePage === "system") && !user.is_admin
      ? "dashboard"
      : activePage;
  const webRemoteEnabled = overview?.server_info?.web_remote_enabled !== false;

  return (
    <>
      <SidebarLayout
        user={user}
        activePage={effectivePage}
        onNavigate={navigate}
        autoRefresh={autoRefresh}
        onToggleAutoRefresh={() => setAutoRefresh((v) => !v)}
        refreshing={refreshing}
        onManualRefresh={() => void fetchAllData(false)}
        onOpenCommandPalette={() => setCmdPaletteOpen(true)}
        onOpenChangePassword={() => setChangePwdOpen(true)}
        onLogout={() => void handleLogout()}
        activeConnCount={activeConns.length}
      >
        <Suspense fallback={<PageFallback />}>
          {effectivePage === "dashboard" && (
            <DashboardPage
              overview={overview}
              devices={devices}
              activeConns={activeConns}
              onNavigate={navigate}
              onRefresh={() => fetchAllData(true)}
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
              initialSearch={deviceJump}
              onRefresh={() => fetchAllData(true)}
            />
          )}
          {effectivePage === "address-books" && (
            <AddressBooksPage
              currentUser={user}
              addressBooks={addressBooks}
              users={users}
              webRemoteEnabled={webRemoteEnabled}
              onRefreshList={() => fetchAllData(true)}
            />
          )}
          {effectivePage === "groups" && (
            <GroupsPage
              currentUser={user}
              groups={groups}
              users={users}
              strategies={strategies}
              onRefresh={() => fetchAllData(true)}
            />
          )}
          {effectivePage === "strategies" && (
            <StrategiesPage
              currentUser={user}
              strategies={strategies}
              onRefresh={() => fetchAllData(true)}
            />
          )}
          {effectivePage === "security" && (
            <SecurityPage
              currentUser={user}
              refreshTick={refreshTick}
              onUserUpdated={() => fetchAllData(true)}
            />
          )}
          {effectivePage === "users" && (
            <UsersPage
              currentUser={user}
              users={users}
              onRefresh={() => fetchAllData(true)}
            />
          )}
          {effectivePage === "audits" && <AuditsPage refreshTick={refreshTick} />}
          {effectivePage === "system" && (
            <SystemPage
              refreshTick={refreshTick}
              onBackupImported={() => fetchAllData(true)}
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
        onNavigate={(page) => {
          if (page === "devices") setDeviceJump(null);
          navigate(page);
        }}
        onJumpToDevice={(dev) => {
          setDeviceJump({ query: dev.id, seq: Date.now() });
          navigate("devices");
        }}
        onOpenChangePassword={() => setChangePwdOpen(true)}
      />
    </>
  );
}
