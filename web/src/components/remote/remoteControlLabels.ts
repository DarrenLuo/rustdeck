import type { TranslationKey } from "../../i18n";

export const CODEC_ORDER = ["h264", "vp9", "h265", "av1", "vp8"] as const;
export const CODEC_LABELS: Record<(typeof CODEC_ORDER)[number], string> = {
  h264: "H.264",
  vp9: "VP9",
  h265: "H.265",
  av1: "AV1",
  vp8: "VP8",
};

export const routeLabels: Record<string, TranslationKey> = {
  web_lan_direct: "dashboard.activeConns.reason.web_lan_direct",
  web_lan_fallback: "dashboard.activeConns.reason.web_lan_fallback",
  web_relay: "dashboard.activeConns.reason.web_relay",
};
