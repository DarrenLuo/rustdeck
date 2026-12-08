/**
 * Binary packet framing & bounded sliding-window streaming controller for
 * Web Remote File Transfer (packet 0x04 downloads, packet 0x05 uploads).
 */

export const FILE_UPLOAD_CHUNK_SIZE = 64 * 1024;
export const FILE_UPLOAD_WINDOW = 4;

export interface FileTransferTask {
  jobId: number;
  direction: "download" | "upload";
  name: string;
  remotePath: string;
  totalBytes: number;
  transferredBytes: number;
  startedAt: number;
  status: "active" | "done" | "error" | "cancelled";
  error?: string;
}

export interface ParsedDownloadChunk {
  jobId: number;
  fileNum: number;
  payload: Uint8Array;
}

/** Parses a server->browser `0x04` file download chunk binary frame. */
export function parseFileDownloadPacket(buf: ArrayBuffer): ParsedDownloadChunk | null {
  if (buf.byteLength < 9) return null;
  const view = new DataView(buf);
  if (view.getUint8(0) !== 0x04) return null;
  const jobId = view.getInt32(1, true);
  const fileNum = view.getInt32(5, true);
  // Copy slice out of the WS ArrayBuffer so the underlying buffer isn't retained unnecessarily
  const payload = new Uint8Array(buf.slice(9));
  return { jobId, fileNum, payload };
}

/** Builds a browser->server `0x05` file upload chunk binary frame. */
export function buildFileUploadPacket(
  jobId: number,
  blkId: number,
  chunk: ArrayBuffer,
): ArrayBuffer {
  const out = new Uint8Array(9 + chunk.byteLength);
  const view = new DataView(out.buffer);
  view.setUint8(0, 0x05);
  view.setInt32(1, jobId, true);
  view.setUint32(5, blkId, true);
  out.set(new Uint8Array(chunk), 9);
  return out.buffer;
}

/** Detects whether a remote filesystem path uses Windows backslash conventions. */
export function isWindowsPath(path: string): boolean {
  return /^[A-Za-z]:/.test(path) || path.includes("\\");
}

/** Joins a remote directory path and child name preserving Windows or POSIX separators. */
export function joinRemotePath(dir: string, name: string): string {
  const cleanDir = dir.trim();
  const cleanName = name.trim();
  if (!cleanDir) return cleanName;
  const sep = isWindowsPath(cleanDir) ? "\\" : "/";
  if (cleanDir.endsWith("\\") || cleanDir.endsWith("/")) {
    return `${cleanDir}${cleanName}`;
  }
  return `${cleanDir}${sep}${cleanName}`;
}

/** Computes the parent directory of a remote path (`""` returns root/drives). */
export function parentRemotePath(path: string): string {
  const trimmed = path.trim();
  if (!trimmed || trimmed === "/") return "";
  if (isWindowsPath(trimmed)) {
    const withoutTrailing = trimmed.replace(/\\+$/, "");
    // Drive root like "C:" -> go up to drive list ("")
    if (/^[A-Za-z]:$/.test(withoutTrailing)) {
      return "";
    }
    const idx = withoutTrailing.lastIndexOf("\\");
    if (idx < 0) return "";
    const parent = withoutTrailing.slice(0, idx);
    return /^[A-Za-z]:$/.test(parent) ? `${parent}\\` : parent;
  }
  const withoutTrailing = trimmed.replace(/\/+$/, "");
  const idx = withoutTrailing.lastIndexOf("/");
  if (idx <= 0) return "/";
  return withoutTrailing.slice(0, idx);
}

/** Splits a remote path into clickable breadcrumb segments. */
export function splitPathBreadcrumbs(path: string): { label: string; path: string }[] {
  const trimmed = path.trim();
  if (!trimmed) return [];
  if (isWindowsPath(trimmed)) {
    const parts = trimmed.split("\\").filter(Boolean);
    const out: { label: string; path: string }[] = [];
    let acc = "";
    for (let i = 0; i < parts.length; i++) {
      const seg = parts[i];
      if (i === 0 && /^[A-Za-z]:$/.test(seg)) {
        acc = `${seg}\\`;
      } else {
        acc = acc.endsWith("\\") ? `${acc}${seg}` : `${acc}\\${seg}`;
      }
      out.push({ label: seg, path: acc });
    }
    return out;
  }
  const parts = trimmed.split("/").filter(Boolean);
  const out: { label: string; path: string }[] = [{ label: "/", path: "/" }];
  let acc = "";
  for (const seg of parts) {
    acc = `${acc}/${seg}`;
    out.push({ label: seg, path: acc });
  }
  return out;
}

export function formatFileSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "0 B";
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB", "TB"];
  let v = bytes / 1024;
  let u = 0;
  while (v >= 1024 && u < units.length - 1) {
    v /= 1024;
    u++;
  }
  return `${v >= 100 ? v.toFixed(0) : v >= 10 ? v.toFixed(1) : v.toFixed(2)} ${units[u]}`;
}

export function triggerBrowserBlobDownload(chunks: Uint8Array[], fileName: string): void {
  // Zero-copy when each chunk owns an exact-sized ArrayBuffer (the common path from parseFileDownloadPacket).
  const blobParts: BlobPart[] = chunks.map((chunk) =>
    chunk.buffer instanceof ArrayBuffer &&
    chunk.byteOffset === 0 &&
    chunk.byteLength === chunk.buffer.byteLength
      ? chunk.buffer
      : chunk.slice().buffer,
  );
  const blob = new Blob(blobParts, { type: "application/octet-stream" });
  const url = URL.createObjectURL(blob);
  const a = document.createElement("a");
  a.href = url;
  a.download = fileName || "download";
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  window.setTimeout(() => URL.revokeObjectURL(url), 10_000);
}
