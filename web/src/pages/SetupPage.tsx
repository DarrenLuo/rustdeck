import { useCallback, useEffect, useRef, useState, type FormEvent } from "react";
import {
  AlertTriangle,
  Copy,
  Globe,
  Loader2,
  QrCode,
  RotateCcw,
  ShieldAlert,
  SlidersHorizontal,
} from "lucide-react";
import { generateClientConfig } from "../api/overview";
import type { ClientConfigResponse, ServerInfo } from "../api/types";
import { SetupMobileQrCard } from "../components/setup/SetupMobileQrCard";
import { SetupPlatformTabs } from "../components/setup/SetupPlatformTabs";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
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
  relayTouched?: boolean;
}

interface SetupPageProps {
  serverInfo?: ServerInfo;
}

function draftKey({ host, relay, api, key }: SetupDraft): string {
  return JSON.stringify([host.trim(), relay.trim(), api.trim(), key.trim()]);
}

function isLoopbackHost(raw: string): boolean {
  const trimmed = raw.trim().toLowerCase();
  if (!trimmed) return false;
  let host = trimmed;
  try {
    if (trimmed.includes("://")) {
      host = new URL(trimmed).hostname.toLowerCase();
    } else if (trimmed.startsWith("[")) {
      const end = trimmed.indexOf("]");
      host = end > 0 ? trimmed.slice(1, end) : trimmed;
    } else {
      host = trimmed.split(":")[0];
    }
  } catch {
    host = trimmed;
  }
  return (
    host === "localhost" ||
    host === "::1" ||
    host === "0.0.0.0" ||
    host.startsWith("127.")
  );
}

function loadDraft(defaults: SetupDraft): SetupDraft {
  try {
    const raw = localStorage.getItem(SETUP_DRAFT_KEY);
    if (!raw) return defaults;
    const parsed = JSON.parse(raw) as Partial<SetupDraft>;
    // Never let an empty saved draft string permanently mask non-empty server defaults
    // for required fields, while preserving an explicitly cleared optional relay field.
    const relayTouched = Boolean(parsed.relayTouched);
    return {
      host:
        typeof parsed.host === "string" && parsed.host.trim()
          ? parsed.host
          : defaults.host,
      relay:
        relayTouched && typeof parsed.relay === "string"
          ? parsed.relay
          : typeof parsed.relay === "string" && parsed.relay.trim()
            ? parsed.relay
            : defaults.relay,
      relayTouched,
      api:
        typeof parsed.api === "string" && parsed.api.trim()
          ? parsed.api
          : defaults.api,
      key:
        typeof parsed.key === "string" && parsed.key.trim()
          ? parsed.key
          : defaults.key,
    };
  } catch {
    return defaults;
  }
}

export function SetupPage({ serverInfo }: SetupPageProps) {
  const { t } = useI18n();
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
  const [generated, setGenerated] = useState<{ key: string; data: ClientConfigResponse } | null>(null);
  const [loading, setLoading] = useState(false);
  const config = !loading && generated?.key === draftKey(form) ? generated.data : null;
  const [error, setError] = useState("");
  const reqSeqRef = useRef(0);
  const abortRef = useRef<AbortController | null>(null);
  const hydratedRef = useRef(Boolean(serverInfo));

  useEffect(() => {
    if (!serverInfo) return;
    const defs = serverDefaults();
    if (!hydratedRef.current) {
      hydratedRef.current = true;
      setForm(loadDraft(defs));
      return;
    }
    // Backfill newly-available server defaults into untouched empty fields
    setForm((prev) => {
      const nextHost = prev.host.trim() ? prev.host : defs.host;
      const nextRelay =
        prev.relayTouched || prev.relay.trim() ? prev.relay : defs.relay;
      const nextKey = prev.key.trim() ? prev.key : defs.key;
      if (nextHost === prev.host && nextRelay === prev.relay && nextKey === prev.key) {
        return prev;
      }
      return { ...prev, host: nextHost, relay: nextRelay, key: nextKey };
    });
  }, [serverInfo, serverDefaults]);

  useEffect(() => {
    return () => {
      abortRef.current?.abort();
    };
  }, []);

  const invalidateDraft = (next: SetupDraft) => {
    ++reqSeqRef.current;
    abortRef.current?.abort();
    setGenerated(null);
    setLoading(Boolean(next.host.trim()));
    setError("");
    setForm(next);
  };

  const persistForm = (next: SetupDraft) => {
    invalidateDraft(next);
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
        abortRef.current?.abort();
        setLoading(false);
        setGenerated(null);
        setError("");
        return;
      }
      setLoading(true);
      setError("");
      abortRef.current?.abort();
      const ctrl = new AbortController();
      abortRef.current = ctrl;
      try {
        const res = await generateClientConfig(
          {
            host,
            relay: draft.relay.trim(),
            api: draft.api.trim(),
            key: draft.key.trim(),
          },
          ctrl.signal,
        );
        if (ctrl.signal.aborted || seq !== reqSeqRef.current) return;
        setGenerated({ key: draftKey(draft), data: res });
        if (notify) showToast(t("setup.generatedToast"), "success");
      } catch (err) {
        if (ctrl.signal.aborted || seq !== reqSeqRef.current) return;
        const msg =
          err instanceof Error ? err.message : t("setup.generateFailed");
        setGenerated(null);
        setError(msg);
        if (notify) showToast(msg, "error");
      } finally {
        if (seq === reqSeqRef.current) setLoading(false);
      }
    },
    [showToast, t],
  );

  useEffect(() => {
    if (!form.host.trim()) {
      reqSeqRef.current += 1;
      setGenerated(null);
      setError("");
      setLoading(false);
      return;
    }
    const timer = window.setTimeout(() => {
      void fetchConfig(form, false);
    }, 300);
    return () => {
      window.clearTimeout(timer);
      abortRef.current?.abort();
    };
  }, [form, fetchConfig]);

  const handleCopy = async (value: string, label: string) => {
    if (!value) return;
    const ok = await copyToClipboard(value);
    showToast(
      ok ? t("setup.copiedItem", { label }) : t("common.copyFailed"),
      ok ? "success" : "error",
    );
  };

  const handleFillHostname = () => persistForm({ ...form, host: hostname });

  const handleResetDefaults = () => {
    try {
      localStorage.removeItem(SETUP_DRAFT_KEY);
    } catch {
      // Ignore storage errors
    }
    invalidateDraft(serverDefaults());
    showToast(t("setup.resetToast"), "info");
  };

  const handleManualSubmit = (e: FormEvent) => {
    e.preventDefault();
    if (!form.host.trim()) {
      showToast(t("setup.errHostRequired"), "warning");
      return;
    }
    void fetchConfig(form, true);
  };

  const metaParts: string[] = [];
  if (serverInfo?.rendezvous_enabled) {
    metaParts.push(t("setup.builtinSignalingBadge"));
  }
  if (serverInfo?.builtin_relay_enabled) {
    metaParts.push(t("setup.builtinRelayBadge"));
  }
  metaParts.push(
    serverInfo?.auto_add_ab ? t("setup.autoAddAbOn") : t("setup.autoAddAbOff"),
  );
  metaParts.push(
    t("setup.onlineTimeout", {
      seconds: serverInfo?.online_timeout_secs ?? 90,
    }),
  );

  return (
    <div className="space-y-6">
      <section className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)] p-5">
        <div className="mb-4 flex flex-wrap items-center justify-between gap-2 border-b border-[var(--border-subtle)] pb-3.5">
          <div className="flex items-center gap-2">
            <SlidersHorizontal className="h-4 w-4 text-[var(--brand-ink)]" aria-hidden="true" />
            <h2 className="text-[15px] font-semibold tracking-[-0.015em] text-slate-100">
              {t("setup.generatorTitle")}
            </h2>
          </div>
          <p className="text-[13px] tabular-nums text-slate-400">
            {metaParts.join(" · ")}
          </p>
        </div>

        <form onSubmit={handleManualSubmit} className="space-y-4">
          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            <div>
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <label
                  htmlFor="setup-id-server"
                  className="text-xs font-medium text-slate-300"
                >
                  {t("setup.idServerLabel")}{" "}
                  <span className="text-rose-400">*</span>
                </label>
                <button
                  type="button"
                  onClick={handleFillHostname}
                  className="inline-flex items-center gap-1 rounded-md border border-blue-500/35 bg-blue-500/12 px-2 py-0.5 text-[11px] font-medium text-blue-300 hover:bg-blue-500/20"
                >
                  <Globe className="h-3 w-3" />
                  <span>{t("setup.fillHostnameBtn", { hostname })}</span>
                </button>
              </div>
              <input
                id="setup-id-server"
                type="text"
                value={form.host}
                onChange={(e) => persistForm({ ...form, host: e.target.value })}
                placeholder={t("setup.idServerPlaceholder", { hostname })}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>

            <div>
              <label
                htmlFor="setup-relay-server"
                className="mb-1.5 block text-xs font-medium text-slate-300"
              >
                {t("setup.relayServerLabel")}
              </label>
              <input
                id="setup-relay-server"
                type="text"
                value={form.relay}
                onChange={(e) =>
                  persistForm({
                    ...form,
                    relay: e.target.value,
                    relayTouched: true,
                  })
                }
                placeholder={t("setup.relayServerPlaceholder")}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>

            <div>
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <label
                  htmlFor="setup-api-server"
                  className="text-xs font-medium text-slate-300"
                >
                  {t("setup.apiServerLabel")}
                </label>
                <button
                  type="button"
                  disabled={loading}
                  onClick={() =>
                    handleCopy(form.api || origin, t("setup.labelApiUrl"))
                  }
                  className="inline-flex items-center gap-1 text-[11px] text-cyan-400 hover:text-cyan-300"
                >
                  <Copy className="h-3 w-3" />
                  <span>{t("setup.copyApiUrlBtn")}</span>
                </button>
              </div>
              <input
                id="setup-api-server"
                type="url"
                value={form.api}
                onChange={(e) => persistForm({ ...form, api: e.target.value })}
                placeholder={origin}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>

            <div>
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <label
                  htmlFor="setup-pub-key"
                  className="text-xs font-medium text-slate-300"
                >
                  {t("setup.keyLabel")}
                </label>
                {form.key.trim() && (
                  <button
                    type="button"
                    disabled={loading}
                    onClick={() =>
                      handleCopy(form.key.trim(), t("setup.keyCopyLabel"))
                    }
                    className="inline-flex items-center gap-1 text-[11px] text-cyan-400 hover:text-cyan-300"
                  >
                    <Copy className="h-3 w-3" />
                    <span>{t("setup.copyKeyBtn")}</span>
                  </button>
                )}
              </div>
              <input
                id="setup-pub-key"
                type="text"
                value={form.key}
                onChange={(e) => persistForm({ ...form, key: e.target.value })}
                placeholder={t("setup.keyPlaceholder")}
                className="w-full rounded-xl border border-slate-700 bg-slate-950 px-3 py-2 font-mono text-sm text-slate-100 outline-none focus:border-blue-500"
              />
            </div>
          </div>

          <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
            <div className="flex flex-wrap items-center gap-2">
              <button
                type="submit"
                disabled={loading}
                className="btn-brand-primary inline-flex items-center gap-1.5 rounded-lg px-3.5 py-2 text-[13px] font-semibold text-white disabled:opacity-50"
              >
                {loading ? (
                  <Loader2 className="h-3.5 w-3.5 animate-spin" />
                ) : (
                  <QrCode className="h-3.5 w-3.5" />
                )}
                <span>{t("setup.generateBtn")}</span>
              </button>
              <button
                type="button"
                onClick={handleResetDefaults}
                className="inline-flex items-center gap-1.5 rounded-lg border border-[var(--border-strong)] bg-[var(--surface-2)] px-3 py-2 text-[13px] font-medium text-slate-200 transition-colors hover:bg-[var(--surface-3)]"
              >
                <RotateCcw className="h-3.5 w-3.5" />
                <span>{t("setup.resetBtn")}</span>
              </button>
            </div>
            <span aria-live="polite" className="text-xs text-slate-400">
              {loading
                ? t("setup.statusGenerating")
                : error
                  ? t("setup.statusFailed")
                  : config
                    ? t("setup.statusReady")
                    : t("setup.statusWaiting")}
            </span>
          </div>
        </form>

        {(isLoopbackHost(form.host) || isLoopbackHost(form.api)) && (
          <div
            role="status"
            className="mt-4 flex items-start gap-2.5 rounded-xl border border-amber-500/35 bg-amber-500/10 p-3.5 text-xs leading-5 text-amber-200"
          >
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
            <div>
              <p className="font-semibold text-amber-100">
                {t("setup.loopbackWarnTitle")}
              </p>
              <p className="mt-0.5 text-amber-200/85">
                {t("setup.loopbackWarnDesc")}
              </p>
            </div>
          </div>
        )}

        {window.location.protocol !== "https:" && !isLoopbackHost(hostname) && (
          <div
            role="status"
            className="mt-3 flex items-start gap-2.5 rounded-xl border border-cyan-500/30 bg-cyan-500/10 p-3.5 text-xs leading-5 text-cyan-200"
          >
            <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-cyan-400" />
            <div>
              <p className="font-semibold text-cyan-100">
                {t("setup.httpWarnTitle")}
              </p>
              <p className="mt-0.5 text-cyan-200/85">
                {t("setup.httpWarnDesc")}
              </p>
            </div>
          </div>
        )}

        {!form.host.trim() ? (
          <div className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-amber-500/30 bg-amber-500/8 p-4">
            <div className="flex items-start gap-2.5 text-xs leading-5 text-amber-200">
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
              <div>
                <p className="font-semibold text-amber-100">
                  {t("setup.emptyHostTitle")}
                </p>
                <p className="mt-0.5 text-amber-200/80">
                  {t("setup.emptyHostDesc")}
                </p>
              </div>
            </div>
            <div className="flex items-center gap-2">
              <button
                type="button"
                onClick={handleFillHostname}
                className="rounded-lg bg-blue-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-blue-500"
              >
                {t("setup.useHostnameShort", { hostname })}
              </button>
              <button
                type="button"
                onClick={() =>
                  handleCopy(form.api || origin, t("setup.labelApiUrl"))
                }
                className="rounded-lg border border-slate-700 bg-slate-800 px-3 py-1.5 text-xs text-slate-200 hover:bg-slate-700"
              >
                {t("setup.copyApiOnlyBtn")}
              </button>
            </div>
          </div>
        ) : error ? (
          <div
            role="alert"
            className="mt-4 rounded-xl border border-rose-500/40 bg-rose-500/10 px-4 py-3 text-sm text-rose-300"
          >
            {error}
          </div>
        ) : config?.config_string ? (
          <div className="mt-5 border-t border-[var(--border-subtle)] pt-4">
            <div className="mb-2.5 flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-baseline gap-2 text-[13px]">
                <span className="font-semibold text-slate-100">
                  {t("setup.configStringLabel")}
                </span>
                <span className="text-slate-400">
                  {t("setup.configStringBadge")}
                </span>
              </div>
              <button
                type="button"
                onClick={() =>
                  handleCopy(config.config_string, t("setup.configStringLabel"))
                }
                className="btn-brand-primary inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 text-[13px] font-semibold text-white"
              >
                <Copy className="h-3.5 w-3.5" />
                <span>{t("setup.copyConfigFullBtn")}</span>
              </button>
            </div>
            <input
              type="text"
              readOnly
              aria-label={t("setup.configInputAria")}
              value={config.config_string}
              onFocus={(e) => e.currentTarget.select()}
              className="w-full rounded-lg border border-[var(--border-strong)] bg-[var(--surface-0)] px-3 py-2 font-mono text-[13px] text-cyan-300 outline-none"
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
              config &&
              handleCopy(config.config_string, t("setup.configStringLabel"))
            }
            onDownloaded={() => showToast(t("setup.qrDownloadedToast"), "success")}
          />
        </div>
      </div>

      <section className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)] p-5">
        <div className="grid grid-cols-1 gap-5 text-[13px] leading-relaxed text-slate-400 md:grid-cols-3">
          <div>
            <h3 className="mb-1 font-semibold text-slate-200">
              {t("setup.infoPortsTitle")}
            </h3>
            <p>
              <code className="text-slate-200">hbbs</code>
              {t("setup.infoPortsHbbsTail")}
              <code className="text-slate-200">hbbr</code>
              {t("setup.infoPortsHbbrTail")}
              <code className="text-slate-200">
                {t("setup.infoPortsApiLabel")}
              </code>
              {t("setup.infoPortsApiTail")}
            </p>
          </div>
          <div>
            <h3 className="mb-1 font-semibold text-slate-200">
              {t("setup.infoHttpsTitle")}
            </h3>
            <p>
              {t("setup.infoHttpsPrefix")}{" "}
              <code className="text-slate-200">
                {t("setup.infoHttpsApiCode")}
              </code>{" "}
              {t("setup.infoHttpsMiddle")}{" "}
              <code className="text-cyan-300">{form.api || origin}</code>
              {t("setup.infoHttpsSuffix")}
            </p>
          </div>
          <div>
            <h3 className="mb-1 font-semibold text-slate-200">
              {t("setup.infoPublicRelayTitle")}
            </h3>
            <p>{t("setup.infoPublicRelayDesc")}</p>
          </div>
        </div>
      </section>
    </div>
  );
}
