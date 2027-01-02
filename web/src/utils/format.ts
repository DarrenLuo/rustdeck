import { translate } from "../i18n";

const SVG_NS = "http://www.w3.org/2000/svg";

const ALLOWED_SVG_TAGS = new Set([
  "svg",
  "g",
  "path",
  "rect",
  "circle",
  "line",
  "polygon",
  "polyline",
  "title",
  "desc",
]);

const ALLOWED_SVG_ATTRS = new Set([
  "version",
  "viewbox",
  "width",
  "height",
  "preserveaspectratio",
  "fill",
  "stroke",
  "stroke-width",
  "d",
  "x",
  "y",
  "rx",
  "ry",
  "cx",
  "cy",
  "r",
  "x1",
  "y1",
  "x2",
  "y2",
  "points",
  "transform",
  "shape-rendering",
  "opacity",
]);

export function cleanDeviceId(id: string | null | undefined): string {
  return String(id ?? "").replace(/\s+/g, "").trim();
}

/** Matches a search query against text fields plus an optional RustDesk ID (supporting spaced IDs like "123 456 789"). */
export function matchesSearchQuery(
  rawQuery: string,
  fields: Array<string | null | undefined>,
  deviceId?: string | null,
): boolean {
  const kw = rawQuery.trim().toLowerCase();
  if (!kw) return true;
  if (fields.some((f) => (f ?? "").toLowerCase().includes(kw))) {
    return true;
  }
  if (deviceId) {
    const clean = cleanDeviceId(deviceId).toLowerCase();
    const compactKw = cleanDeviceId(kw);
    if (compactKw && clean.includes(compactKw)) return true;
    if (formatRustDeskId(deviceId).toLowerCase().includes(kw)) return true;
  }
  return false;
}

export function formatRustDeskId(id: string | null | undefined): string {
  const raw = cleanDeviceId(id);
  if (!raw) return "-";
  if (/^\d{9}$/.test(raw)) {
    return `${raw.slice(0, 3)} ${raw.slice(3, 6)} ${raw.slice(6, 9)}`;
  }
  if (/^\d{10}$/.test(raw)) {
    return `${raw.slice(0, 1)} ${raw.slice(1, 4)} ${raw.slice(4, 7)} ${raw.slice(7, 10)}`;
  }
  return raw;
}

export function connectUrl(id: string): string {
  return `rustdesk://connection/new/${encodeURIComponent(cleanDeviceId(id))}`;
}

export function isWebRemoteConn(conn: { conn_id: number; peer_id?: string; conn_type?: string }): boolean {
  const peer = (conn.peer_id ?? "").trim().toLowerCase();
  const ctype = (conn.conn_type ?? "").trim().toLowerCase();
  return (
    conn.conn_id < 0 ||
    peer === "web console" ||
    peer === "web-console" ||
    peer === "guest share" ||
    peer === "guest-share" ||
    ctype === "web_remote" ||
    ctype === "guest_share"
  );
}

export function isGuestShareConn(conn: { peer_id?: string; conn_type?: string }): boolean {
  const peer = (conn.peer_id ?? "").trim().toLowerCase();
  const ctype = (conn.conn_type ?? "").trim().toLowerCase();
  return ctype === "guest_share" || peer === "guest share" || peer === "guest-share";
}

export function formatControllerSummary(
  conn: {
    conn_id: number;
    peer_id?: string;
    peer_name?: string;
    peer_user_name?: string;
    user_name?: string;
    conn_type?: string;
  },
  unknownLabel: string,
): string {
  const webConn = isWebRemoteConn(conn);
  const user = (conn.peer_user_name || (webConn ? conn.user_name : "") || "").trim();
  const name = (conn.peer_name || "").trim();
  const peerId = (conn.peer_id || "").trim();

  if (webConn) {
    if (user) return user.startsWith("guest:") ? user : `@${user}`;
    if (name) return name;
    return peerId || unknownLabel;
  }

  const parts: string[] = [];
  if (user) parts.push(`@${user}`);
  if (name && name.toLowerCase() !== user.toLowerCase()) parts.push(name);
  if (parts.length > 0) return parts.join(" · ");
  if (peerId) return formatRustDeskId(peerId);
  return unknownLabel;
}

export function safeHexColor(hex: string | null | undefined, fallback = "#3b82f6"): string {
  const s = String(hex ?? "").trim();
  return /^#[0-9a-fA-F]{6}$/.test(s) ? s.toLowerCase() : fallback;
}

/** Convert Flutter 32-bit ARGB int (0xFFRRGGBB, signed or unsigned) to #RRGGBB */
export function argbToHex(color: number | null | undefined): string {
  const n = Number(color);
  if (!Number.isFinite(n) || n === 0) return "#3b82f6";
  const rgb = (n >>> 0) & 0x00ffffff;
  return "#" + rgb.toString(16).padStart(6, "0");
}

/** Convert #RRGGBB to unsigned 32-bit ARGB int (0xFFRRGGBB) */
export function hexToArgb(hex: string): number {
  const clean = safeHexColor(hex).slice(1);
  const rgb = Number.parseInt(clean, 16);
  return (0xff000000 | (rgb & 0x00ffffff)) >>> 0;
}

function toTimestampMs(ts: number | string | null | undefined): number {
  if (ts === null || ts === undefined || ts === "" || ts === 0 || ts === "0") {
    return 0;
  }
  const num = typeof ts === "number" ? ts : Number(ts);
  if (Number.isFinite(num) && num > 0) {
    return num < 1e12 ? num * 1000 : num;
  }
  const parsed = Date.parse(String(ts));
  return Number.isNaN(parsed) ? 0 : parsed;
}

export function formatTime(ts: number | string | null | undefined): string {
  const ms = toTimestampMs(ts);
  if (!ms) return "-";
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function formatUtcTime(ts: number | string | null | undefined): string {
  const ms = toTimestampMs(ts);
  if (!ms) return "-";
  const d = new Date(ms);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getUTCFullYear()}-${pad(d.getUTCMonth() + 1)}-${pad(d.getUTCDate())} ${pad(d.getUTCHours())}:${pad(d.getUTCMinutes())}:${pad(d.getUTCSeconds())} UTC`;
}

export function getLocalTimezoneLabel(): string {
  const offsetMins = -new Date().getTimezoneOffset();
  const sign = offsetMins >= 0 ? "+" : "-";
  const abs = Math.abs(offsetMins);
  const hours = Math.floor(abs / 60);
  const mins = abs % 60;
  return mins === 0
    ? `UTC${sign}${hours}`
    : `UTC${sign}${hours}:${String(mins).padStart(2, "0")}`;
}

export function formatRelativeTime(
  ts: number | string | null | undefined,
  emptyLabel?: string,
): string {
  const ms = toTimestampMs(ts);
  if (!ms) return emptyLabel ?? translate("time.neverReported");
  const diffSec = Math.floor((Date.now() - ms) / 1000);
  if (diffSec < 45) return translate("time.justNow");
  if (diffSec < 3600) {
    return translate("time.minutesAgo", { n: Math.floor(diffSec / 60) });
  }
  if (diffSec < 86400) {
    return translate("time.hoursAgo", { n: Math.floor(diffSec / 3600) });
  }
  if (diffSec < 86400 * 30) {
    return translate("time.daysAgo", { n: Math.floor(diffSec / 86400) });
  }
  return formatTime(ms);
}

export function formatDuration(totalSeconds: number): string {
  const diffSec = Math.max(0, Math.floor(totalSeconds));
  if (diffSec < 60) return translate("time.seconds", { n: diffSec });
  const mins = Math.floor(diffSec / 60);
  const secs = diffSec % 60;
  if (mins < 60) {
    return secs > 0
      ? translate("time.minutesSeconds", { m: mins, s: secs })
      : translate("time.minutes", { m: mins });
  }
  const hours = Math.floor(mins / 60);
  const remMins = mins % 60;
  if (hours < 24) {
    return remMins > 0
      ? translate("time.hoursMinutes", { h: hours, m: remMins })
      : translate("time.hours", { h: hours });
  }
  return translate("time.daysHours", {
    d: Math.floor(hours / 24),
    h: hours % 24,
  });
}

export function formatDurationSince(ts: number | null | undefined): string {
  const ms = toTimestampMs(ts);
  if (!ms) return translate("time.inProgress");
  return formatDuration((Date.now() - ms) / 1000);
}

export async function copyToClipboard(text: string): Promise<boolean> {
  if (!text) return false;
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fallback below for HTTP origins or denied clipboard permissions
    }
  }
  try {
    const textarea = document.createElement("textarea");
    textarea.value = text;
    textarea.setAttribute("readonly", "");
    textarea.style.position = "fixed";
    textarea.style.top = "-9999px";
    textarea.style.left = "-9999px";
    document.body.appendChild(textarea);
    textarea.focus();
    textarea.select();
    const ok = document.execCommand("copy");
    document.body.removeChild(textarea);
    return ok;
  } catch {
    return false;
  }
}

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = bytes / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  return `${v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2)} ${units[u]}`;
}

export function downloadBlob(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function downloadTextFile(
  content: string,
  filename: string,
  mimeType = "text/plain;charset=utf-8",
): void {
  const blob = new Blob([content], { type: mimeType });
  downloadBlob(blob, filename);
}

function cloneSanitizedSvgNode(node: Node): Node | null {
  if (node.nodeType === Node.TEXT_NODE) {
    return document.createTextNode(node.nodeValue ?? "");
  }
  if (node.nodeType !== Node.ELEMENT_NODE) return null;

  const element = node as Element;
  const tag = (element.localName || "").toLowerCase();
  if (!ALLOWED_SVG_TAGS.has(tag)) return null;

  const clean = document.createElementNS(SVG_NS, tag);
  for (const attr of Array.from(element.attributes)) {
    const lower = attr.name.toLowerCase();
    const val = attr.value ?? "";
    if (lower === "xmlns" || lower.startsWith("xmlns:") || lower.startsWith("on")) {
      continue;
    }
    if (!ALLOWED_SVG_ATTRS.has(lower)) continue;
    if (/^\s*javascript:/i.test(val) || /url\s*\(/i.test(val)) continue;
    const canonicalName =
      lower === "viewbox"
        ? "viewBox"
        : lower === "preserveaspectratio"
          ? "preserveAspectRatio"
          : attr.name;
    clean.setAttribute(canonicalName, val);
  }

  for (const child of Array.from(element.childNodes)) {
    const safeChild = cloneSanitizedSvgNode(child);
    if (safeChild) clean.appendChild(safeChild);
  }
  return clean;
}

export function sanitizeQrSvg(
  svgString: string,
  ariaLabel = "QR Code",
): SVGSVGElement | null {
  if (typeof svgString !== "string" || !svgString.trim()) return null;
  try {
    const parser = new DOMParser();
    const doc = parser.parseFromString(svgString, "image/svg+xml");
    if (doc.querySelector("parsererror")) return null;
    const root = doc.documentElement;
    if (!root || (root.localName || "").toLowerCase() !== "svg") return null;
    const safeNode = cloneSanitizedSvgNode(root);
    if (!safeNode || !(safeNode instanceof SVGSVGElement)) return null;
    safeNode.setAttributeNS("http://www.w3.org/2000/xmlns/", "xmlns", SVG_NS);
    safeNode.setAttribute("role", "img");
    safeNode.setAttribute("aria-label", ariaLabel);
    return safeNode;
  } catch {
    return null;
  }
}

export function serializeSafeQrSvg(
  svgString: string,
  ariaLabel = "QR Code",
): string | null {
  const safeSvg = sanitizeQrSvg(svgString, ariaLabel);
  if (!safeSvg) return null;
  return new XMLSerializer().serializeToString(safeSvg);
}

export function getCurrentHostname(): string {
  return (window.location.hostname || "").trim() || "127.0.0.1";
}

export type DesktopOs = "windows" | "macos" | "linux";

export function detectClientOs(): DesktopOs {
  const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
  if (/Macintosh|Mac OS X/i.test(ua)) return "macos";
  if (/Linux/i.test(ua) && !/Android/i.test(ua)) return "linux";
  return "windows";
}

export function normalizePlatformLabel(
  platform?: string,
  os?: string,
): "Windows" | "Mac OS" | "Linux" | "Android" | "" {
  const s = `${platform ?? ""} ${os ?? ""}`.toLowerCase();
  if (!s.trim()) return "";
  if (s.includes("windows") || /\bwin(32|64)?\b/.test(s)) return "Windows";
  if (s.includes("mac") || s.includes("darwin") || s.includes("osx")) {
    return "Mac OS";
  }
  if (s.includes("android")) return "Android";
  if (
    /linux|ubuntu|debian|fedora|arch|centos|alpine|manjaro|mint|suse|nixos|kali|rhel|rocky|alma|deepin/.test(
      s,
    )
  ) {
    return "Linux";
  }
  return "";
}
