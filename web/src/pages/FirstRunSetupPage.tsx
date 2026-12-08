import { useState, type FormEvent } from "react";
import {
  Copy,
  KeyRound,
  Loader2,
  Lock,
  RefreshCw,
  ShieldCheck,
  Terminal,
  User as UserIcon,
  UserCheck,
} from "lucide-react";
import { completeInitialSetup, getSetupStatus } from "../api/auth";
import { ApiError } from "../api/client";
import type { User } from "../api/types";
import { LanguageToggle } from "../components/LanguageToggle";
import { PasswordInput } from "../components/PasswordInput";
import { RustDeckLogo } from "../components/RustDeckLogo";
import { ThemeToggle } from "../components/ThemeProvider";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { copyToClipboard } from "../utils/format";

interface FirstRunSetupPageProps {
  onInitialized: (token: string, user: User) => void;
  onAlreadyInitialized: () => void;
}

const CLI_INIT_EXAMPLE =
  'rustdeck init-admin --user admin --password "ChangeMeStrongPass123"';

export function FirstRunSetupPage({
  onInitialized,
  onAlreadyInitialized,
}: FirstRunSetupPageProps) {
  const { showToast } = useToast();
  const { t } = useI18n();

  const [setupToken, setSetupToken] = useState("");
  const [username, setUsername] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [confirmPassword, setConfirmPassword] = useState("");
  const [submitting, setSubmitting] = useState(false);
  const [checking, setChecking] = useState(false);
  const [error, setError] = useState("");

  const handleCopyCli = async () => {
    const ok = await copyToClipboard(CLI_INIT_EXAMPLE);
    showToast(
      ok ? t("firstRun.copiedCli") : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  const handleRecheck = async () => {
    setChecking(true);
    try {
      const status = await getSetupStatus();
      if (status.initialized) {
        showToast(t("firstRun.nowInitialized"), "success");
        onAlreadyInitialized();
      } else {
        showToast(t("firstRun.stillUninitialized"), "info");
      }
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("api.networkError"),
        "error",
      );
    } finally {
      setChecking(false);
    }
  };

  const handleSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");

    const trimmedToken = setupToken.trim();
    const trimmedUser = username.trim();

    if (!trimmedToken) {
      setError(t("firstRun.errTokenRequired"));
      return;
    }
    if (!trimmedUser) {
      setError(t("firstRun.errUsernameRequired"));
      return;
    }
    if (/\s/.test(trimmedUser)) {
      setError(t("firstRun.errUsernameSpaces"));
      return;
    }
    if (password.length < 8) {
      setError(t("firstRun.errPasswordLength"));
      return;
    }
    if (password !== confirmPassword) {
      setError(t("firstRun.errPasswordMismatch"));
      return;
    }

    setSubmitting(true);
    try {
      const res = await completeInitialSetup({
        setup_token: trimmedToken,
        username: trimmedUser,
        password,
        display_name: displayName.trim() || undefined,
      });
      onInitialized(res.access_token, res.user);
    } catch (err) {
      if (err instanceof ApiError && err.retryAfter) {
        setError(
          t("login.rateLimitSuffix", {
            message: err.message,
            seconds: err.retryAfter,
          }),
        );
      } else {
        setError(err instanceof Error ? err.message : t("firstRun.errFailed"));
      }
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="console-bg relative flex min-h-dvh flex-col items-center justify-center p-4 pt-16 pb-10">
      <div className="fixed top-4 right-4 z-20 flex items-center gap-2">
        <LanguageToggle className="shadow-lg shadow-black/20 backdrop-blur-md" />
        <ThemeToggle className="shadow-lg shadow-black/20 backdrop-blur-md" />
      </div>

      <div className="w-full max-w-lg space-y-5">
        <div className="flex flex-col items-center text-center">
          <RustDeckLogo className="mb-3 h-14 w-14 drop-shadow-[0_10px_24px_rgba(34,211,238,0.2)]" />
          <div className="mb-1.5 inline-flex items-center gap-1.5 rounded-full border border-emerald-500/35 bg-emerald-500/12 px-3 py-0.5 text-xs font-medium text-emerald-300">
            <ShieldCheck className="h-3.5 w-3.5" />
            <span>{t("firstRun.badge")}</span>
          </div>
          <h1 className="text-xl font-bold tracking-tight text-slate-100">
            RustDeck
          </h1>
          <p className="mt-1 text-xs text-slate-400">{t("brand.tagline")}</p>
        </div>

        <div className="rounded-2xl border border-slate-800/90 bg-slate-900/85 p-6 shadow-2xl shadow-black/50 backdrop-blur-md">
          <form onSubmit={handleSubmit} className="space-y-4">
            <div>
              <h2 className="text-base font-semibold text-slate-100">
                {t("firstRun.title")}
              </h2>
              <p className="mt-0.5 text-xs leading-5 text-slate-400">
                {t("firstRun.subtitle")}
              </p>
            </div>

            <div className="rounded-xl border border-blue-500/30 bg-blue-500/8 p-3.5 text-xs leading-5 text-slate-300">
              <div className="mb-1 flex items-center gap-1.5 font-semibold text-blue-300">
                <Terminal className="h-3.5 w-3.5 shrink-0" />
                <span>{t("firstRun.tokenTipTitle")}</span>
              </div>
              <p className="text-slate-400">{t("firstRun.tokenTipBody")}</p>
            </div>

            {error && (
              <div
                role="alert"
                className="rounded-xl border border-rose-500/40 bg-rose-500/10 px-3.5 py-2.5 text-sm text-rose-300"
              >
                {error}
              </div>
            )}

            <label className="block">
              <span className="mb-1.5 block text-xs font-medium text-slate-300">
                {t("firstRun.tokenLabel")}
              </span>
              <div className="relative">
                <KeyRound className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
                <input
                  type="text"
                  value={setupToken}
                  onChange={(e) => setSetupToken(e.target.value)}
                  autoComplete="off"
                  spellCheck={false}
                  autoFocus
                  placeholder={t("firstRun.tokenPlaceholder")}
                  className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pr-3 pl-9 font-mono text-sm tracking-wider text-slate-100 uppercase outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                />
              </div>
            </label>

            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
              <label className="block">
                <span className="mb-1.5 block text-xs font-medium text-slate-300">
                  {t("firstRun.usernameLabel")}
                </span>
                <div className="relative">
                  <UserIcon className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
                  <input
                    type="text"
                    value={username}
                    onChange={(e) => setUsername(e.target.value)}
                    autoComplete="username"
                    placeholder={t("firstRun.usernamePlaceholder")}
                    className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pr-3 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                  />
                </div>
              </label>

              <label className="block">
                <span className="mb-1.5 block text-xs font-medium text-slate-300">
                  {t("firstRun.displayNameLabel")}
                </span>
                <div className="relative">
                  <UserCheck className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
                  <input
                    type="text"
                    value={displayName}
                    onChange={(e) => setDisplayName(e.target.value)}
                    autoComplete="name"
                    placeholder={t("firstRun.displayNamePlaceholder")}
                    className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pr-3 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                  />
                </div>
              </label>
            </div>

            <div className="grid grid-cols-1 gap-3.5 sm:grid-cols-2">
              <label className="block">
                <span className="mb-1.5 block text-xs font-medium text-slate-300">
                  {t("firstRun.passwordLabel")} <span className="text-rose-400">*</span>
                </span>
                <div className="relative">
                  <Lock className="pointer-events-none absolute top-1/2 left-3 z-10 h-4 w-4 -translate-y-1/2 text-slate-500" />
                  <PasswordInput
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    autoComplete="new-password"
                    required
                    placeholder={t("firstRun.passwordPlaceholder")}
                    className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                  />
                </div>
              </label>

              <label className="block">
                <span className="mb-1.5 block text-xs font-medium text-slate-300">
                  {t("firstRun.confirmPasswordLabel")} <span className="text-rose-400">*</span>
                </span>
                <div className="relative">
                  <Lock className="pointer-events-none absolute top-1/2 left-3 z-10 h-4 w-4 -translate-y-1/2 text-slate-500" />
                  <PasswordInput
                    value={confirmPassword}
                    onChange={(e) => setConfirmPassword(e.target.value)}
                    autoComplete="new-password"
                    required
                    placeholder={t("firstRun.confirmPasswordPlaceholder")}
                    className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                  />
                </div>
              </label>
            </div>

            <button
              type="submit"
              disabled={submitting}
              className="flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-semibold text-white shadow-lg shadow-blue-600/20 transition hover:bg-blue-700 disabled:opacity-50"
            >
              {submitting ? (
                <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
              ) : (
                <ShieldCheck className="h-4 w-4" aria-hidden="true" />
              )}
              <span>
                {submitting ? t("firstRun.submitting") : t("firstRun.submit")}
              </span>
            </button>
          </form>

          <div className="mt-4 space-y-2.5 border-t border-slate-800/80 pt-4">
            <div className="text-[11px] text-slate-400">
              {t("firstRun.cliHint")}
            </div>
            <div className="flex items-center gap-2 rounded-lg border border-slate-800 bg-slate-950/90 px-3 py-2 font-mono text-[11px] text-slate-300">
              <span className="min-w-0 flex-1 truncate">{CLI_INIT_EXAMPLE}</span>
              <button
                type="button"
                onClick={() => void handleCopyCli()}
                className="flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-slate-400 transition hover:bg-slate-800 hover:text-slate-100"
                title={t("common.copy")}
                aria-label={t("common.copy")}
              >
                <Copy className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            </div>

            <button
              type="button"
              onClick={() => void handleRecheck()}
              disabled={checking}
              className="inline-flex w-full items-center justify-center gap-1.5 rounded-lg py-1.5 text-xs text-slate-400 transition hover:text-blue-300 disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${checking ? "animate-spin" : ""}`}
              />
              <span>{t("firstRun.recheckBtn")}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
