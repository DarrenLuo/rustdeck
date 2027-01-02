/**
 * Binary packet framing & bounded sliding-window streaming controller for
 * Web Remote File Transfer (packet 0x04 downloads, packet 0x05 uploads).
 */

export const FILE_UPLOAD_CHUNK_SIZE = 64 * 1024;
export const SESSION_UPLOAD_CREDITS = 16;
export const MAX_UPLOAD_WS_BUFFERED_BYTES = 512 * 1024;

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

type UploadStep = () => Promise<"more" | "last" | "blocked" | void>;

export class UploadCreditPool {
  private available = SESSION_UPLOAD_CREDITS;
  private ready = new Map<UploadWindow, UploadStep>();
  private running: Promise<void> | null = null;
  private retry: ReturnType<typeof setTimeout> | undefined;

  enqueue(job: UploadWindow, step: UploadStep) {
    this.ready.set(job, step);
    return this.pump();
  }

  release(count: number) {
    this.available += count;
    if (this.ready.size) void this.pump();
  }

  cancel(job: UploadWindow, count: number) {
    this.ready.delete(job);
    if (!this.ready.size) {
      clearTimeout(this.retry);
      this.retry = undefined;
    }
    this.release(count);
  }

  private pump(): Promise<void> {
    if (this.running) return this.running;
    clearTimeout(this.retry);
    this.retry = undefined;
    // One read at a time. Move the writer to the back after each block,
    // keeping its place across ACKs, reentrant pumps and socket stalls.
    this.running = Promise.resolve().then(async () => {
      try {
        while (this.available > 0 && this.ready.size) {
          const [job, step] = this.ready.entries().next().value!;
          const result = await step();
          // A cancellation queued by send() can already have returned this credit.
          if (result === "more" || result === "last") this.available--;
          if (job.cancelled) continue;
          if (result === "blocked") {
            this.retry = setTimeout(() => void this.pump(), 20);
            return;
          }
          this.ready.delete(job);
          if (result === "more") this.ready.set(job, step);
        }
      } finally {
        this.running = null;
      }
    });
    return this.running;
  }
}

export class UploadWindow {
  private offset = 0;
  private nextId = 0;
  private readonly pool: UploadCreditPool;
  private outstanding = new Map<number, number>();
  private stopped = false;
  ackedBytes = 0;
  finishedSent = false;
  readonly file: Blob;

  constructor(file: Blob, pool = new UploadCreditPool()) {
    this.file = file;
    this.pool = pool;
  }

  get cancelled() {
    return this.stopped;
  }

  set cancelled(value: boolean) {
    this.stopped = value;
    if (value) {
      this.pool.cancel(this, this.outstanding.size);
      this.outstanding.clear();
    }
  }

  acknowledge(id: number): boolean {
    const length = this.outstanding.get(id);
    if (length === undefined) return false;
    this.outstanding.delete(id);
    this.ackedBytes += length;
    this.pool.release(1);
    return true;
  }

  async pump(
    send: (id: number, data: ArrayBuffer) => void,
    finish: () => void,
    canSend?: () => boolean,
    onError?: (error: unknown) => void,
  ) {
    if (this.cancelled || this.finishedSent) return;
    const fail = (error: unknown) => {
      this.cancelled = true;
      if (!onError) throw error;
      onError(error);
    };
    if (this.ackedBytes === this.file.size) {
      try {
        finish();
        this.finishedSent = true;
      } catch (error) {
        fail(error);
      }
      return;
    }
    if (this.offset === this.file.size) return;
    return this.pool.enqueue(this, async () => {
      try {
        if (canSend && !canSend()) return "blocked";
        const end = Math.min(this.file.size, this.offset + FILE_UPLOAD_CHUNK_SIZE);
        const data = await this.file.slice(this.offset, end).arrayBuffer();
        if (this.cancelled) return;
        if (canSend && !canSend()) return "blocked";
        if (data.byteLength !== end - this.offset) throw new Error("Incomplete file read");
        const id = this.nextId++;
        send(id, data);
        this.outstanding.set(id, data.byteLength);
        this.offset = end;
        return end === this.file.size ? "last" : "more";
      } catch (error) {
        fail(error);
      }
    });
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

export function droppedFiles(transfer: DataTransfer) {
  if (!transfer.items.length) return { files: Array.from(transfer.files), skippedDir: false };

  const files: File[] = [];
  let skippedDir = false;
  for (const item of transfer.items) {
    if (item.kind !== "file") continue;
    if (item.webkitGetAsEntry?.()?.isDirectory) {
      skippedDir = true;
      continue;
    }
    const file = item.getAsFile();
    if (file) files.push(file);
  }
  return { files, skippedDir };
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
