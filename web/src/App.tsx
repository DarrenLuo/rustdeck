import { lazy, Suspense, useCallback, useEffect, useState } from "react";
import { Loader2 } from "lucide-react";
import { onSessionStorageChange } from "./api/client";
import { ConfirmProvider } from "./components/ConfirmDialog";
import { ErrorBoundary } from "./components/ErrorBoundary";
import { ThemeProvider } from "./components/ThemeProvider";
import { ToastProvider } from "./components/ToastProvider";
import { I18nProvider } from "./i18n";

const ConsoleShell = lazy(() => import("./ConsoleShell"));
const RemoteSessionPage = lazy(() => import("./pages/RemoteSessionPage"));
const TerminalSessionPage = lazy(() => import("./pages/TerminalSessionPage"));
const GuestSharePage = lazy(() => import("./pages/GuestSharePage"));

function resolveRemoteDeviceId(pathname: string): string | null {
  const m = pathname.match(/^\/remote\/([^/]+)\/?$/);
  if (!m) return null;
  try {
    return decodeURIComponent(m[1]);
  } catch {
    return m[1];
  }
}

function resolveTerminalDeviceId(pathname: string): string | null {
  const m = pathname.match(/^\/terminal\/([^/]+)\/?$/);
  if (!m) return null;
  try {
    return decodeURIComponent(m[1]);
  } catch {
    return m[1];
  }
}

function takeShareToken(): string | null {
  const { pathname, hash } = window.location;
  const legacy = pathname.match(/^\/share\/([^/]+)\/?$/);
  if (!legacy && !/^\/share\/?$/.test(pathname)) return null;
  const raw = legacy?.[1] ?? hash.slice(1);
  if (!raw) return null;
  window.history.replaceState(null, "", "/share");
  try {
    return decodeURIComponent(raw);
  } catch {
    return raw;
  }
}

// Scrub credentials before loading the guest page, including in Strict Mode.
const initialShareToken = takeShareToken();

function RootRouter() {
  const [remoteDeviceId, setRemoteDeviceId] = useState<string | null>(() =>
    resolveRemoteDeviceId(window.location.pathname),
  );
  const [terminalDeviceId, setTerminalDeviceId] = useState<string | null>(() =>
    resolveTerminalDeviceId(window.location.pathname),
  );
  const [shareToken, setShareToken] = useState(initialShareToken);

  useEffect(() => {
    const onPopState = () => {
      setRemoteDeviceId(resolveRemoteDeviceId(window.location.pathname));
      setTerminalDeviceId(resolveTerminalDeviceId(window.location.pathname));
      setShareToken(takeShareToken());
    };
    window.addEventListener("popstate", onPopState);
    return () => window.removeEventListener("popstate", onPopState);
  }, []);

  const exitRemoteToConsole = useCallback(() => {
    window.history.pushState(null, "", "/devices");
    setRemoteDeviceId(null);
    setTerminalDeviceId(null);
    setShareToken(null);
  }, []);

  useEffect(() => {
    if (remoteDeviceId === null && terminalDeviceId === null) return;
    return onSessionStorageChange(exitRemoteToConsole);
  }, [remoteDeviceId, terminalDeviceId, exitRemoteToConsole]);

  if (shareToken !== null) {
    return (
      <Suspense
        fallback={
          <div
            role="status"
            className="console-bg flex min-h-dvh items-center justify-center text-slate-300"
          >
            <Loader2 className="h-6 w-6 animate-spin text-blue-400" aria-hidden="true" />
            <span className="sr-only">Loading...</span>
          </div>
        }
      >
        <GuestSharePage key={shareToken} token={shareToken} />
      </Suspense>
    );
  }

  if (terminalDeviceId !== null) {
    return (
      <Suspense
        fallback={
          <div
            role="status"
            className="fixed inset-0 flex items-center justify-center bg-[#070b14] text-slate-300"
          >
            <Loader2 className="h-6 w-6 animate-spin text-emerald-400" aria-hidden="true" />
            <span className="sr-only">Loading...</span>
          </div>
        }
      >
        <TerminalSessionPage
          deviceId={terminalDeviceId}
          onExitToConsole={exitRemoteToConsole}
        />
      </Suspense>
    );
  }

  if (remoteDeviceId !== null) {
    return (
      <Suspense
        fallback={
          <div
            role="status"
            className="fixed inset-0 flex items-center justify-center bg-[#070b14] text-slate-300"
          >
            <Loader2 className="h-6 w-6 animate-spin text-blue-400" aria-hidden="true" />
            <span className="sr-only">Loading remote session...</span>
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

  return (
    <Suspense
      fallback={
        <div className="console-bg flex min-h-screen items-center justify-center text-slate-300">
          <Loader2 className="h-6 w-6 animate-spin text-blue-400" />
        </div>
      }
    >
      <ConsoleShell />
    </Suspense>
  );
}

export function App() {
  return (
    <ErrorBoundary>
      <I18nProvider>
        <ThemeProvider>
          <ToastProvider>
            <ConfirmProvider>
              <RootRouter />
            </ConfirmProvider>
          </ToastProvider>
        </ThemeProvider>
      </I18nProvider>
    </ErrorBoundary>
  );
}

export default App;
