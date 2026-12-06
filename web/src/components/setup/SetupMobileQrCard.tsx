import { Copy, Info, Smartphone } from "lucide-react";
import type { ClientConfigResponse } from "../../api/types";
import { QrBox } from "../QrBox";
import { ToneBadge } from "../StatusBadge";

interface SetupMobileQrCardProps {
  config: ClientConfigResponse | null;
  loading: boolean;
  onCopyConfig: () => void;
  onDownloaded: () => void;
}

export function SetupMobileQrCard({
  config,
  loading,
  onCopyConfig,
  onDownloaded,
}: SetupMobileQrCardProps) {
  const safeFileHost =
    (config?.host || "rustdesk")
      .replace(/[^a-zA-Z0-9._-]+/g, "_")
      .replace(/^_+|_+$/g, "") || "rustdesk";

  return (
    <section className="flex flex-col rounded-2xl border border-slate-800/90 bg-slate-900/75 p-5">
      <div className="mb-4 flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <Smartphone className="h-4 w-4 text-cyan-400" />
          <h3 className="text-sm font-semibold text-slate-100">
            手机端扫码导入 (Android / iOS)
          </h3>
        </div>
        <ToneBadge tone="cyan">config= 协议</ToneBadge>
      </div>

      <QrBox
        svg={config?.qr_svg}
        loading={loading}
        ariaLabel="RustDesk 手机扫码配置二维码"
        caption={config?.host ? `已编码 ID 服务器：${config.host}` : undefined}
        emptyText="填写 ID 服务器 (hbbs) 后立即生成白底高清扫码二维码"
        downloadFilename={
          config?.qr_svg ? `rustdesk-qr-${safeFileHost}.svg` : undefined
        }
        onDownloaded={onDownloaded}
      />

      <div className="mt-3 flex justify-center">
        <button
          type="button"
          disabled={!config?.config_string}
          onClick={onCopyConfig}
          className="inline-flex items-center gap-1.5 rounded-lg bg-blue-600/90 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-blue-500 disabled:opacity-40"
        >
          <Copy className="h-3.5 w-3.5" />
          <span>复制配置串</span>
        </button>
      </div>

      <ol className="mt-5 space-y-2 border-t border-slate-800/80 pt-4 text-xs leading-5 text-slate-300">
        <li>
          1. 打开手机端 RustDesk App →「设置 → ID/中继服务器」→ 点击右上角扫码图标。
        </li>
        <li>
          2. 对准上方白底二维码扫描，自动识别并填入 ID、中继、API 服务器与公钥。
        </li>
        <li>
          3. 保存后在 App 内登录本控制台账号，即可同步全部设备与地址簿。
        </li>
      </ol>

      <div className="mt-4 flex items-start gap-2 rounded-xl border border-cyan-500/25 bg-cyan-500/8 p-3 text-xs leading-5 text-cyan-200">
        <Info className="mt-0.5 h-4 w-4 shrink-0 text-cyan-400" />
        <span>
          <strong>iOS 小提示：</strong>iOS 端扫码导入后由{" "}
          <code className="font-mono">hbbs</code> 自动下发中继地址，中继服务器栏显示为空属正常现象。
        </span>
      </div>
    </section>
  );
}
