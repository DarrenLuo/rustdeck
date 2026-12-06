import { Copy, Database, QrCode, ShieldCheck } from "lucide-react";
import type { DbBackend, ServerInfo } from "../../api/types";
import type { NavPageId } from "../SidebarLayout";
import { ToneBadge, type BadgeTone } from "../StatusBadge";

interface ServerInfoCardProps {
  serverInfo?: ServerInfo;
  onCopy: (text: string, label: string) => void;
  onNavigate: (page: NavPageId) => void;
}

const DB_ENGINE_META: Record<DbBackend, { label: string; tone: BadgeTone }> = {
  sqlite: { label: "SQLite", tone: "cyan" },
  postgres: { label: "PostgreSQL", tone: "blue" },
  mysql: { label: "MySQL", tone: "amber" },
};

export function ServerInfoCard({
  serverInfo,
  onCopy,
  onNavigate,
}: ServerInfoCardProps) {
  const dbMeta = serverInfo?.db_backend
    ? DB_ENGINE_META[serverInfo.db_backend] ?? {
        label: String(serverInfo.db_backend),
        tone: "slate" as BadgeTone,
      }
    : null;

  const retentionDays = serverInfo?.audit_retention_days;

  return (
    <section className="flex flex-col justify-between rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
      <div className="space-y-4">
        <div className="flex items-start justify-between gap-2.5">
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-blue-500/30 bg-blue-500/12 text-blue-400">
              <QrCode className="h-4 w-4" />
            </div>
            <div>
              <h2 className="text-sm font-semibold text-slate-100">
                服务状态与快速接入
              </h2>
              <p className="text-xs text-slate-400">
                运行环境与多端扫码配置
              </p>
            </div>
          </div>

          {dbMeta && (
            <ToneBadge tone={dbMeta.tone} title="当前激活的数据存储引擎">
              <Database className="h-3 w-3" />
              <span>{dbMeta.label}</span>
            </ToneBadge>
          )}
        </div>

        <div className="flex flex-wrap gap-1.5">
          {typeof serverInfo?.trust_proxy === "boolean" && (
            <ToneBadge
              tone={serverInfo.trust_proxy ? "blue" : "slate"}
              title={
                serverInfo.trust_proxy
                  ? "已启用可信反向代理模式，信任 X-Forwarded-For / X-Real-IP"
                  : "直连模式，忽略客户端伪造的 X-Forwarded-For 请求头"
              }
            >
              <ShieldCheck className="h-3 w-3" />
              <span>
                可信代理：{serverInfo.trust_proxy ? "已开启" : "直连"}
              </span>
            </ToneBadge>
          )}
          {typeof retentionDays === "number" && (
            <ToneBadge tone="slate" title="后台自动清理超过保留期的审计日志">
              <span>
                审计保留：{retentionDays > 0 ? `${retentionDays} 天` : "永久"}
              </span>
            </ToneBadge>
          )}
          {typeof serverInfo?.allow_unbound_register === "boolean" && (
            <ToneBadge
              tone={serverInfo.allow_unbound_register ? "slate" : "emerald"}
              title={
                serverInfo.allow_unbound_register
                  ? "允许未登记设备自动通过 sysinfo 上报注册"
                  : "已禁止陌生设备自动注册，仅接受已登录或手动录入设备"
              }
            >
              <span>
                陌生设备注册：{serverInfo.allow_unbound_register ? "允许" : "禁止"}
              </span>
            </ToneBadge>
          )}
        </div>

        <div className="space-y-2.5 rounded-xl border border-slate-800 bg-slate-950/70 p-3.5 text-xs">
          <div className="flex items-center justify-between gap-2">
            <span className="text-slate-400">API 服务器</span>
            <button
              type="button"
              onClick={() => onCopy(window.location.origin, "API 地址")}
              className="inline-flex max-w-[180px] items-center gap-1 font-mono text-cyan-300 hover:underline"
            >
              <span className="truncate">{window.location.origin}</span>
              <Copy className="h-3 w-3 shrink-0" />
            </button>
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="text-slate-400">ID 服务器</span>
            <span className="truncate font-mono text-slate-200">
              {serverInfo?.id_server || "未预设"}
            </span>
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="text-slate-400">自动加入地址簿</span>
            <ToneBadge tone={serverInfo?.auto_add_ab ? "emerald" : "slate"}>
              {serverInfo?.auto_add_ab ? "已开启" : "已关闭"}
            </ToneBadge>
          </div>
          <div className="flex items-center justify-between gap-2">
            <span className="text-slate-400">在线心跳超时</span>
            <span className="font-mono text-slate-300">
              {serverInfo?.online_timeout_secs ?? 90} 秒
            </span>
          </div>
        </div>
      </div>

      <button
        type="button"
        onClick={() => onNavigate("setup")}
        className="mt-5 flex w-full items-center justify-center gap-2 rounded-xl bg-blue-600 px-4 py-2.5 text-sm font-medium text-white transition hover:bg-blue-500"
      >
        <QrCode className="h-4 w-4" />
        <span>前往生成配置与二维码</span>
      </button>
    </section>
  );
}
