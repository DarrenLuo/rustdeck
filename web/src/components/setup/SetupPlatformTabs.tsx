import { useRef, type KeyboardEvent } from "react";
import { Apple, Copy, Monitor, Shield, Terminal } from "lucide-react";
import type { ClientConfigResponse } from "../../api/types";
import { useI18n } from "../../i18n";
import type { DesktopOs } from "../../utils/format";
import { ToneBadge } from "../StatusBadge";

interface SetupPlatformTabsProps {
  platform: DesktopOs;
  onSelectPlatform: (os: DesktopOs) => void;
  config: ClientConfigResponse | null;
  onCopy: (value: string, label: string) => void;
}

function CodeBlock({
  title,
  value,
  ready,
  onCopy,
}: {
  title: string;
  value: string;
  ready: boolean;
  onCopy: () => void;
}) {
  const { t } = useI18n();
  return (
    <div className="overflow-hidden rounded-xl border border-slate-800 bg-slate-950">
      <div className="flex items-center justify-between border-b border-slate-800/80 bg-slate-900/70 px-3 py-2 text-xs text-slate-400">
        <span className="inline-flex items-center gap-1.5 font-medium">
          <Terminal className="h-3.5 w-3.5 text-cyan-400" />
          <span>{title}</span>
        </span>
        <button
          type="button"
          disabled={!ready}
          onClick={onCopy}
          className="inline-flex items-center gap-1 rounded-md border border-slate-700 bg-slate-800 px-2 py-1 text-[11px] text-slate-200 hover:bg-slate-700 disabled:opacity-40"
        >
          <Copy className="h-3 w-3" />
          <span>{t("common.copy")}</span>
        </button>
      </div>
      <pre
        className={`overflow-x-auto p-3 font-mono text-xs leading-5 ${
          ready ? "text-cyan-200" : "text-slate-500"
        }`}
      >
        {ready ? value : t("setup.platform.codePlaceholder")}
      </pre>
    </div>
  );
}

export function SetupPlatformTabs({
  platform,
  onSelectPlatform,
  config,
  onCopy,
}: SetupPlatformTabsProps) {
  const { t } = useI18n();
  const ready = Boolean(config?.config_string);

  const tabs: Array<{ id: DesktopOs; label: string; Icon: typeof Monitor }> = [
    { id: "windows", label: "Windows", Icon: Monitor },
    { id: "macos", label: "macOS", Icon: Apple },
    { id: "linux", label: "Linux", Icon: Terminal },
  ];
  const tabRefs = useRef<Array<HTMLButtonElement | null>>([]);

  const handleTabKeyDown = (e: KeyboardEvent<HTMLButtonElement>, idx: number) => {
    let nextIdx = idx;
    if (e.key === "ArrowRight") nextIdx = (idx + 1) % tabs.length;
    else if (e.key === "ArrowLeft") nextIdx = (idx - 1 + tabs.length) % tabs.length;
    else if (e.key === "Home") nextIdx = 0;
    else if (e.key === "End") nextIdx = tabs.length - 1;
    else return;
    e.preventDefault();
    onSelectPlatform(tabs[nextIdx].id);
    tabRefs.current[nextIdx]?.focus();
  };

  return (
    <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800/80 px-5 py-4">
        <h2 className="text-sm font-semibold text-slate-100">
          {t("setup.platform.title")}
        </h2>
        <div
          role="tablist"
          aria-label={t("setup.platform.tabsAria")}
          className="inline-flex rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs"
        >
          {tabs.map(({ id, label, Icon }, idx) => {
            const active = platform === id;
            return (
              <button
                key={id}
                ref={(el) => {
                  tabRefs.current[idx] = el;
                }}
                id={`setup-tab-${id}`}
                type="button"
                role="tab"
                aria-selected={active}
                aria-controls="setup-platform-panel"
                tabIndex={active ? 0 : -1}
                onClick={() => onSelectPlatform(id)}
                onKeyDown={(e) => handleTabKeyDown(e, idx)}
                className={`inline-flex items-center gap-1.5 rounded-lg px-3 py-1.5 font-medium transition ${
                  active
                    ? "bg-blue-600 text-white"
                    : "text-slate-400 hover:text-slate-200"
                }`}
              >
                <Icon className="h-3.5 w-3.5" />
                <span>{label}</span>
              </button>
            );
          })}
        </div>
      </div>

      <div
        id="setup-platform-panel"
        role="tabpanel"
        aria-labelledby={`setup-tab-${platform}`}
        className="space-y-4 p-5"
      >
        {/* Method 1: Clipboard Import (common across all 3 platforms) */}
        <div className="space-y-3 rounded-xl border border-emerald-500/25 bg-emerald-500/5 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <h3 className="text-sm font-semibold text-slate-100">
                {t("setup.platform.method1Title")}
              </h3>
              <ToneBadge tone="emerald">
                {t("setup.platform.recommendedBadge")}
              </ToneBadge>
            </div>
            <button
              type="button"
              disabled={!ready}
              onClick={() =>
                config &&
                onCopy(config.config_string, t("setup.configStringLabel"))
              }
              className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-40"
            >
              <Copy className="h-3.5 w-3.5" />
              <span>{t("setup.copyConfigShortBtn")}</span>
            </button>
          </div>
          <ol className="space-y-2 text-xs leading-5 text-slate-300">
            <li>
              <span className="mr-2 inline-flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/20 font-mono text-[11px] font-bold text-emerald-300">
                1
              </span>
              {t("setup.platform.method1Step1")}
            </li>
            <li>
              <span className="mr-2 inline-flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/20 font-mono text-[11px] font-bold text-emerald-300">
                2
              </span>
              {t("setup.platform.method1Step2Before")}
              <strong className="text-slate-100">
                {t("setup.platform.method1Step2Bold")}
              </strong>
              {t("setup.platform.method1Step2After")}
            </li>
            <li>
              <span className="mr-2 inline-flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/20 font-mono text-[11px] font-bold text-emerald-300">
                3
              </span>
              {t("setup.platform.method1Step3")}
            </li>
          </ol>
        </div>

        {/* Platform-specific methods */}
        {platform === "windows" && (
          <>
            <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <h3 className="text-sm font-semibold text-slate-100">
                    {t("setup.platform.winRenameTitle")}
                  </h3>
                  <ToneBadge tone="blue">
                    {t("setup.platform.winRenameBadge")}
                  </ToneBadge>
                </div>
              </div>
              <p className="text-xs leading-5 text-slate-400">
                {t("setup.platform.winRenameDescBefore")}
                <code className="text-slate-200">rustdesk.exe</code>
                {t("setup.platform.winRenameDescAfter")}
              </p>
              <CodeBlock
                title={t("setup.platform.winExeBlockTitle")}
                value={config?.windows_exe_name ?? ""}
                ready={ready}
                onCopy={() =>
                  config &&
                  onCopy(
                    config.windows_exe_name,
                    t("setup.platform.copyWinExeLabel"),
                  )
                }
              />
            </div>

            <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
              <div className="flex items-center gap-2">
                <h3 className="text-sm font-semibold text-slate-100">
                  {t("setup.platform.winPsTitle")}
                </h3>
                <ToneBadge tone="amber">
                  {t("setup.platform.winPsBadge")}
                </ToneBadge>
              </div>
              <CodeBlock
                title="PowerShell (Admin)"
                value={config?.windows_cmd ?? ""}
                ready={ready}
                onCopy={() =>
                  config &&
                  onCopy(config.windows_cmd, t("setup.platform.copyWinPsLabel"))
                }
              />
            </div>
          </>
        )}

        {platform === "macos" && (
          <>
            <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
              <div className="flex items-center gap-2">
                <h3 className="text-sm font-semibold text-slate-100">
                  {t("setup.platform.cliMethodTitle")}
                </h3>
                <ToneBadge tone="blue">Terminal</ToneBadge>
              </div>
              <CodeBlock
                title="macOS Terminal (zsh / bash)"
                value={config?.macos_cmd ?? ""}
                ready={ready}
                onCopy={() =>
                  config &&
                  onCopy(config.macos_cmd, t("setup.platform.copyMacCmdLabel"))
                }
              />
            </div>

            <div className="flex items-start gap-2.5 rounded-xl border border-amber-500/30 bg-amber-500/8 p-3.5 text-xs leading-5 text-amber-200">
              <Shield className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
              <span>
                <strong>{t("setup.platform.macPermTitle")}</strong>
                {t("setup.platform.macPermBefore")}
                <strong>{t("setup.platform.macPermAcc")}</strong>
                {t("setup.platform.macPermAnd")}
                <strong>{t("setup.platform.macPermScreen")}</strong>
                {t("setup.platform.macPermAfter")}
              </span>
            </div>
          </>
        )}

        {platform === "linux" && (
          <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
            <div className="flex items-center gap-2">
              <h3 className="text-sm font-semibold text-slate-100">
                {t("setup.platform.cliMethodTitle")}
              </h3>
              <ToneBadge tone="blue">
                {t("setup.platform.linuxCliBadge")}
              </ToneBadge>
            </div>
            <CodeBlock
              title="Linux Shell"
              value={config?.linux_cmd ?? ""}
              ready={ready}
              onCopy={() =>
                config &&
                onCopy(config.linux_cmd, t("setup.platform.copyLinuxCmdLabel"))
              }
            />
          </div>
        )}
      </div>
    </section>
  );
}
