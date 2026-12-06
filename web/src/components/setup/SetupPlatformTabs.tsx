import { Apple, Copy, Monitor, Shield, Terminal } from "lucide-react";
import type { ClientConfigResponse } from "../../api/types";
import type { DesktopOs } from "../../utils/format";
import { ToneBadge } from "../StatusBadge";

interface SetupPlatformTabsProps {
  platform: DesktopOs;
  onSelectPlatform: (os: DesktopOs) => void;
  config: ClientConfigResponse | null;
  onCopy: (value: string, label: string) => void;
}

const PLACEHOLDER = "请先在上方填写 ID 服务器 (hbbs) 后自动生成";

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
          <span>复制</span>
        </button>
      </div>
      <pre
        className={`overflow-x-auto p-3 font-mono text-xs leading-5 ${
          ready ? "text-cyan-200" : "text-slate-500"
        }`}
      >
        {ready ? value : PLACEHOLDER}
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
  const ready = Boolean(config?.config_string);

  const tabs: Array<{ id: DesktopOs; label: string; Icon: typeof Monitor }> = [
    { id: "windows", label: "Windows", Icon: Monitor },
    { id: "macos", label: "macOS", Icon: Apple },
    { id: "linux", label: "Linux", Icon: Terminal },
  ];

  return (
    <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75">
      <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-800/80 px-5 py-4">
        <h3 className="text-sm font-semibold text-slate-100">桌面端分平台接入</h3>
        <div
          role="tablist"
          aria-label="选择桌面端操作系统"
          className="inline-flex rounded-xl border border-slate-800 bg-slate-950 p-1 text-xs"
        >
          {tabs.map(({ id, label, Icon }) => {
            const active = platform === id;
            return (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => onSelectPlatform(id)}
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

      <div className="space-y-4 p-5">
        {/* Method 1: Clipboard Import (common across all 3 platforms) */}
        <div className="space-y-3 rounded-xl border border-emerald-500/25 bg-emerald-500/5 p-4">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <h4 className="text-sm font-semibold text-slate-100">
                方式 1 · 剪贴板一键导入
              </h4>
              <ToneBadge tone="emerald">最推荐</ToneBadge>
            </div>
            <button
              type="button"
              disabled={!ready}
              onClick={() =>
                config && onCopy(config.config_string, "官方通用配置串")
              }
              className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-emerald-500 disabled:opacity-40"
            >
              <Copy className="h-3.5 w-3.5" />
              <span>复制配置串</span>
            </button>
          </div>
          <ol className="space-y-2 text-xs leading-5 text-slate-300">
            <li>
              <span className="mr-2 inline-flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/20 font-mono text-[11px] font-bold text-emerald-300">
                1
              </span>
              点击「复制配置串」将官方编码配置串保存到剪贴板。
            </li>
            <li>
              <span className="mr-2 inline-flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/20 font-mono text-[11px] font-bold text-emerald-300">
                2
              </span>
              打开 RustDesk →「设置 → 网络」→「解锁网络设置」→「ID/中继服务器」→ 点击右侧
              <strong className="text-slate-100"> 导入配置图标</strong> 即可自动填入全部参数并保存。
            </li>
            <li>
              <span className="mr-2 inline-flex h-5 w-5 items-center justify-center rounded-full bg-emerald-500/20 font-mono text-[11px] font-bold text-emerald-300">
                3
              </span>
              返回主界面登录本控制台账号，即可自动上报当前设备并同步个人/共享地址簿。
            </li>
          </ol>
        </div>

        {/* Platform-specific methods */}
        {platform === "windows" && (
          <>
            <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2">
                  <h4 className="text-sm font-semibold text-slate-100">
                    方式 2 · 免配置改名安装
                  </h4>
                  <ToneBadge tone="blue">绿色分发</ToneBadge>
                </div>
              </div>
              <p className="text-xs leading-5 text-slate-400">
                将官网下载的 <code className="text-slate-200">rustdesk.exe</code>{" "}
                改名为下方 URL-Safe 编码文件名，双击运行或安装即可自动写入全部服务器配置：
              </p>
              <CodeBlock
                title="Windows 可执行文件名 (rustdesk--<config>.exe)"
                value={config?.windows_exe_name ?? ""}
                ready={ready}
                onCopy={() =>
                  config && onCopy(config.windows_exe_name, "改名安装文件名")
                }
              />
            </div>

            <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
              <div className="flex items-center gap-2">
                <h4 className="text-sm font-semibold text-slate-100">
                  方式 3 · PowerShell 命令行静默写入
                </h4>
                <ToneBadge tone="amber">需管理员身份</ToneBadge>
              </div>
              <CodeBlock
                title="PowerShell (Admin)"
                value={config?.windows_cmd ?? ""}
                ready={ready}
                onCopy={() =>
                  config && onCopy(config.windows_cmd, "PowerShell 配置命令")
                }
              />
            </div>
          </>
        )}

        {platform === "macos" && (
          <>
            <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
              <div className="flex items-center gap-2">
                <h4 className="text-sm font-semibold text-slate-100">
                  方式 2 · 终端一键配置
                </h4>
                <ToneBadge tone="blue">Terminal</ToneBadge>
              </div>
              <CodeBlock
                title="macOS Terminal (zsh / bash)"
                value={config?.macos_cmd ?? ""}
                ready={ready}
                onCopy={() =>
                  config && onCopy(config.macos_cmd, "macOS 终端配置命令")
                }
              />
            </div>

            <div className="flex items-start gap-2.5 rounded-xl border border-amber-500/30 bg-amber-500/8 p-3.5 text-xs leading-5 text-amber-200">
              <Shield className="mt-0.5 h-4 w-4 shrink-0 text-amber-400" />
              <span>
                <strong>macOS 受控权限提示：</strong>作为被控端请在「系统设置 → 隐私与安全性」为 RustDesk 授予
                <strong> 辅助功能 (Accessibility)</strong> 与{" "}
                <strong>屏幕录制 (Screen Recording)</strong> 权限。
              </span>
            </div>
          </>
        )}

        {platform === "linux" && (
          <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/50 p-4">
            <div className="flex items-center gap-2">
              <h4 className="text-sm font-semibold text-slate-100">
                方式 2 · 终端一键配置
              </h4>
              <ToneBadge tone="blue">命令行部署</ToneBadge>
            </div>
            <CodeBlock
              title="Linux Shell"
              value={config?.linux_cmd ?? ""}
              ready={ready}
              onCopy={() =>
                config && onCopy(config.linux_cmd, "Linux 终端配置命令")
              }
            />
          </div>
        )}
      </div>
    </section>
  );
}
