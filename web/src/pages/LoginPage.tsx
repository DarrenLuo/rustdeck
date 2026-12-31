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
        setPassword("");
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
    <div className="grid min-h-dvh grid-cols-1 bg-[var(--surface-0)] lg:grid-cols-12">
      {/* Left Architectural Canvas (Desktop) */}
      <div className="auth-stage-grid relative hidden flex-col justify-between overflow-hidden border-r border-white/10 p-10 text-white lg:col-span-7 lg:flex xl:p-14">
        {/* Bespoke architectural node-topology linework */}
        <svg
          aria-hidden="true"
          viewBox="0 0 640 640"
          fill="none"
          className="pointer-events-none absolute -right-24 -bottom-24 h-[520px] w-[520px] opacity-40"
        >
          <circle cx="320" cy="320" r="240" stroke="rgba(255,255,255,0.08)" strokeWidth="1" />
          <circle cx="320" cy="320" r="172" stroke="rgba(255,255,255,0.1)" strokeWidth="1" strokeDasharray="4 6" />
          <circle cx="320" cy="320" r="102" stroke="rgba(234,88,12,0.45)" strokeWidth="1.25" />
          <line x1="80" y1="320" x2="560" y2="320" stroke="rgba(255,255,255,0.07)" strokeWidth="1" />
          <line x1="320" y1="80" x2="320" y2="560" stroke="rgba(255,255,255,0.07)" strokeWidth="1" />
          <line x1="150" y1="150" x2="490" y2="490" stroke="rgba(255,255,255,0.05)" strokeWidth="1" />
          <circle cx="320" cy="320" r="6" fill="#ea580c" />
          <circle cx="492" cy="320" r="4" fill="#2dd4bf" />
          <circle cx="198" cy="198" r="3.5" fill="rgba(255,255,255,0.55)" />
          <circle cx="418" cy="248" r="3.5" fill="rgba(251,146,60,0.85)" />
        </svg>

        <div className="relative z-10 flex items-center gap-3">
          <RustDeckLogo className="h-10 w-10 shrink-0" />
          <span className="text-lg font-bold tracking-[-0.03em] text-white">
            RustDeck
          </span>
        </div>

        <div className="relative z-10 max-w-xl space-y-4">
          <h1 className="text-[clamp(2.25rem,3.6vw,3.35rem)] leading-[1.08] font-bold tracking-[-0.035em] text-white">
            RustDeck
          </h1>
          <p className="max-w-md text-[15px] leading-relaxed text-neutral-300">
            {t("brand.tagline")}
          </p>
        </div>

        <div className="relative z-10 flex items-center justify-between gap-4 border-t border-white/10 pt-5">
          <button
            type="button"
            onClick={handleCopyOrigin}
            className="inline-flex max-w-full items-center gap-2 rounded-lg py-1 font-mono text-[13px] text-neutral-300 transition-colors hover:text-white"
            title={t("login.copyApiTitle")}
          >
            <Globe className="h-4 w-4 shrink-0 text-[#ff7a3d]" aria-hidden="true" />
            <span className="truncate">
              {t("dashboard.server.apiServer")}: {origin}
            </span>
            <Copy className="h-3.5 w-3.5 shrink-0 text-neutral-400" aria-hidden="true" />
          </button>
        </div>
      </div>

      {/* Right Sign-In Stage */}
      <div className="flex flex-col justify-between bg-[var(--surface-0)] p-6 sm:p-10 lg:col-span-5">
        <div className="flex items-center justify-between gap-3">
          <div className="flex items-center gap-2.5 lg:hidden">
            <RustDeckLogo className="h-9 w-9 shrink-0" />
            <span className="text-base font-bold tracking-[-0.03em] text-slate-100">
              RustDeck
            </span>
          </div>
          <div className="ml-auto flex items-center gap-2">
            <LanguageToggle />
            <ThemeToggle />
          </div>
        </div>

        <div className="mx-auto my-10 w-full max-w-[380px]">
          {!pending2fa ? (
            <form onSubmit={handlePasswordSubmit} className="space-y-5">
              <div className="space-y-1.5">
                <h2 className="text-[22px] font-semibold tracking-[-0.025em] text-slate-100">
                  {t("login.title")}
                </h2>
                <p className="text-sm text-slate-400">
                  {t("login.subtitle")}
                </p>
              </div>

              {error && (
                <div
                  role="alert"
                  className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3.5 py-2.5 text-sm text-rose-300"
                >
                  {error}
                </div>
              )}

              <div className="space-y-4">
                <label className="block">
                  <span className="mb-1.5 block text-[13px] font-medium text-slate-300">
                    {t("login.username")}
                  </span>
                  <div className="relative">
                    <UserIcon className="pointer-events-none absolute top-1/2 left-3.5 h-4 w-4 -translate-y-1/2 text-slate-500" />
                    <input
                      type="text"
                      value={username}
                      onChange={(e) => setUsername(e.target.value)}
                      autoComplete="username"
                      autoFocus
                      placeholder="admin"
                      className="w-full rounded-lg border border-[var(--border-strong)] bg-[var(--surface-1)] py-2.5 pr-3.5 pl-10 text-sm text-slate-100 outline-none transition-colors focus:border-[var(--brand-solid-hover)] focus:ring-2 focus:ring-[var(--brand-soft)]"
                    />
                  </div>
                </label>

                <label className="block">
                  <span className="mb-1.5 block text-[13px] font-medium text-slate-300">
                    {t("login.password")}
                  </span>
                  <div className="relative">
                    <Lock className="pointer-events-none absolute top-1/2 left-3.5 z-10 h-4 w-4 -translate-y-1/2 text-slate-500" />
                    <PasswordInput
                      value={password}
                      onChange={(e) => setPassword(e.target.value)}
                      autoComplete="current-password"
                      required
                      placeholder={t("login.passwordPlaceholder")}
                      className="w-full rounded-lg border border-[var(--border-strong)] bg-[var(--surface-1)] py-2.5 pl-10 text-sm text-slate-100 outline-none transition-colors focus:border-[var(--brand-solid-hover)] focus:ring-2 focus:ring-[var(--brand-soft)]"
                    />
                  </div>
                </label>
              </div>

              <button
                type="submit"
                disabled={submitting}
                className="btn-brand-primary flex w-full items-center justify-center gap-2 rounded-lg px-4 py-2.5 text-sm font-semibold text-white disabled:opacity-50"
              >
                {submitting ? (
                  <Loader2 className="h-4 w-4 animate-spin" aria-hidden="true" />
                ) : (
                  <KeyRound className="h-4 w-4" aria-hidden="true" />
                )}
                <span>{submitting ? t("login.submitting") : t("login.submit")}</span>
              </button>

              {oidcProviders.length > 0 && (
                <div className="space-y-3 pt-2">
                  <div className="flex items-center gap-3 text-[13px] text-slate-500">
                    <div className="h-px flex-1 bg-[var(--border-subtle)]" />
                    <span>{t("login.ssoDivider")}</span>
                    <div className="h-px flex-1 bg-[var(--border-subtle)]" />
                  </div>
                  <div className="space-y-2">
                    {oidcProviders.map((provider) => (
                      <a
                        key={provider.name}
                        href={getWebOidcStartUrl(provider.name)}
                        className="flex w-full items-center justify-center gap-2 rounded-lg border border-[var(--border-strong)] bg-[var(--surface-1)] px-4 py-2.5 text-sm font-medium text-slate-200 transition-colors hover:bg-[var(--surface-2)] hover:text-slate-100"
                      >
                        <LogIn className="h-4 w-4 text-[var(--brand-ink)]" aria-hidden="true" />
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
            <form onSubmit={handleTwoFaSubmit} className="space-y-5">
              <div className="space-y-1.5">
                <h2 className="text-[22px] font-semibold tracking-[-0.025em] text-slate-100">
                  {t("login.twoFaTitle", { name: pending2fa.displayName })}
                </h2>
                <p className="text-sm text-slate-400">
                  {t("login.twoFaSubtitle")}
                </p>
              </div>

              {error && (
                <div
                  role="alert"
                  className="rounded-lg border border-rose-500/35 bg-rose-500/10 px-3.5 py-2.5 text-sm text-rose-300"
                >
                  {error}
                </div>
              )}

              <label className="block">
                <span className="mb-1.5 block text-[13px] font-medium text-slate-300">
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
                  className="w-full rounded-lg border border-[var(--border-strong)] bg-[var(--surface-1)] px-3.5 py-2.5 text-center font-mono text-base tracking-widest text-slate-100 outline-none transition-colors focus:border-[var(--brand-solid-hover)] focus:ring-2 focus:ring-[var(--brand-soft)]"
                />
              </label>

              <div className="flex gap-2.5">
                <button
                  type="button"
                  onClick={() => {
                    setPassword("");
                    setPending2fa(null);
                    setError("");
                    setTfaCode("");
                  }}
                  className="inline-flex items-center justify-center gap-1.5 rounded-lg border border-[var(--border-strong)] bg-[var(--surface-1)] px-3.5 py-2.5 text-sm font-medium text-slate-200 transition-colors hover:bg-[var(--surface-2)]"
                >
                  <ArrowLeft className="h-4 w-4" />
                  <span>{t("common.back")}</span>
                </button>
                <button
                  type="submit"
                  disabled={submitting}
                  className="btn-brand-primary flex flex-1 items-center justify-center gap-2 rounded-lg px-4 py-2.5 text-sm font-semibold text-white disabled:opacity-50"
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

        <div className="flex items-center justify-center lg:hidden">
          <button
            type="button"
            onClick={handleCopyOrigin}
            className="inline-flex max-w-full items-center gap-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-1)] px-3 py-1.5 font-mono text-[13px] text-slate-300 transition-colors hover:text-slate-100"
            title={t("login.copyApiTitle")}
          >
            <Globe className="h-3.5 w-3.5 shrink-0 text-[var(--brand-ink)]" aria-hidden="true" />
            <span className="truncate">{origin}</span>
            <Copy className="h-3.5 w-3.5 shrink-0 text-slate-500" aria-hidden="true" />
          </button>
        </div>
        <div className="hidden h-5 lg:block" aria-hidden="true" />
      </div>
    </div>
  );
}
