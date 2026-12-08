import type { ActiveConnection } from "../../api/types";
import { useI18n } from "../../i18n";
import { isGuestShareConn, isWebRemoteConn } from "../../utils/format";
import { ToneBadge } from "../StatusBadge";

export function ActiveConnBadges({ conn }: { conn: ActiveConnection }) {
  const { t } = useI18n();
  const webConn = isWebRemoteConn(conn);
  const guestShare = isGuestShareConn(conn);

  const typeLabel = (() => {
    if (guestShare) return t("dashboard.activeConns.guestShareBadge");
    if (webConn) return t("dashboard.activeConns.webBadge");
    switch (conn.conn_type) {
      case "remote":
        return t("dashboard.activeConns.type.remote");
      case "file_transfer":
        return t("dashboard.activeConns.type.file_transfer");
      case "port_forward":
        return t("dashboard.activeConns.type.port_forward");
      case "view_camera":
        return t("dashboard.activeConns.type.view_camera");
      case "terminal":
        return t("dashboard.activeConns.type.terminal");
      default:
        return `conn #${conn.conn_id}`;
    }
  })();

  const transportBadge = (() => {
    switch (conn.transport) {
      case "p2p":
        return { label: t("dashboard.activeConns.transport.p2p"), tone: "emerald" as const };
      case "lan":
        return { label: t("dashboard.activeConns.transport.lan"), tone: "emerald" as const };
      case "relay":
        return { label: t("dashboard.activeConns.transport.relay"), tone: "amber" as const };
      case "web_remote":
        return { label: t("dashboard.activeConns.transport.web_remote"), tone: "blue" as const };
      default:
        return null;
    }
  })();

  return (
    <>
      <ToneBadge tone={guestShare ? "amber" : "cyan"} className={!webConn && !conn.conn_type ? "font-mono" : ""}>
        {typeLabel}
      </ToneBadge>
      {transportBadge && (
        <ToneBadge tone={transportBadge.tone}>{transportBadge.label}</ToneBadge>
      )}
      {conn.read_only && (
        <ToneBadge tone="violet">{t("dashboard.activeConns.readOnlyBadge")}</ToneBadge>
      )}
    </>
  );
}
