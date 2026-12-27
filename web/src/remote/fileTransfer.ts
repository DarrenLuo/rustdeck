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

export const MAX_DOWNLOAD_BYTES = 256 * 1024 * 1024;

export function validDownloadSize(size: number, reserved = 0): boolean {
  return Number.isSafeInteger(size) && size >= 0 && size <= MAX_DOWNLOAD_BYTES - reserved;
}

export class UploadWindow {
  private offset = 0;
  private nextId = 0;
  private pumping = false;
  private outstanding = new Map<number, number>();
  ackedBytes = 0;
  finishedSent = false;
  cancelled = false;
  readonly file: Blob;

  constructor(file: Blob) {
    this.file = file;
  }

  acknowledge(id: number): boolean {
    const length = this.outstanding.get(id);
    if (length === undefined || this.cancelled) return false;
    this.outstanding.delete(id);
    this.ackedBytes += length;
    return true;
  }

  // One writer per job. ACKs can arrive while a read is pending, so always
  // recheck the window after emitting the next sequential block.
  async pump(send: (id: number, data: ArrayBuffer) => void, finish: () => void) {
    if (this.pumping || this.cancelled || this.finishedSent) return;
    this.pumping = true;
    try {
      while (!this.cancelled && this.outstanding.size < FILE_UPLOAD_WINDOW) {
        if (this.offset === this.file.size) {
          if (!this.outstanding.size && this.ackedBytes === this.file.size) {
            finish();
            this.finishedSent = true;
          }
          return;
        }
        const end = Math.min(this.file.size, this.offset + FILE_UPLOAD_CHUNK_SIZE);
        const data = await this.file.slice(this.offset, end).arrayBuffer();
        if (this.cancelled) return;
        if (data.byteLength !== end - this.offset) throw new Error("Incomplete file read");
        const id = this.nextId++;
        send(id, data);
        this.outstanding.set(id, data.byteLength);
        this.offset = end;
      }
    } finally {
      this.pumping = false;
    }
  }
}

function windowsPeer(platform: string): boolean {
  return /^win(dows|32|64)?\b/i.test(platform);
}

/** A backslash and leading/trailing whitespace are legal POSIX filename bytes. */
export function joinRemotePath(dir: string, name: string, platform = ""): string {
  const sep = windowsPeer(platform) ? "\\" : "/";
  if (!dir || dir.endsWith(sep) || dir.endsWith("/")) return dir + name;
  return dir + sep + name;
}

export function parentRemotePath(path: string, platform = ""): string {
  const windows = windowsPeer(platform);
  const base = windows ? path.replace(/[\\/]+$/, "") : path.replace(/\/+$/, "");
  if (!base) return "";
  const index = Math.max(base.lastIndexOf("/"), windows ? base.lastIndexOf("\\") : -1);
  if (index < 0) return "";
  if (!index || (windows && index === 2 && base[1] === ":")) return base.slice(0, index + 1);
  return base.slice(0, index);
}

/** Slice the original path so breadcrumbs retain UNC prefixes and repeated separators. */
export function splitPathBreadcrumbs(path: string, platform = ""): { label: string; path: string }[] {
  const windows = windowsPeer(platform);
  const out: { label: string; path: string }[] = [];
  if (!windows && path.startsWith("/")) out.push({ label: "/", path: "/" });
  for (const match of path.matchAll(windows ? /[^\\/]+/g : /[^/]+/g)) {
    const label = match[0];
    let end = match.index + label.length;
    if (windows && /^[A-Za-z]:$/.test(label) && end < path.length) end++;
    out.push({ label, path: path.slice(0, end) });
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
