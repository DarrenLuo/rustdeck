import { useEffect, useState, type FormEvent } from "react";
import {
  ArrowLeft,
  Copy,
  Globe,
  KeyRound,
  Loader2,
  Lock,
  LogIn,
  ShieldCheck,
  User as UserIcon,
} from "lucide-react";
import { login, loginWith2fa } from "../api/auth";
import { ApiError } from "../api/client";
import { getWebOidcStartUrl, listPublicOidcProviders } from "../api/oidc";
import type { OidcProviderPublic, User } from "../api/types";
import { LanguageToggle } from "../components/LanguageToggle";
import { PasswordInput } from "../components/PasswordInput";
import { RustDeckLogo } from "../components/RustDeckLogo";
import { ThemeToggle } from "../components/ThemeProvider";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { copyToClipboard } from "../utils/format";

interface LoginPageProps {
  onAuthenticated: (token: string, user: User) => void;
}

interface PendingTwoFa {
  username: string;
  secret: string;
  displayName: string;
}

export function LoginPage({ onAuthenticated }: LoginPageProps) {
  const { showToast } = useToast();
  const { t } = useI18n();
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [tfaCode, setTfaCode] = useState("");
  const [pending2fa, setPending2fa] = useState<PendingTwoFa | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");
  const [oidcProviders, setOidcProviders] = useState<OidcProviderPublic[]>([]);

  useEffect(() => {
    let active = true;
    void listPublicOidcProviders()
      .then((list) => {
        if (active) setOidcProviders(list);
      })
      .catch(() => {
        // Ignore if OIDC providers are not configured
      });
    return () => {
      active = false;
    };
  }, []);

  const origin = window.location.origin;

  const handleCopyOrigin = async () => {
    const ok = await copyToClipboard(origin);
    showToast(
      ok ? t("sidebar.copiedOrigin", { origin }) : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  const handlePasswordSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    if (!username.trim() || !password) {
      setError(t("login.missingCredentials"));
      return;
    }

    setSubmitting(true);
    try {
      const res = await login(username.trim(), password);
      if (res.type === "email_check" && res.tfa_type === "tfa_check") {
        setPending2fa({
          username: res.user?.name || username.trim(),
          secret: res.secret,
          displayName: res.user?.display_name || res.user?.name || username.trim(),
        });
        setTfaCode("");
        return;
      }
      if (res.type === "access_token" && res.access_token) {
        onAuthenticated(res.access_token, res.user);
        return;
      }
      setError(t("login.invalidResponse"));
    } catch (err) {
      if (err instanceof ApiError && err.retryAfter) {
        setError(
          t("login.rateLimitSuffix", {
            message: err.message,
            seconds: err.retryAfter,
          }),
        );
      } else {
        setError(err instanceof Error ? err.message : t("login.failed"));
      }
    } finally {
      setSubmitting(false);
    }
  };

  const handleTwoFaSubmit = async (e: FormEvent) => {
    e.preventDefault();
    if (!pending2fa) return;
    setError("");
    if (!tfaCode.trim()) {
      setError(t("login.twoFaMissingCode"));
      return;
    }

    setSubmitting(true);
    try {
      const res = await loginWith2fa(
        pending2fa.username,
        pending2fa.secret,
        tfaCode.trim(),
      );
      onAuthenticated(res.access_token, res.user);
    } catch (err) {
      setError(err instanceof Error ? err.message : t("login.twoFaFailed"));
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="console-bg relative flex min-h-dvh flex-col items-center justify-center p-4 pt-16">
      <div className="fixed top-4 right-4 z-20 flex items-center gap-2">
        <LanguageToggle className="shadow-lg shadow-black/20 backdrop-blur-md" />
        <ThemeToggle className="shadow-lg shadow-black/20 backdrop-blur-md" />
      </div>
      <div className="w-full max-w-md space-y-5">
        <div className="flex flex-col items-center text-center">
          <RustDeckLogo className="mb-3 h-14 w-14 drop-shadow-[0_10px_24px_rgba(34,211,238,0.2)]" />
          <h1 className="text-xl font-bold tracking-tight text-slate-100">
            RustDeck
          </h1>
          <p className="mt-1 text-xs text-slate-400">
            {t("brand.tagline")}
          </p>
        </div>

        <div className="rounded-2xl border border-slate-800/90 bg-slate-900/85 p-6 shadow-2xl shadow-black/50 backdrop-blur-md">
          {!pending2fa ? (
            <form onSubmit={handlePasswordSubmit} className="space-y-4">
              <div>
                <h2 className="text-base font-semibold text-slate-100">
                  {t("login.title")}
                </h2>
                <p className="mt-0.5 text-xs text-slate-400">
                  {t("login.subtitle")}
                </p>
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
                  {t("login.username")}
                </span>
                <div className="relative">
                  <UserIcon className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
                  <input
                    type="text"
                    value={username}
                    onChange={(e) => setUsername(e.target.value)}
                    autoComplete="username"
                    autoFocus
                    placeholder="admin"
                    className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pr-3 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                  />
                </div>
              </label>

              <label className="block">
                <span className="mb-1.5 block text-xs font-medium text-slate-300">
                  {t("login.password")}
                </span>
                <div className="relative">
                  <Lock className="pointer-events-none absolute top-1/2 left-3 z-10 h-4 w-4 -translate-y-1/2 text-slate-500" />
                  <PasswordInput
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    autoComplete="current-password"
                    required
                    placeholder={t("login.passwordPlaceholder")}
                    className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                  />
                </div>
              </label>

              <button
                type="submit"
                disabled={submitting}
                className="flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-semibold text-white shadow-lg shadow-blue-600/20 transition hover:bg-blue-700 disabled:opacity-50"
              >
                {submitting ? (
                  <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
                ) : (
                  <KeyRound className="h-4 w-4" aria-hidden="true" />
                )}
                <span>{submitting ? t("login.submitting") : t("login.submit")}</span>
              </button>

              {oidcProviders.length > 0 && (
                <div className="space-y-2.5 pt-2">
                  <div className="flex items-center gap-3 text-xs text-slate-500">
                    <div className="h-px flex-1 bg-slate-800" />
                    <span>{t("login.ssoDivider")}</span>
                    <div className="h-px flex-1 bg-slate-800" />
                  </div>
                  <div className="space-y-2">
                    {oidcProviders.map((provider) => (
                      <a
                        key={provider.name}
                        href={getWebOidcStartUrl(provider.name)}
                        className="flex w-full items-center justify-center gap-2 rounded-xl border border-slate-700/90 bg-slate-950/80 px-4 py-2.5 text-sm font-medium text-slate-200 transition hover:border-cyan-500/50 hover:bg-slate-800/80 hover:text-slate-100"
                      >
                        <LogIn className="h-4 w-4 text-cyan-400" aria-hidden="true" />
                        <span>
                          {t("login.ssoContinueWith", {
                            name: provider.display_name,
                          })}
                        </span>
                      </a>
                    ))}
                  </div>
                </div>
              )}
            </form>
          ) : (
            <form onSubmit={handleTwoFaSubmit} className="space-y-4">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <div className="flex items-center gap-1.5 text-emerald-400">
                    <ShieldCheck className="h-4 w-4" />
                    <span className="text-xs font-medium">{t("login.twoFaTag")}</span>
                  </div>
                  <h2 className="mt-1 text-base font-semibold text-slate-100">
                    {t("login.twoFaTitle", { name: pending2fa.displayName })}
                  </h2>
                  <p className="mt-0.5 text-xs text-slate-400">
                    {t("login.twoFaSubtitle")}
                  </p>
                </div>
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
                  {t("login.twoFaCodeLabel")}
                </span>
                <input
                  type="text"
                  inputMode="text"
                  value={tfaCode}
                  onChange={(e) => setTfaCode(e.target.value)}
                  autoComplete="one-time-code"
                  autoFocus
                  placeholder={t("login.twoFaCodePlaceholder")}
                  className="w-full rounded-xl border border-slate-700/90 bg-slate-950 px-3.5 py-2.5 text-center font-mono text-base tracking-widest text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                />
              </label>

              <div className="flex gap-2.5">
                <button
                  type="button"
                  onClick={() => {
                    setPending2fa(null);
                    setError("");
                    setTfaCode("");
                  }}
                  className="inline-flex items-center justify-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-3.5 py-2.5 text-sm font-medium text-slate-200 transition hover:bg-slate-700"
                >
                  <ArrowLeft className="h-4 w-4" />
                  <span>{t("common.back")}</span>
                </button>
                <button
                  type="submit"
                  disabled={submitting}
                  className="flex flex-1 items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-semibold text-white transition hover:bg-blue-700 disabled:opacity-50"
                >
                  {submitting ? (
                    <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
                  ) : (
                    <ShieldCheck className="h-4 w-4" aria-hidden="true" />
                  )}
                  <span>
                    {submitting ? t("login.twoFaVerifying") : t("login.twoFaVerifySubmit")}
                  </span>
                </button>
              </div>
            </form>
          )}
        </div>

        <div className="flex flex-col items-center gap-2">
          <button
            type="button"
            onClick={handleCopyOrigin}
            className="inline-flex max-w-full items-center gap-2 rounded-full border border-slate-800 bg-slate-900/90 px-3.5 py-1.5 font-mono text-xs text-slate-300 transition hover:border-blue-500/40 hover:text-blue-300"
            title={t("login.copyApiTitle")}
          >
            <Globe className="h-3.5 w-3.5 shrink-0 text-cyan-400" />
            <span className="truncate">
              {t("dashboard.server.apiServer")}: {origin}
            </span>
            <Copy className="h-3 w-3 shrink-0 text-slate-500" />
          </button>
        </div>
      </div>
    </div>
  );
}
