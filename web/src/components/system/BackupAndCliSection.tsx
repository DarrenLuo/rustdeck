import { useRef, useState, type ChangeEvent } from "react";
import {
  Copy,
  Download,
  HardDriveDownload,
  Loader2,
  Terminal,
  Upload,
} from "lucide-react";
import { exportBackupBlob, importBackup } from "../../api/system";
import type { BackupSnapshot } from "../../api/types";
import { copyToClipboard, downloadBlob } from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { useToast } from "../ToastProvider";

interface BackupAndCliSectionProps {
  onBackupImported: () => Promise<void>;
}

const CLI_SNIPPETS = [
  {
    title: "重置管理员/用户密码并清理全部登录会话",
    cmd: "rustdeck --db data/rustdesk.db reset-password --user admin --password NewStrongPassword123",
  },
  {
    title: "应急解绑账号 TOTP 双因素认证 (2FA)",
    cmd: "rustdeck --db data/rustdesk.db reset-2fa --user admin",
  },
  {
    title: "SQLite 全量迁移至 PostgreSQL / MySQL（支持 --clear-target）",
    cmd: "rustdeck migrate-data --from sqlite://data/rustdesk.db --to postgres://user:pass@127.0.0.1:5432/rustdesk",
  },
];

function todayStamp(): string {
  const now = new Date();
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${now.getFullYear()}${pad(now.getMonth() + 1)}${pad(now.getDate())}`;
}

export function BackupAndCliSection({
  onBackupImported,
}: BackupAndCliSectionProps) {
  const { showToast } = useToast();
  const confirm = useConfirm();
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [exporting, setExporting] = useState(false);
  const [importing, setImporting] = useState(false);

  const handleExport = async () => {
    setExporting(true);
    try {
      const blob = await exportBackupBlob();
      const filename = `rustdeck-backup-${todayStamp()}.json`;
      downloadBlob(blob, filename);
      showToast(`已导出备份文件 ${filename}`, "success");
    } catch (err) {
      showToast(err instanceof Error ? err.message : "导出备份失败", "error");
    } finally {
      setExporting(false);
    }
  };

  const handleFileChange = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;

    let parsed: BackupSnapshot;
    try {
      const text = await file.text();
      const raw = JSON.parse(text) as unknown;
      if (!raw || typeof raw !== "object" || Array.isArray(raw)) {
        throw new Error("备份文件内容必须是 JSON 对象");
      }
      parsed = raw as BackupSnapshot;
    } catch (err) {
      showToast(
        err instanceof Error ? `解析 JSON 失败：${err.message}` : "无法解析所选 JSON 文件",
        "error",
      );
      return;
    }

    const strategiesCount = Array.isArray(parsed.strategies) ? parsed.strategies.length : 0;
    const groupsCount = Array.isArray(parsed.device_groups) ? parsed.device_groups.length : 0;
    const devicesCount = Array.isArray(parsed.devices) ? parsed.devices.length : 0;
    const abList = Array.isArray(parsed.address_books) ? parsed.address_books : [];
    const abCount = abList.length;
    const peersCount = abList.reduce(
      (acc, ab) => acc + (Array.isArray(ab?.peers) ? ab.peers.length : 0),
      0,
    );
    const tagsCount = abList.reduce(
      (acc, ab) => acc + (Array.isArray(ab?.tags) ? ab.tags.length : 0),
      0,
    );
    const webhooksCount = Array.isArray(parsed.webhooks) ? parsed.webhooks.length : 0;

    const ok = await confirm({
      title: "确认导入 JSON 备份",
      message: [
        `文件：${file.name}`,
        `即将以幂等合并方式导入以下资产（同名条目将被更新，不会删除已有密码/令牌）：`,
        `• 策略模板：${strategiesCount} 条`,
        `• 设备群组：${groupsCount} 个`,
        `• 设备资产：${devicesCount} 台`,
        `• 地址簿：${abCount} 个（含主机 ${peersCount} 条、标签 ${tagsCount} 个）`,
        `• Webhook 渠道：${webhooksCount} 个`,
      ].join("\n"),
      confirmText: "开始导入",
    });
    if (!ok) return;

    setImporting(true);
    try {
      const res = await importBackup(parsed);
      const c = res.imported;
      showToast(
        `导入完成：策略 ${c.strategies}、群组 ${c.device_groups}、设备 ${c.devices}、地址簿 ${c.address_books}（主机 ${c.peers} / 标签 ${c.tags}）、Webhook ${c.webhooks}`,
        "success",
      );
      await onBackupImported();
    } catch (err) {
      showToast(err instanceof Error ? err.message : "导入备份失败", "error");
    } finally {
      setImporting(false);
    }
  };

  const handleCopyCmd = async (cmd: string) => {
    const ok = await copyToClipboard(cmd);
    showToast(ok ? "已复制 CLI 命令" : "复制失败", ok ? "success" : "error");
  };

  return (
    <div className="grid grid-cols-1 gap-6 lg:grid-cols-2">
      {/* Backup Export / Import Card */}
      <section className="flex flex-col justify-between rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
        <div className="space-y-3">
          <div className="flex items-center gap-2.5">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-emerald-500/30 bg-emerald-500/12 text-emerald-400">
              <HardDriveDownload className="h-4 w-4" />
            </div>
            <div>
              <h2 className="text-sm font-semibold text-slate-100">
                数据备份导出与导入
              </h2>
              <p className="text-xs text-slate-400">
                便携 JSON 快照（含设备、群组、策略、地址簿、Webhook，不含密码哈希与令牌）
              </p>
            </div>
          </div>

          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-3.5 text-xs leading-5 text-slate-400">
            导入操作支持跨实例恢复与配置迁移，按策略名、群组名、设备 ID、地址簿与 Webhook
            名称执行幂等合并（存在则更新、缺失则补建），安全无破坏性。
          </div>
        </div>

        <div className="mt-4 flex flex-wrap items-center gap-2.5">
          <button
            type="button"
            disabled={exporting}
            onClick={() => void handleExport()}
            className="inline-flex items-center gap-1.5 rounded-xl bg-blue-600 px-4 py-2 text-xs font-medium text-white transition hover:bg-blue-500 disabled:opacity-50"
          >
            {exporting ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Download className="h-3.5 w-3.5" />
            )}
            <span>{exporting ? "导出中..." : "导出全量 JSON 备份"}</span>
          </button>

          <input
            ref={fileInputRef}
            type="file"
            accept=".json,application/json"
            onChange={(e) => void handleFileChange(e)}
            className="hidden"
          />
          <button
            type="button"
            disabled={importing}
            onClick={() => fileInputRef.current?.click()}
            className="inline-flex items-center gap-1.5 rounded-xl border border-slate-700 bg-slate-800 px-4 py-2 text-xs font-medium text-slate-200 transition hover:bg-slate-700 disabled:opacity-50"
          >
            {importing ? (
              <Loader2 className="h-3.5 w-3.5 animate-spin" />
            ) : (
              <Upload className="h-3.5 w-3.5" />
            )}
            <span>{importing ? "导入中..." : "导入 JSON 备份"}</span>
          </button>
        </div>
      </section>

      {/* CLI Maintenance Cheat-Sheet Card */}
      <section className="rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
        <div className="mb-3.5 flex items-center gap-2.5">
          <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-cyan-500/30 bg-cyan-500/12 text-cyan-400">
            <Terminal className="h-4 w-4" />
          </div>
          <div>
            <h2 className="text-sm font-semibold text-slate-100">
              运维 CLI 速查
            </h2>
            <p className="text-xs text-slate-400">
              在服务器终端直接执行紧急解锁与跨库迁移子命令
            </p>
          </div>
        </div>

        <div className="space-y-2.5">
          {CLI_SNIPPETS.map((item) => (
            <div
              key={item.title}
              className="rounded-xl border border-slate-800 bg-slate-950/75 p-3"
            >
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <span className="text-[11px] font-medium text-slate-400">
                  {item.title}
                </span>
                <button
                  type="button"
                  onClick={() => void handleCopyCmd(item.cmd)}
                  className="inline-flex items-center gap-1 rounded-md border border-slate-800 bg-slate-900 px-2 py-0.5 text-[11px] text-slate-300 transition hover:border-blue-500/40 hover:text-blue-300"
                >
                  <Copy className="h-3 w-3" />
                  <span>复制</span>
                </button>
              </div>
              <code className="block overflow-x-auto font-mono text-[11px] leading-5 whitespace-nowrap text-cyan-200">
                {item.cmd}
              </code>
            </div>
          ))}
        </div>
      </section>
    </div>
  );
}
