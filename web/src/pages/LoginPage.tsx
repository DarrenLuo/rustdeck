import { useState, type FormEvent } from "react";
import {
  ArrowLeft,
  Copy,
  Globe,
  KeyRound,
  Lock,
  ShieldCheck,
  User as UserIcon,
} from "lucide-react";
import { login, loginWith2fa } from "../api/auth";
import { ApiError } from "../api/client";
import type { User } from "../api/types";
import { RustDeckLogo } from "../components/RustDeckLogo";
import { ThemeToggle } from "../components/ThemeProvider";
import { useToast } from "../components/ToastProvider";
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
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [tfaCode, setTfaCode] = useState("");
  const [pending2fa, setPending2fa] = useState<PendingTwoFa | null>(null);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState("");

  const origin = window.location.origin;

  const handleCopyOrigin = async () => {
    const ok = await copyToClipboard(origin);
    showToast(ok ? `已复制 API 地址：${origin}` : "复制失败", ok ? "success" : "error");
  };

  const handlePasswordSubmit = async (e: FormEvent) => {
    e.preventDefault();
    setError("");
    if (!username.trim() || !password) {
      setError("请输入用户名与密码");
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
      setError("登录响应格式异常");
    } catch (err) {
      if (err instanceof ApiError && err.retryAfter) {
        setError(`${err.message}（请 ${err.retryAfter} 秒后重试）`);
      } else {
        setError(err instanceof Error ? err.message : "登录失败");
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
      setError("请输入 6 位动态验证码或恢复码");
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
      setError(err instanceof Error ? err.message : "二次验证失败");
    } finally {
      setSubmitting(false);
    }
  };

  return (
    <div className="console-bg relative flex min-h-screen flex-col items-center justify-center p-4">
      <div className="fixed top-4 right-4 z-20">
        <ThemeToggle className="shadow-lg shadow-black/20 backdrop-blur-md" />
      </div>
      <div className="w-full max-w-md space-y-5">
        <div className="flex flex-col items-center text-center">
          <RustDeckLogo className="mb-3 h-14 w-14 drop-shadow-[0_10px_24px_rgba(34,211,238,0.2)]" />
          <h1 className="text-xl font-bold tracking-tight text-slate-100">
            RustDeck
          </h1>
          <p className="mt-1 text-xs text-slate-400">
            开源自托管 RustDesk 控制平面
          </p>
        </div>

        <div className="rounded-2xl border border-slate-800/90 bg-slate-900/85 p-6 shadow-2xl shadow-black/50 backdrop-blur-md">
          {!pending2fa ? (
            <form onSubmit={handlePasswordSubmit} className="space-y-4">
              <div>
                <h2 className="text-base font-semibold text-slate-100">账号登录</h2>
                <p className="mt-0.5 text-xs text-slate-400">
                  使用自建控制台账号密码登录，支持原生 RustDesk 客户端同步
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
                  用户名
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
                  密码
                </span>
                <div className="relative">
                  <Lock className="pointer-events-none absolute top-1/2 left-3 h-4 w-4 -translate-y-1/2 text-slate-500" />
                  <input
                    type="password"
                    value={password}
                    onChange={(e) => setPassword(e.target.value)}
                    autoComplete="current-password"
                    placeholder="输入登录密码"
                    className="w-full rounded-xl border border-slate-700/90 bg-slate-950 py-2.5 pr-3 pl-9 text-sm text-slate-100 outline-none transition focus:border-blue-500 focus:ring-2 focus:ring-blue-500/20"
                  />
                </div>
              </label>

              <button
                type="submit"
                disabled={submitting}
                className="flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-semibold text-white shadow-lg shadow-blue-600/20 transition hover:bg-blue-500 disabled:opacity-50"
              >
                <KeyRound className="h-4 w-4" />
                <span>{submitting ? "正在验证..." : "登录控制台"}</span>
              </button>
            </form>
          ) : (
            <form onSubmit={handleTwoFaSubmit} className="space-y-4">
              <div className="flex items-start justify-between gap-2">
                <div>
                  <div className="flex items-center gap-1.5 text-emerald-400">
                    <ShieldCheck className="h-4 w-4" />
                    <span className="text-xs font-medium">双因素认证 (2FA)</span>
                  </div>
                  <h2 className="mt-1 text-base font-semibold text-slate-100">
                    验证身份 · {pending2fa.displayName}
                  </h2>
                  <p className="mt-0.5 text-xs text-slate-400">
                    请输入验证器 App 中的 6 位动态码，或输入 8 位备用恢复码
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
                  动态验证码 / 恢复码
                </span>
                <input
                  type="text"
                  inputMode="text"
                  value={tfaCode}
                  onChange={(e) => setTfaCode(e.target.value)}
                  autoComplete="one-time-code"
                  autoFocus
                  placeholder="例如 123456 或 XXXX-XXXX"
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
                  <span>返回</span>
                </button>
                <button
                  type="submit"
                  disabled={submitting}
                  className="flex flex-1 items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-semibold text-white transition hover:bg-blue-500 disabled:opacity-50"
                >
                  <ShieldCheck className="h-4 w-4" />
                  <span>{submitting ? "验证中..." : "验证并登录"}</span>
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
            title="点击复制 RustDesk 客户端 API 服务器地址"
          >
            <Globe className="h-3.5 w-3.5 shrink-0 text-cyan-400" />
            <span className="truncate">API Server: {origin}</span>
            <Copy className="h-3 w-3 shrink-0 text-slate-500" />
          </button>
        </div>
      </div>
    </div>
  );
}
