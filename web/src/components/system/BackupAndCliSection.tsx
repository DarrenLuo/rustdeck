import { useRef, useState, type ChangeEvent } from "react";
import {
  Copy,
  Download,
  HardDriveDownload,
  Loader2,
  ShieldAlert,
  Terminal,
  Upload,
} from "lucide-react";
import { exportBackupBlob, importBackup } from "../../api/system";
import type { BackupSnapshot } from "../../api/types";
import { useI18n, type TranslationKey } from "../../i18n";
import { copyToClipboard, downloadBlob } from "../../utils/format";
import { useConfirm } from "../ConfirmDialog";
import { useToast } from "../ToastProvider";

interface BackupAndCliSectionProps {
  onBackupImported: () => Promise<void>;
}

const CLI_SNIPPETS: Array<{ titleKey: TranslationKey; cmd: string }> = [
  {
    titleKey: "system.cli.resetPassword",
    cmd: "printf '%s\\n' '<strong-password>' | rustdeck --db data/rustdesk.db reset-password --user admin --password-stdin",
  },
  {
    titleKey: "system.cli.reset2fa",
    cmd: "rustdeck --db data/rustdesk.db reset-2fa --user admin",
  },
  {
    titleKey: "system.cli.encryptSecrets",
    cmd: "RUSTDESK_MASTER_KEY=<64-hex-key> rustdeck --db data/rustdesk.db encrypt-secrets",
  },
  {
    titleKey: "system.cli.migrateData",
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
  const { t } = useI18n();
  const { showToast } = useToast();
  const confirm = useConfirm();
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const [includeSecrets, setIncludeSecrets] = useState(false);
  const [exporting, setExporting] = useState(false);
  const [importing, setImporting] = useState(false);

  const handleExport = async () => {
    setExporting(true);
    try {
      const blob = await exportBackupBlob(includeSecrets);
      setIncludeSecrets(false);
      const filename = `rustdeck-backup-${todayStamp()}.json`;
      downloadBlob(blob, filename);
      showToast(t("system.backup.exported", { filename }), "success");
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.backup.exportFailed"),
        "error",
      );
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
        throw new Error(t("system.backup.errNotObject"));
      }
      parsed = raw as BackupSnapshot;
    } catch (err) {
      showToast(
        err instanceof Error
          ? t("system.backup.errParseDetail", { message: err.message })
          : t("system.backup.errParseGeneric"),
        "error",
      );
      return;
    }

    const strategiesCount = Array.isArray(parsed.strategies) ? parsed.strategies.length : 0;
    const relaysCount = Array.isArray(parsed.relay_nodes) ? parsed.relay_nodes.length : 0;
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
      title: t("system.backup.confirmTitle"),
      message: [
        t("system.backup.confirmFile", { name: file.name }),
        t("system.backup.confirmIntro"),
        t("system.backup.confirmStrategies", { count: strategiesCount }),
        t("system.backup.confirmRelays", { count: relaysCount }),
        t("system.backup.confirmGroups", { count: groupsCount }),
        t("system.backup.confirmDevices", { count: devicesCount }),
        t("system.backup.confirmAddressBooks", {
          count: abCount,
          peers: peersCount,
          tags: tagsCount,
        }),
        t("system.backup.confirmWebhooks", { count: webhooksCount }),
      ].join("\n"),
      confirmText: t("system.backup.confirmBtn"),
      danger: true,
    });
    if (!ok) return;

    setImporting(true);
    try {
      const res = await importBackup(parsed);
      const c = res.imported;
      const baseMsg = t("system.backup.imported", {
        strategies: c.strategies,
        relays: c.relay_nodes ?? 0,
        groups: c.device_groups,
        devices: c.devices,
        addressBooks: c.address_books,
        peers: c.peers,
        tags: c.tags,
        webhooks: c.webhooks,
      });
      const skippedUsers = c.skipped_users ?? [];
      showToast(
        skippedUsers.length > 0
          ? `${baseMsg}${t("system.backup.importedSkipped", { users: skippedUsers.join(", ") })}`
          : baseMsg,
        skippedUsers.length > 0 ? "warning" : "success",
      );
      await onBackupImported();
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : t("system.backup.importFailed"),
        "error",
      );
    } finally {
      setImporting(false);
    }
  };

  const handleCopyCmd = async (cmd: string) => {
    const ok = await copyToClipboard(cmd);
    showToast(
      ok ? t("system.cli.copied") : t("common.copyFailed"),
      ok ? "success" : "error",
    );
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
                {t("system.backup.title")}
              </h2>
              <p className="text-xs text-slate-400">
                {t("system.backup.subtitle")}
              </p>
            </div>
          </div>

          <div className="rounded-xl border border-slate-800 bg-slate-950/60 p-3.5 text-xs leading-5 text-slate-400">
            {t("system.backup.desc")}
          </div>
          <label
            className={`flex cursor-pointer items-start gap-2.5 rounded-xl border px-3.5 py-2.5 text-xs leading-5 transition-colors ${
              includeSecrets
                ? "border-amber-500/45 bg-amber-500/10 text-amber-200"
                : "border-slate-800 bg-slate-950/60 text-slate-300 hover:border-slate-700"
            }`}
          >
            <input
              type="checkbox"
              className="mt-0.5 h-4 w-4 shrink-0 rounded border-slate-600 bg-slate-900 accent-amber-500"
              disabled={exporting}
              checked={includeSecrets}
              onChange={(event) => setIncludeSecrets(event.target.checked)}
            />
            <span className="flex min-w-0 items-start gap-1.5">
              <ShieldAlert
                className={`mt-0.5 h-3.5 w-3.5 shrink-0 ${
                  includeSecrets ? "text-amber-400" : "text-slate-500"
                }`}
                aria-hidden="true"
              />
              <span>{t("system.backup.includeSecrets")}</span>
            </span>
          </label>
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
            <span>
              {exporting
                ? t("system.backup.exporting")
                : t("system.backup.exportBtn")}
            </span>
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
            <span>
              {importing
                ? t("system.backup.importing")
                : t("system.backup.importBtn")}
            </span>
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
              {t("system.cli.title")}
            </h2>
            <p className="text-xs text-slate-400">
              {t("system.cli.subtitle")}
            </p>
          </div>
        </div>

        <div className="space-y-2.5">
          {CLI_SNIPPETS.map((item) => (
            <div
              key={item.titleKey}
              className="rounded-xl border border-slate-800 bg-slate-950/75 p-3"
            >
              <div className="mb-1.5 flex items-center justify-between gap-2">
                <span className="text-[11px] font-medium text-slate-400">
                  {t(item.titleKey)}
                </span>
                <button
                  type="button"
                  onClick={() => void handleCopyCmd(item.cmd)}
                  className="inline-flex min-h-7 shrink-0 items-center gap-1 whitespace-nowrap rounded-md border border-slate-800 bg-slate-900 px-2.5 py-1 text-[11px] text-slate-300 transition-colors hover:border-blue-500/40 hover:text-blue-300"
                >
                  <Copy className="h-3 w-3" />
                  <span>{t("common.copy")}</span>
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
