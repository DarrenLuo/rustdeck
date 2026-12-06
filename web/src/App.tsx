import { lazy, Suspense, useCallback, useEffect, useState } from "react";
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
import { ConfirmProvider } from "./components/ConfirmDialog";
import { SidebarLayout, type NavPageId } from "./components/SidebarLayout";
import { ThemeProvider } from "./components/ThemeProvider";
import { ToastProvider, useToast } from "./components/ToastProvider";
import { I18nProvider, useI18n } from "./i18n";
import { AddressBooksPage } from "./pages/AddressBooksPage";
import { AuditsPage } from "./pages/AuditsPage";
import { DashboardPage } from "./pages/DashboardPage";
import { DevicesPage } from "./pages/DevicesPage";
import { FirstRunSetupPage } from "./pages/FirstRunSetupPage";
import { GroupsPage } from "./pages/GroupsPage";
import { LoginPage } from "./pages/LoginPage";
import { SecurityPage } from "./pages/SecurityPage";
import { SetupPage } from "./pages/SetupPage";
import { StrategiesPage } from "./pages/StrategiesPage";
import { SystemPage } from "./pages/SystemPage";
import { UsersPage } from "./pages/UsersPage";

const RemoteSessionPage = lazy(() => import("./pages/RemoteSessionPage"));

function resolveRemoteDeviceId(pathname: string): string | null {
  const m = pathname.match(/^\/remote\/([^/]+)\/?$/);
  if (!m) return null;
  try {
    return decodeURIComponent(m[1]);
  } catch {
    return m[1];
  }
}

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

function ConsoleShell() {
  const { showToast } = useToast();
  const { t } = useI18n();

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
      showToast(t("api.sessionExpired"), "warning");
    });
    return () => setUnauthorizedHandler(null);
  }, [clearSessionState, showToast, t]);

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
      setOverview(ov);
      setUser(ov.user);
      setDevices(devs);
      setActiveConns(conns);
      setAddressBooks(abs);
      setGroups(grps);
      setStrategies(strats);
      setUsers(usrs);
      setRefreshTick((t) => t + 1);
    } catch (err) {
      if (!silent) {
        showToast(err instanceof Error ? err.message : t("api.refreshFailed"), "error");
      }
    } finally {
      setRefreshing(false);
    }
  }, [showToast, t]);

  // Initial session bootstrap & first-run setup detection
  useEffect(() => {
    let active = true;
    const init = async () => {
      try {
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
    if (needsSetup) {
      return (
        <FirstRunSetupPage
          onInitialized={handleInitialSetupComplete}
          onAlreadyInitialized={() => setNeedsSetup(false)}
        />
      );
    }
    return <LoginPage onAuthenticated={handleAuthenticated} />;
  }

  const effectivePage: NavPageId =
    (activePage === "users" || activePage === "system") && !user.is_admin
      ? "dashboard"
      : activePage;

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
            webRemoteEnabled={overview?.server_info?.web_remote_enabled !== false}
            initialSearch={deviceJump}
            onRefresh={() => fetchAllData(true)}
          />
        )}
        {effectivePage === "address-books" && (
          <AddressBooksPage
            currentUser={user}
            addressBooks={addressBooks}
            users={users}
            webRemoteEnabled={overview?.server_info?.web_remote_enabled !== false}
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

function RootRouter() {
  const [remoteDeviceId, setRemoteDeviceId] = useState<string | null>(() =>
    resolveRemoteDeviceId(window.location.pathname),
  );

  useEffect(() => {
    const onPopState = () => {
      setRemoteDeviceId(resolveRemoteDeviceId(window.location.pathname));
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  const exitRemoteToConsole = useCallback(() => {
    window.history.pushState(null, "", "/devices");
    setRemoteDeviceId(null);
  }, []);

  if (remoteDeviceId !== null) {
    return (
      <Suspense
        fallback={
          <div className="fixed inset-0 flex items-center justify-center bg-slate-950 text-slate-300">
            <Loader2 className="h-6 w-6 animate-spin text-blue-400" />
          </div>
        }
      >
        <RemoteSessionPage
          deviceId={remoteDeviceId}
          onExitToConsole={exitRemoteToConsole}
        />
      </Suspense>
    );
  }

  return <ConsoleShell />;
}

export function App() {
  return (
    <I18nProvider>
      <ThemeProvider>
        <ToastProvider>
          <ConfirmProvider>
            <RootRouter />
          </ConfirmProvider>
        </ToastProvider>
      </ThemeProvider>
    </I18nProvider>
  );
}

export default App;
