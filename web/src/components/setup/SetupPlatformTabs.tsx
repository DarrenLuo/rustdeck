import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import { Apple, Copy, Download, Monitor, Shield, Terminal } from "lucide-react";
import type { ClientConfigResponse } from "../../api/types";
import { useI18n } from "../../i18n";
import type { DesktopOs } from "../../utils/format";
import { PasswordInput } from "../PasswordInput";

function escapePsSingle(val: string): string {
  return val.replace(/'/g, "''");
}

function escapeShSingle(val: string): string {
  return val.replace(/'/g, `'\\''`);
}

function buildProvisioningScript(
  platform: DesktopOs,
  config: ClientConfigResponse,
  opts: { autoInstall: boolean; permanentPassword: string },
): { filename: string; title: string; content: string } {
  const cfg = config.config_string;
  const pw = opts.permanentPassword;

  if (platform === "windows") {
    const lines = [
      "# RustDeck Silent Fleet Provisioning Script (Windows PowerShell Admin)",
      "$ErrorActionPreference = 'Stop'",
      `$ConfigStr = '${escapePsSingle(cfg)}'`,
      "$Exe = Join-Path $env:ProgramFiles 'RustDesk\\rustdesk.exe'",
    ];
    if (opts.autoInstall) {
      lines.push(
        "if (-not (Test-Path $Exe)) {",
        "  Write-Host 'Installing RustDesk via winget...'",
        "  winget install --id RustDesk.RustDesk --silent --accept-package-agreements --accept-source-agreements",
        "}",
      );
    }
    lines.push(
      "if (-not (Test-Path $Exe)) { throw 'RustDesk executable not found at Program Files\\RustDesk\\rustdesk.exe' }",
      "& $Exe --config $ConfigStr",
    );
    if (pw) {
      lines.push(`& $Exe --password '${escapePsSingle(pw)}'`);
    }
    lines.push(
      "Restart-Service -Name 'RustDesk' -ErrorAction SilentlyContinue",
      "Write-Host 'RustDesk provisioned for RustDeck.'",
    );
    return {
      filename: "rustdeck-provision-windows.ps1",
      title: "PowerShell Provisioning Script (.ps1)",
      content: lines.join("\n"),
    };
  }

  if (platform === "macos") {
    const lines = [
      "#!/usr/bin/env bash",
      "# RustDeck Silent Fleet Provisioning Script (macOS)",
      "set -euo pipefail",
      `CONFIG_STR='${escapeShSingle(cfg)}'`,
      'APP_BIN="/Applications/RustDesk.app/Contents/MacOS/RustDesk"',
    ];
    if (opts.autoInstall) {
      lines.push(
        'if [ ! -x "$APP_BIN" ]; then',
        '  echo "Installing RustDesk via Homebrew Cask..."',
        "  brew install --cask rustdesk",
        "fi",
      );
    }
    lines.push('"$APP_BIN" --config "$CONFIG_STR"');
    if (pw) {
      lines.push(`sudo "$APP_BIN" --password '${escapeShSingle(pw)}'`);
    }
    lines.push('echo "RustDesk provisioned for RustDeck."');
    return {
      filename: "rustdeck-provision-macos.sh",
      title: "macOS Provisioning Script (.sh)",
      content: lines.join("\n"),
    };
  }

  const lines = [
    "#!/usr/bin/env bash",
    "# RustDeck Silent Fleet Provisioning Script (Linux)",
    "set -euo pipefail",
    `CONFIG_STR='${escapeShSingle(cfg)}'`,
  ];
  if (opts.autoInstall) {
    lines.push(
      "if ! command -v rustdesk >/dev/null 2>&1; then",
      '  echo "RustDesk not found — fetching latest release package..."',
      '  ARCH="$(uname -m)"',
      '  case "$ARCH" in x86_64) RARCH="x86_64" ;; aarch64|arm64) RARCH="aarch64" ;; *) echo "Unsupported arch: $ARCH"; exit 1 ;; esac',
      '  TAG="$(curl -fsSL https://api.github.com/repos/rustdesk/rustdesk/releases/latest | sed -n \'s/.*"tag_name":[[:space:]]*"\\([^"]*\\)".*/\\1/p\' | head -n1)"',
      "  if command -v apt-get >/dev/null 2>&1; then",
      '    curl -fsSL -o /tmp/rustdesk.deb "https://github.com/rustdesk/rustdesk/releases/download/${TAG}/rustdesk-${TAG}-${RARCH}.deb"',
      "    sudo apt-get update -qq && sudo apt-get install -y /tmp/rustdesk.deb",
      "    rm -f /tmp/rustdesk.deb",
      "  elif command -v dnf >/dev/null 2>&1; then",
      '    curl -fsSL -o /tmp/rustdesk.rpm "https://github.com/rustdesk/rustdesk/releases/download/${TAG}/rustdesk-${TAG}-0.${RARCH}.rpm"',
      "    sudo dnf install -y /tmp/rustdesk.rpm",
      "    rm -f /tmp/rustdesk.rpm",
      "  else",
      '    echo "Install rustdesk package manually for this distribution." && exit 1',
      "  fi",
      "fi",
    );
  }
  lines.push('rustdesk --config "$CONFIG_STR"');
  if (pw) {
    lines.push(`sudo rustdesk --password '${escapeShSingle(pw)}'`);
  }
  lines.push(
    "sudo systemctl restart rustdesk 2>/dev/null || true",
    'echo "RustDesk provisioned for RustDeck."',
  );
  return {
    filename: "rustdeck-provision-linux.sh",
    title: "Linux Provisioning Script (.sh)",
    content: lines.join("\n"),
  };
}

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
  const [autoInstall, setAutoInstall] = useState(true);
  const [permanentPassword, setPermanentPassword] = useState("");

  const provisioning = useMemo(() => {
    if (!config?.config_string) return null;
    return buildProvisioningScript(platform, config, {
      autoInstall,
      permanentPassword,
    });
  }, [platform, config, autoInstall, permanentPassword]);

  const handleDownloadScript = () => {
    if (!provisioning) return;
    const blob = new Blob([`${provisioning.content}\n`], {
      type: "text/plain;charset=utf-8",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = provisioning.filename;
    a.click();
    URL.revokeObjectURL(url);
  };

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
    <section className="rounded-xl border border-[var(--border-subtle)] bg-[var(--surface-1)]">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-[var(--border-subtle)] px-5 py-3.5">
        <h2 className="text-[15px] font-semibold tracking-[-0.015em] text-slate-100">
          {t("setup.platform.title")}
        </h2>
        <div
          role="tablist"
          aria-label={t("setup.platform.tabsAria")}
          className="inline-flex rounded-lg border border-[var(--border-subtle)] bg-[var(--surface-2)] p-0.5 text-[13px]"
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
                className={`inline-flex items-center gap-1.5 rounded-md px-3 py-1.5 font-medium transition-colors ${
                  active
                    ? "bg-[var(--surface-1)] text-slate-100 shadow-xs ring-1 ring-inset ring-[var(--border-strong)]"
                    : "text-slate-400 hover:text-slate-100"
                }`}
              >
                <Icon className="h-3.5 w-3.5" aria-hidden="true" />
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
        className="divide-y divide-[var(--border-subtle)]"
      >
        {/* Method 1: Clipboard Import (common across all 3 platforms) */}
        <div className="space-y-3 p-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-baseline gap-2">
              <h3 className="text-sm font-semibold text-slate-100">
                {t("setup.platform.method1Title")}
              </h3>
              <span className="text-[13px] font-medium text-emerald-300">
                {t("setup.platform.recommendedBadge")}
              </span>
            </div>
            <button
              type="button"
              disabled={!ready}
              onClick={() =>
                config &&
                onCopy(config.config_string, t("setup.configStringLabel"))
              }
              className="inline-flex items-center gap-1.5 rounded-lg border border-emerald-500/35 bg-emerald-500/12 px-3 py-1.5 text-[13px] font-medium text-emerald-200 transition-colors hover:bg-emerald-500/20 disabled:opacity-40"
            >
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{t("setup.copyConfigShortBtn")}</span>
            </button>
          </div>
          <ol className="space-y-2 text-[13px] leading-relaxed text-slate-300">
            <li>
              <span className="mr-2 font-mono text-[13px] font-semibold text-emerald-400">
                1.
              </span>
              {t("setup.platform.method1Step1")}
            </li>
            <li>
              <span className="mr-2 font-mono text-[13px] font-semibold text-emerald-400">
                2.
              </span>
              {t("setup.platform.method1Step2Before")}
              <strong className="text-slate-100">
                {t("setup.platform.method1Step2Bold")}
              </strong>
              {t("setup.platform.method1Step2After")}
            </li>
            <li>
              <span className="mr-2 font-mono text-[13px] font-semibold text-emerald-400">
                3.
              </span>
              {t("setup.platform.method1Step3")}
            </li>
          </ol>
        </div>

        {/* Platform-specific methods */}
        {platform === "windows" && (
          <>
            <div className="space-y-2.5 p-5">
              <div className="flex flex-wrap items-baseline gap-2">
                <h3 className="text-sm font-semibold text-slate-100">
                  {t("setup.platform.winRenameTitle")}
                </h3>
                <span className="text-[13px] text-slate-400">
                  {t("setup.platform.winRenameBadge")}
                </span>
              </div>
              <p className="text-[13px] leading-relaxed text-slate-400">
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

            <div className="space-y-2.5 p-5">
              <div className="flex flex-wrap items-baseline gap-2">
                <h3 className="text-sm font-semibold text-slate-100">
                  {t("setup.platform.winPsTitle")}
                </h3>
                <span className="text-[13px] text-amber-300">
                  {t("setup.platform.winPsBadge")}
                </span>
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
            <div className="space-y-2.5 p-5">
              <div className="flex flex-wrap items-baseline gap-2">
                <h3 className="text-sm font-semibold text-slate-100">
                  {t("setup.platform.cliMethodTitle")}
                </h3>
                <span className="text-[13px] text-slate-400">Terminal</span>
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

            <div className="p-5">
              <div className="flex items-start gap-2.5 rounded-lg border border-amber-500/30 bg-amber-500/8 p-3.5 text-[13px] leading-relaxed text-amber-200">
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
            </div>
          </>
        )}

        {platform === "linux" && (
          <div className="space-y-2.5 p-5">
            <div className="flex flex-wrap items-baseline gap-2">
              <h3 className="text-sm font-semibold text-slate-100">
                {t("setup.platform.cliMethodTitle")}
              </h3>
              <span className="text-[13px] text-slate-400">
                {t("setup.platform.linuxCliBadge")}
              </span>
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

        {/* Silent Fleet Provisioning Script Generator (Windows / macOS / Linux) */}
        <div className="space-y-3 p-5">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex flex-wrap items-baseline gap-2">
              <h3 className="text-sm font-semibold text-slate-100">
                {t("setup.provision.title")}
              </h3>
              <span className="text-[13px] text-cyan-300">
                {t("setup.provision.badge")}
              </span>
            </div>
            <button
              type="button"
              disabled={!provisioning}
              onClick={handleDownloadScript}
              className="inline-flex items-center gap-1.5 rounded-lg border border-cyan-500/35 bg-cyan-500/12 px-3 py-1.5 text-[13px] font-medium text-cyan-200 transition-colors hover:bg-cyan-500/20 disabled:opacity-40"
            >
              <Download className="h-3.5 w-3.5" aria-hidden="true" />
              <span>{t("setup.provision.downloadBtn")}</span>
            </button>
          </div>
          <p className="text-[13px] leading-relaxed text-slate-400">
            {t("setup.provision.desc")}
          </p>

          <div className="grid gap-3 sm:grid-cols-2">
            <label className="flex items-center gap-2.5 rounded-lg border border-[var(--border-strong)] bg-[var(--surface-0)] px-3 py-2 text-[13px] text-slate-200">
              <input
                type="checkbox"
                checked={autoInstall}
                onChange={(e) => setAutoInstall(e.target.checked)}
                className="h-4 w-4 rounded border-slate-600 bg-slate-900"
              />
              <span>{t("setup.provision.autoInstallLabel")}</span>
            </label>
            <div>
              <PasswordInput
                value={permanentPassword}
                onChange={(e) => setPermanentPassword(e.target.value)}
                placeholder={t("setup.provision.passwordPlaceholder")}
                aria-label={t("setup.provision.passwordPlaceholder")}
                autoComplete="new-password"
                className="w-full rounded-lg border border-[var(--border-strong)] bg-[var(--surface-0)] py-2 pl-3 text-[13px] text-slate-100 outline-none transition-colors focus:border-[var(--brand-solid-hover)]"
              />
            </div>
          </div>

          <CodeBlock
            title={provisioning?.title ?? t("setup.provision.title")}
            value={provisioning?.content ?? ""}
            ready={Boolean(provisioning)}
            onCopy={() =>
              provisioning &&
              onCopy(provisioning.content, t("setup.provision.copyLabel"))
            }
          />
        </div>
      </div>
    </section>
  );
}
