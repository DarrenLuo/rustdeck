import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import {
  AlertTriangle,
  Copy,
  Globe,
  QrCode,
  RotateCcw,
  SlidersHorizontal,
} from "lucide-react";
import { generateClientConfig } from "../api/overview";
import type { ClientConfigResponse, ServerInfo } from "../api/types";
import { SetupMobileQrCard } from "../components/setup/SetupMobileQrCard";
import { SetupPlatformTabs } from "../components/setup/SetupPlatformTabs";
import { ToneBadge } from "../components/StatusBadge";
import { useToast } from "../components/ToastProvider";
import {
  copyToClipboard,
  detectClientOs,
  getCurrentHostname,
  type DesktopOs,
} from "../utils/format";

const SETUP_DRAFT_KEY = "rd_setup_draft";

interface SetupDraft {
  host: string;
  relay: string;
  api: string;
  key: string;
}

interface SetupPageProps {
  serverInfo?: ServerInfo;
}

function loadDraft(defaults: SetupDraft): SetupDraft {
  try {
    const raw = localStorage.getItem(SETUP_DRAFT_KEY);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw) as Partial<SetupDraft>;
    return {
      host: typeof parsed.host === "string" ? parsed.host : defaults.host,
      relay: typeof parsed.relay === "string" ? parsed.relay : defaults.relay,
      api: typeof parsed.api === "string" && parsed.api ? parsed.api : defaults.api,
      key: typeof parsed.key === "string" ? parsed.key : defaults.key,
    };
  } catch {
    return defaults;
  }
}

export function SetupPage({ serverInfo }: SetupPageProps) {
  const { showToast } = useToast();
  const origin = window.location.origin;
  const hostname = getCurrentHostname();

  const serverDefaults = useCallback(
    (): SetupDraft => ({
      host: (serverInfo?.id_server || "").trim(),
      relay: (serverInfo?.relay_server || "").trim(),
      api: origin,
      key: (serverInfo?.key || "").trim(),
    }),
    [serverInfo, origin],
  );

  const [form, setForm] = useState<SetupDraft>(() => loadDraft(serverDefaults()));
  const [platform, setPlatform] = useState<DesktopOs>(() => detectClientOs());
  const [config, setConfig] = useState<ClientConfigResponse | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState("");
  const reqSeqRef = useRef(0);
  const hydratedRef = useRef(Boolean(serverInfo));

  useEffect(() => {
    if (!serverInfo || hydratedRef.current) return;
    hydratedRef.current = true;
    if (!localStorage.getItem(SETUP_DRAFT_KEY)) {
      setForm(serverDefaults());
    }
  }, [serverInfo, serverDefaults]);

  const persistForm = (next: SetupDraft) => {
    setForm(next);
    try {
      localStorage.setItem(SETUP_DRAFT_KEY, JSON.stringify(next));
    } catch {
      // Ignore storage errors
    }
  };

  const fetchConfig = useCallback(
    async (draft: SetupDraft, notify = false) => {
      const host = draft.host.trim();
      const seq = ++reqSeqRef.current;
      if (!host) {
        setLoading(false);
        setConfig(null);
        setError("");
        return;
      }
      setLoading(true);
      setError("");
      try {
        const res = await generateClientConfig({
          host,
          relay: draft.relay.trim(),
          api: draft.api.trim(),
          key: draft.key.trim(),
        });
        if (seq !== reqSeqRef.current) return;
        setConfig(res);
        if (notify) showToast("已生成最新配置串与二维码", "success");
      } catch (err) {
        if (seq !== reqSeqRef.current) return;
        const msg = err instanceof Error ? err.message : "生成配置失败";
        setConfig(null);
        setError(msg);
        if (notify) showToast(msg, "error");
      } finally {
        if (seq === reqSeqRef.current) setLoading(false);
      }
    },
    [showToast],
  );

  useEffect(() => {
    if (!form.host.trim()) {
      reqSeqRef.current += 1;
      setConfig(null);
      setError("");
      setLoading(false);
      return;
    }
    const timer = window.setTimeout(() => {
      void fetchConfig(form, false);
    }, 300);
    return () => window.clearTimeout(timer);
  }, [form, fetchConfig]);

  const handleCopy = async (value: string, label: string) => {
    if (!value) return;
    const ok = await copyToClipboard(value);
    showToast(ok ? `已复制${label}` : "复制失败", ok ? "success" : "error");
  };

  const handleFillHostname = () => persistForm({ ...form, host: hostname });

  const handleResetDefaults = () => {
    try {
      localStorage.removeItem(SETUP_DRAFT_KEY);
    } catch {
      // Ignore storage errors
    }
    setForm(serverDefaults());
    showToast("已重置为服务端默认配置", "info");
  };

  const handleManualSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!form.host.trim()) {
      showToast("请先填写 ID 服务器 (hbbs)", "warning");
      return;
    }
    void fetchConfig(form, true);
  };

  return (
    <div className="space-y-6">
      <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
        <div className="mb-4 flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <SlidersHorizontal className="h-4 w-4 text-blue-400" />
            <h2 className="text-sm font-semibold text-slate-100">
              一键生成导入配置与二维码
            </h2>
          </div>
          <div className="flex flex-wrap items-center gap-2">
            <ToneBadge tone={serverInfo?.auto_add_ab ? "emerald" : "slate"}>
              自动加入地址簿：{serverInfo?.auto_add_ab ? "开启" : "关闭"}
            </ToneBadge>
            <ToneBadge tone="slate" className="font-mono">
              在线超时：{serverInfo?.online_timeout_secs ?? 90}s
            </ToneBadge>
          </div>
        </div>

        <form onSubmit={handleManualSubmit} className="space-y-4">
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            <div>
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <label className="text-xs font-medium text-slate-300">
                  ID 服务器 (hbbs) <span className="text-rose-400">*</span>
                </label>
                <button
                  type="button"
                  onClick={handleFillHostname}
                  className="inline-flex items-center gap-1 rounded-md border border-blue-500/35 bg-blue-500/12 px-2 py-0.5 text-[11px] font-medium text-blue-300 hover:bg-blue-500/20"
                >
                  <Globe className="h-3 w-3" />
                  <span>填入当前主机名 ({hostname})</span>
                </button>
              </div>
              <input
                type="text"
                value={form.host}
                onChange={(e) => persistForm({ ...form, host: e.target.value })}
                placeholder={`例如 ${hostname} 或自定义域名 / IP`}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>

            <div>
              <label className="mb-1.5 block text-xs font-medium text-slate-300">
                中继服务器 (hbbr · 可选)
              </label>
              <input
                type="text"
                value={form.relay}
                onChange={(e) => persistForm({ ...form, relay: e.target.value })}
                placeholder="留空即可，由 hbbs -r 自动下发"
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>

            <div>
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <label className="text-xs font-medium text-slate-300">
                  API 服务器（账号与地址簿）
                </label>
                <button
                  type="button"
                  onClick={() => handleCopy(form.api || origin, "API 服务器地址")}
                  className="inline-flex items-center gap-1 text-[11px] text-cyan-400 hover:text-cyan-300"
                >
                  <Copy className="h-3 w-3" />
                  <span>复制地址</span>
                </button>
              </div>
              <input
                type="url"
                value={form.api}
                onChange={(e) => persistForm({ ...form, api: e.target.value })}
                placeholder={origin}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>

            <div>
              <label className="mb-1.5 block text-xs font-medium text-slate-300">
                Key (id_ed25519.pub 公钥 · 强烈建议)
              </label>
              <input
                type="text"
                value={form.key}
                onChange={(e) => persistForm({ ...form, key: e.target.value })}
                placeholder="填写服务端 id_ed25519.pub 内容"
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="submit"
                className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-3.5 py-2 text-xs font-medium text-white hover:bg-blue-500"
              >
                <QrCode className="h-3.5 w-3.5" />
                <span>立即生成</span>
              </button>
              <button
                type="button"
                onClick={handleResetDefaults}
                className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-3 py-2 text-xs font-medium text-slate-200 hover:bg-slate-700"
              >
                <RotateCcw className="h-3.5 w-3.5" />
                <span>重置为服务端默认</span>
              </button>
            </div>
            <span className="text-xs text-slate-400">
              {loading
                ? "正在实时生成配置与二维码..."
                : error
                  ? "生成失败，请检查参数"
                  : config
                    ? "配置与二维码已就绪（修改参数自动防抖刷新）"
                    : "等待填写 ID 服务器 (hbbs)"}
            </span>
          </div>
        </form>

        {!form.host.trim() ? (
          <div className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-amber-500/30 bg-amber-500/8 p-4">
            <div className="flex items-start gap-2.5 text-xs leading-5 text-amber-200">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
              <div>
                <p className="font-semibold text-amber-100">
                  填写 ID 服务器 (hbbs) 后即可一键生成导入配置串与手机二维码
                </p>
                <p className="mt-0.5 text-amber-200/80">
                  若仅使用官方公共中继（未自建 hbbs/hbbr），只需在客户端填写 API 服务器并登录即可同步设备与地址簿。
                </p>
              </div>
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={handleFillHostname}
                className="rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-blue-500"
              >
                填入 {hostname}
              </button>
              <button
                type="button"
                onClick={() => handleCopy(form.api || origin, "API 服务器地址")}
                className="rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
              >
                仅复制 API 地址
              </button>
            </div>
          </div>
        ) : error ? (
          <div className="mt-4 rounded-xl border border-rose-500/40 bg-rose-500/10 px-4 py-3 text-sm text-rose-300">
            {error}
          </div>
        ) : config?.config_string ? (
          <div className="mt-4 rounded-xl border border-blue-500/30 bg-slate-950/80 p-3.5">
            <div className="mb-2 flex flex-wrap items-center justify-between gap-2">
              <div className="flex items-center gap-2 text-xs font-medium text-slate-200">
                <span>官方通用配置串</span>
                <ToneBadge tone="blue">Windows / macOS / Linux / 手机通用</ToneBadge>
              </div>
              <button
                type="button"
                onClick={() => handleCopy(config.config_string, "官方通用配置串")}
                className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-blue-500"
              >
                <Copy className="h-3.5 w-3.5" />
                <span>一键复制配置串</span>
              </button>
            </div>
            <input
              type="text"
              readOnly
              value={config.config_string}
              onFocus={(e) => e.currentTarget.select()}
              className="w-full rounded-lg border border-slate-800 bg-slate-900 px-3 py-2 font-mono text-xs text-cyan-200 outline-none"
            />
          </div>
        ) : null}
      </section>

      <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
        <div className="lg:col-span-7">
          <SetupPlatformTabs
            platform={platform}
            onSelectPlatform={setPlatform}
            config={config}
            onCopy={handleCopy}
          />
        </div>
        <div className="lg:col-span-5">
          <SetupMobileQrCard
            config={config}
            loading={loading}
            onCopyConfig={() =>
              config && handleCopy(config.config_string, "官方通用配置串")
            }
            onDownloaded={() => showToast("已下载二维码 SVG", "success")}
          />
        </div>
      </div>

      <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
        <div className="grid grid-cols-1 gap-4 text-xs leading-5 text-slate-400 md:grid-cols-3">
          <div>
            <h4 className="mb-1 font-semibold text-slate-200">防火墙与端口说明</h4>
            <p>
              <code className="text-slate-200">hbbs</code>: TCP 21115/21116/21118 + UDP 21116；
              <code className="text-slate-200">hbbr</code>: TCP 21117/21119；
              <code className="text-slate-200">API 控制台</code>: TCP 21114（或反向代理 443）。
            </p>
          </div>
          <div>
            <h4 className="mb-1 font-semibold text-slate-200">HTTPS 反向代理建议</h4>
            <p>
              公网部署建议通过 Nginx / Caddy 为 API 配置 HTTPS，并将{" "}
              <code className="text-slate-200">API 服务器</code> 设为{" "}
              <code className="text-cyan-300">{form.api || origin}</code>。
            </p>
          </div>
          <div>
            <h4 className="mb-1 font-semibold text-slate-200">使用官方公共中继</h4>
            <p>
              若未自建 hbbs/hbbr，留空 ID/中继服务器，仅在客户端「网络设置 → API 服务器」填入本控制台地址并登录即可同步设备与地址簿。
            </p>
          </div>
        </div>
      </section>
    </div>
  );
}
