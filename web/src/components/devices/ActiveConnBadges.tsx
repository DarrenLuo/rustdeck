import type { ActiveConnection } from "../../api/types";
import { useI18n, type TranslationKey } from "../../i18n";
import { isGuestShareConn, isWebRemoteConn } from "../../utils/format";
import { ToneBadge } from "../StatusBadge";

const ROUTE_REASON_KEYS: Record<string, TranslationKey> = {
  lan_direct: "dashboard.activeConns.reason.lan_direct",
  p2p_punch: "dashboard.activeConns.reason.p2p_punch",
  client_force_relay: "dashboard.activeConns.reason.client_force_relay",
  server_always_relay: "dashboard.activeConns.reason.server_always_relay",
  split_horizon_lan_wan: "dashboard.activeConns.reason.split_horizon_lan_wan",
  relay_fallback: "dashboard.activeConns.reason.relay_fallback",
  web_lan_direct: "dashboard.activeConns.reason.web_lan_direct",
  web_lan_fallback: "dashboard.activeConns.reason.web_lan_fallback",
  web_relay: "dashboard.activeConns.reason.web_relay",
};

export function ActiveConnBadges({ conn }: { conn: ActiveConnection }) {
  const { t } = useI18n();
  const webConn = isWebRemoteConn(conn);
  const guestShare = isGuestShareConn(conn);
  const webTerminal = conn.conn_type === "web_terminal";

  const typeLabel = (() => {
    if (guestShare) return t("dashboard.activeConns.guestShareBadge");
    if (webTerminal) return t("dashboard.activeConns.webTerminalBadge");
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

  const routeReasonKey = conn.route_reason ? ROUTE_REASON_KEYS[conn.route_reason] : undefined;
  const routeReasonText = routeReasonKey ? t(routeReasonKey) : "";

  const transportBadge = (() => {
    switch (conn.transport) {
      case "p2p":
        return { label: t("dashboard.activeConns.transport.p2p"), tone: "emerald" as const };
      case "lan":
      case "direct":
        return { label: t("dashboard.activeConns.transport.lan"), tone: "emerald" as const };
      case "relay":
        return { label: t("dashboard.activeConns.transport.relay"), tone: "amber" as const };
      case "web_remote":
        return { label: t("dashboard.activeConns.transport.web_remote"), tone: "blue" as const };
      default:
        return null;
    }
  })();

  const showReasonChip =
    routeReasonText &&
    conn.route_reason &&
    conn.route_reason !== "lan_direct" &&
    conn.route_reason !== "p2p_punch" &&
    conn.route_reason !== "web_lan_direct";

  return (
    <>
      <ToneBadge
        tone={guestShare ? "amber" : webTerminal ? "emerald" : "cyan"}
        className={!webConn && !conn.conn_type ? "font-mono" : ""}
      >
        {typeLabel}
      </ToneBadge>
      {transportBadge && (
        <ToneBadge tone={transportBadge.tone} title={routeReasonText || undefined}>
          {transportBadge.label}
        </ToneBadge>
      )}
      {showReasonChip && (
        <ToneBadge tone="slate" title={routeReasonText}>
          {routeReasonText}
        </ToneBadge>
      )}
      {conn.read_only && (
        <ToneBadge tone="violet">{t("dashboard.activeConns.readOnlyBadge")}</ToneBadge>
      )}
    </>
  );
}
