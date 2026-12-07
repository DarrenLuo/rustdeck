import { Component, type ErrorInfo, type ReactNode } from "react";
import { AlertTriangle, RefreshCw } from "lucide-react";
import { translate } from "../i18n";

interface ErrorBoundaryProps {
  children: ReactNode;
}

interface ErrorBoundaryState {
  error: Error | null;
}

export class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(error: Error): ErrorBoundaryState {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error("RustDeck UI ErrorBoundary caught an error:", error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) {
      return this.props.children;
    }

    return (
      <div className="console-bg flex min-h-screen items-center justify-center p-6 text-slate-100">
        <div className="w-full max-w-md rounded-2xl border border-slate-800 bg-slate-900/95 p-7 text-center shadow-2xl">
          <div className="mx-auto mb-4 flex h-12 w-12 items-center justify-center rounded-2xl bg-rose-500/15 text-rose-400">
            <AlertTriangle className="h-6 w-6" />
          </div>
          <h1 className="text-base font-semibold text-slate-100">
            {translate("errorBoundary.title")}
          </h1>
          <p className="mt-2 text-xs leading-relaxed text-slate-400">
            {translate("errorBoundary.desc")}
          </p>
          {error.message && (
            <pre className="mt-4 max-h-28 overflow-auto rounded-xl border border-slate-800 bg-slate-950 p-3 text-left font-mono text-[11px] text-rose-300">
              {error.message}
            </pre>
          )}
          <button
            type="button"
            onClick={() => window.location.reload()}
            className="mt-5 inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-4 py-2 text-xs font-medium text-white transition hover:bg-blue-500"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            <span>{translate("errorBoundary.reload")}</span>
          </button>
        </div>
      </div>
    );
  }
}
