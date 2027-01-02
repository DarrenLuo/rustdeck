import type { AuditLog } from "../../api/types";
import { useI18n, type TranslationKey, type translate } from "../../i18n";
import { formatRustDeskId } from "../../utils/format";
import { AuditTypeBadge, ToneBadge, type BadgeTone } from "../StatusBadge";

const actions = new Map<string, [TranslationKey, BadgeTone]>([
  ["web_remote_start", ["audits.action.webRemoteStart", "cyan"]],
  ["web_remote_close", ["audits.action.webRemoteClose", "slate"]],
  ["web_remote_error", ["audits.action.webRemoteError", "rose"]],
  ["web_share_start", ["audits.action.webShareStart", "cyan"]],
  ["web_share_close", ["audits.action.webShareClose", "slate"]],
  ["web_terminal_start", ["audits.action.webTerminalStart", "cyan"]],
  ["web_terminal_close", ["audits.action.webTerminalClose", "slate"]],
  ["web_terminal_error", ["audits.action.webTerminalError", "rose"]],
  ["web_file_mkdir", ["audits.action.webFileMkdir", "emerald"]],
  ["web_file_rename", ["audits.action.webFileRename", "amber"]],
  ["web_file_remove", ["audits.action.webFileRemove", "rose"]],
  ["web_file_rmdir", ["audits.action.webFileRmdir", "rose"]],
  ["web_file_download", ["audits.action.webFileDownload", "cyan"]],
  ["web_file_upload", ["audits.action.webFileUpload", "violet"]],
  ["new", ["audits.action.new", "emerald"]],
  ["close", ["audits.action.close", "slate"]],
  ["remote", ["audits.action.remote", "cyan"]],
  ["file_transfer", ["audits.action.fileTransfer", "cyan"]],
  ["port_forward", ["audits.action.portForward", "cyan"]],
  ["view_camera", ["audits.action.viewCamera", "cyan"]],
  ["terminal", ["audits.action.terminal", "cyan"]],
]);

function formatActionLabel(action: string, t: typeof translate): [string, BadgeTone] {
  const entry = actions.get(action);
  if (entry) return [t(entry[0]), entry[1]];
  if (/fail|limit|deny|kick/.test(action)) return [action, "rose"];
  if (action.includes("ok") || action === "create") return [action, "emerald"];
  return [action, "slate"];
}

export function AuditBadges({ audit }: { audit: AuditLog }) {
  const { t } = useI18n();
  const [label, tone] = formatActionLabel(audit.action, t);
  return (
    <>
      <AuditTypeBadge type={audit.audit_type} />
      {label && <ToneBadge tone={tone} className="font-mono">{label}</ToneBadge>}
    </>
  );
}

export function formatControllerIdentity(a: AuditLog, t: typeof translate): string {
  const peerName =
    typeof a.info?.peer_name === "string" ? a.info.peer_name.trim() : "";
  const ctrlUser =
    typeof a.info?.controller_user === "string"
      ? a.info.controller_user.trim()
      : "";
  const peerLabel =
    a.peer_id === "web-console"
      ? t("audits.peerWebConsole")
      : a.peer_id === "guest-share"
        ? t("audits.peerGuestShare")
        : a.peer_id
          ? formatRustDeskId(a.peer_id)
          : "";
  return [
    ctrlUser ? `@${ctrlUser}` : "",
    peerName && peerName.toLowerCase() !== ctrlUser.toLowerCase()
      ? peerName
      : "",
    peerLabel,
  ]
    .filter(Boolean)
    .join(" · ");
}

export function formatSummary(a: AuditLog, t: typeof translate): string {
  if (a.note) return a.note;
  const parts: string[] = [];
  if (typeof a.info?.username === "string" && a.info.username) {
    parts.push(t("audits.userPrefix", { name: a.info.username }));
  } else if (
    typeof a.info?.controller_user === "string" &&
    a.info.controller_user
  ) {
    parts.push(t("audits.userPrefix", { name: a.info.controller_user }));
  }
  if (typeof a.info?.transport === "string" && a.info.transport) {
    parts.push(a.info.transport);
  }
  if (a.info?.read_only === true) {
    parts.push(t("dashboard.activeConns.readOnlyBadge"));
  }
  if (typeof a.info?.reason === "string" && a.info.reason) {
    parts.push(a.info.reason);
  } else if (typeof a.info?.error === "string" && a.info.error) {
    parts.push(a.info.error);
  }
  if (parts.length > 0) return parts.join(" · ");
  return a.conn_id > 0 ? `conn #${a.conn_id}` : "-";
}
