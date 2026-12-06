import type { SupportedDecoding } from "../api/remote";
import {
  buildWebmFrameCluster,
  buildWebmInitSegment,
  type WebmVideoCodec,
} from "./webmMuxer";

export type DecoderMode = "webcodecs" | "mse" | "unsupported";

export interface DecoderProbeResult {
  mode: DecoderMode;
  decoding: SupportedDecoding;
  supportedCodecs: string[];
  secureContext: boolean;
}

export interface DecodedVideoStats {
  fps: number;
  codec: string;
  width: number;
  height: number;
  mode: DecoderMode;
}

export interface ParsedCursorData {
  id: string;
  hotx: number;
  hoty: number;
  width: number;
  height: number;
  cssCursor: string;
}

/** Matches Rust `VideoCodec` enum in `src/remote/wire.rs`. */
const CODEC_ID_TO_NAME: Record<number, string> = {
  1: "vp9",
  2: "h264",
  3: "vp8",
  4: "av1",
  5: "h265",
};

const WEBCODECS_CONFIG_STRING: Record<number, string> = {
  1: "vp09.00.10.08",
  2: "avc1.42E01F", // Annex-B when `description` is omitted
  3: "vp8",
  4: "av01.0.04M.08",
  5: "hev1.1.6.L93.B0",
};

function getMediaSourceCtor(): typeof MediaSource | undefined {
  if (typeof window === "undefined") return undefined;
  if (typeof window.MediaSource !== "undefined") return window.MediaSource;
  const managed = (window as unknown as { ManagedMediaSource?: typeof MediaSource })
    .ManagedMediaSource;
  return managed;
}

/**
 * Probes browser decoding capabilities and builds the RustDesk `SupportedDecoding`
 * negotiation struct.
 *
 * - Secure contexts (`https://` / `localhost`): prefers native **WebCodecs** (GPU hardware, lowest latency).
 * - Plain `http://` LAN origins: automatically falls back to **Live WebM MSE** (`MediaSource` VP9/VP8,
 *   still GPU hardware-decoded with zero extra WASM download!).
 */
export async function probeBrowserDecoder(): Promise<DecoderProbeResult> {
  const secureContext = typeof window !== "undefined" && Boolean(window.isSecureContext);

  // Track 1: Native WebCodecs (GPU hardware, <15ms latency)
  if (typeof VideoDecoder !== "undefined" && typeof EncodedVideoChunk !== "undefined") {
    const check = async (codec: string): Promise<boolean> => {
      try {
        const res = await VideoDecoder.isConfigSupported({
          codec,
          optimizeForLatency: true,
        });
        return Boolean(res.supported);
      } catch {
        return false;
      }
    };

    const [vp9, h264, vp8, av1, h265] = await Promise.all([
      check(WEBCODECS_CONFIG_STRING[1]),
      check(WEBCODECS_CONFIG_STRING[2]),
      check(WEBCODECS_CONFIG_STRING[3]),
      check(WEBCODECS_CONFIG_STRING[4]),
      check(WEBCODECS_CONFIG_STRING[5]),
    ]);

    const supportedCodecs: string[] = [];
    if (vp9) supportedCodecs.push("vp9");
    if (h264) supportedCodecs.push("h264");
    if (vp8) supportedCodecs.push("vp8");
    if (av1) supportedCodecs.push("av1");
    if (h265) supportedCodecs.push("h265");

    if (supportedCodecs.length > 0) {
      // Prefer VP9 (always built into every unmodified RustDesk peer, crisp text, GPU decoded)
      const prefer = vp9 ? 1 : h264 ? 2 : vp8 ? 4 : av1 ? 5 : 3;
      return {
        mode: "webcodecs",
        decoding: {
          vp9: vp9 ? 1 : 0,
          h264: h264 ? 1 : 0,
          h265: h265 ? 1 : 0,
          vp8: vp8 ? 1 : 0,
          av1: av1 ? 1 : 0,
          prefer,
        },
        supportedCodecs,
        secureContext,
      };
    }
  }

  // Track 2: Live WebM MediaSource Extensions (works over plain HTTP LAN, GPU hardware decoded)
  const MS = getMediaSourceCtor();
  if (MS && typeof MS.isTypeSupported === "function") {
    const vp9 = MS.isTypeSupported('video/webm; codecs="vp9"');
    const vp8 = MS.isTypeSupported('video/webm; codecs="vp8"');
    const supportedCodecs: string[] = [];
    if (vp9) supportedCodecs.push("vp9");
    if (vp8) supportedCodecs.push("vp8");

    if (supportedCodecs.length > 0) {
      return {
        mode: "mse",
        decoding: {
          vp9: vp9 ? 1 : 0,
          h264: 0,
          h265: 0,
          vp8: vp8 ? 1 : 0,
          av1: 0,
          prefer: vp9 ? 1 : 4,
        },
        supportedCodecs,
        secureContext,
      };
    }
  }

  return {
    mode: "unsupported",
    decoding: { vp9: 0, h264: 0, h265: 0, vp8: 0, av1: 0, prefer: 0 },
    supportedCodecs: [],
    secureContext,
  };
}

/**
 * Decodes a binary `0x02` CursorData packet from RustDeck into a cached CSS `url(...)` cursor.
 * Header layout: `[0x02, hotx(i16le), hoty(i16le), width(u16le), height(u16le), id(u64le), rgba...]`
 */
export function parseCursorBinaryPacket(buf: ArrayBuffer): ParsedCursorData | null {
  if (buf.byteLength < 17) return null;
  const view = new DataView(buf);
  if (view.getUint8(0) !== 0x02) return null;

  const hotx = view.getInt16(1, true);
  const hoty = view.getInt16(3, true);
  const width = view.getUint16(5, true);
  const height = view.getUint16(7, true);
  const id = view.getBigUint64(9, true).toString();

  const expectedBytes = width * height * 4;
  if (width === 0 || height === 0 || width > 256 || height > 256) return null;
  if (buf.byteLength < 17 + expectedBytes) return null;

  const rgba = new Uint8ClampedArray(buf, 17, expectedBytes);
  const off = document.createElement("canvas");
  off.width = width;
  off.height = height;
  const ctx = off.getContext("2d");
  if (!ctx) return null;
  const img = new ImageData(new Uint8ClampedArray(rgba), width, height);
  ctx.putImageData(img, 0, 0);
  const dataUrl = off.toDataURL("image/png");
  const clampedHotX = Math.max(0, Math.min(width - 1, hotx));
  const clampedHotY = Math.max(0, Math.min(height - 1, hoty));

  return {
    id,
    hotx: clampedHotX,
    hoty: clampedHotY,
    width,
    height,
    cssCursor: `url(${dataUrl}) ${clampedHotX} ${clampedHotY}, auto`,
  };
}

export interface VideoEngineCallbacks {
  onStats?: (stats: DecodedVideoStats) => void;
  onResolution?: (width: number, height: number) => void;
  onRequestKeyframe?: () => void;
  onError?: (message: string) => void;
}

/**
 * Unified dual-track video decoding engine supporting:
 * - Track 1 (`webcodecs`): renders decoded GPU `VideoFrame`s onto `<canvas>`
 * - Track 2 (`mse`): muxes raw VP9/VP8 frames into live WebM Clusters fed into `<video>`
 */
export class RemoteVideoEngine {
  private readonly mode: DecoderMode;
  private readonly callbacks: VideoEngineCallbacks;
  private canvas: HTMLCanvasElement | null = null;
  private ctx2d: CanvasRenderingContext2D | null = null;
  private videoEl: HTMLVideoElement | null = null;

  // WebCodecs state
  private wcDecoder: VideoDecoder | null = null;
  private wcCodecId = 0;
  private waitingForKey = true;
  private lastKeyframeReqAt = 0;

  // MSE state
  private mediaSource: MediaSource | null = null;
  private objectUrl: string | null = null;
  private sourceBuffer: SourceBuffer | null = null;
  private mseCodec: WebmVideoCodec | null = null;
  private mseQueue: Uint8Array[] = [];
  private mseStartedAt = 0;
  private mseLastTsMs = 0;
  private mseSyncTimer: number | null = null;
  private msePrunePending = false;
  private expectedWidth = 1920;
  private expectedHeight = 1080;

  // Telemetry
  private activeCodecName = "";
  private currentWidth = 0;
  private currentHeight = 0;
  private framesInWindow = 0;
  private fpsTimer: number | null = null;
  private destroyed = false;

  constructor(mode: DecoderMode, callbacks: VideoEngineCallbacks) {
    this.mode = mode;
    this.callbacks = callbacks;
    this.fpsTimer = window.setInterval(() => {
      if (this.destroyed) return;
      this.callbacks.onStats?.({
        fps: this.framesInWindow,
        codec: this.activeCodecName,
        width: this.currentWidth,
        height: this.currentHeight,
        mode: this.mode,
      });
      this.framesInWindow = 0;
    }, 1000);
  }

  attachCanvas(canvas: HTMLCanvasElement | null): void {
    this.canvas = canvas;
    this.ctx2d = canvas
      ? canvas.getContext("2d", { alpha: false, desynchronized: true })
      : null;
  }

  attachVideo(video: HTMLVideoElement | null): void {
    this.videoEl = video;
    if (video) {
      video.onresize = () => {
        if (video.videoWidth > 0 && video.videoHeight > 0) {
          this.updateResolution(video.videoWidth, video.videoHeight);
        }
      };
    }
  }

  setExpectedDisplaySize(width: number, height: number): void {
    if (width > 0 && height > 0) {
      this.expectedWidth = width;
      this.expectedHeight = height;
    }
  }

  resetForDisplaySwitch(): void {
    this.waitingForKey = true;
    if (this.mode === "webcodecs" && this.wcDecoder && this.wcDecoder.state === "configured") {
      try {
        this.wcDecoder.reset();
        this.wcCodecId = 0;
      } catch {
        this.closeWebCodecs();
      }
    }
  }

  /**
   * Feeds a binary `0x01` VideoFrame packet from RustDeck:
   * `[0x01, codec(u8), key(u8), display(u8), pts(i64le), raw_frame_bytes...]`
   */
  feedVideoPacket(buf: ArrayBuffer): void {
    if (this.destroyed || buf.byteLength <= 12) return;
    const view = new DataView(buf);
    if (view.getUint8(0) !== 0x01) return;

    const codecId = view.getUint8(1);
    const isKey = view.getUint8(2) !== 0;
    const ptsLow = view.getUint32(4, true);
    const ptsHigh = view.getInt32(8, true);
    const ptsUs = Math.max(0, (ptsHigh * 0x100000000 + ptsLow) * 1000);
    const payload = new Uint8Array(buf, 12);

    this.activeCodecName = CODEC_ID_TO_NAME[codecId] ?? `codec-${codecId}`;

    if (this.mode === "webcodecs") {
      this.decodeWebCodecs(codecId, isKey, ptsUs, payload);
    } else if (this.mode === "mse") {
      this.decodeMse(codecId, isKey, payload);
    }
  }

  private requestKeyframeThrottled(): void {
    const now = performance.now();
    if (now - this.lastKeyframeReqAt >= 1500) {
      this.lastKeyframeReqAt = now;
      this.callbacks.onRequestKeyframe?.();
    }
  }

  private updateResolution(width: number, height: number): void {
    if (width !== this.currentWidth || height !== this.currentHeight) {
      this.currentWidth = width;
      this.currentHeight = height;
      this.callbacks.onResolution?.(width, height);
    }
  }

  // ---------------------------------------------------------------------------
  // Track 1: WebCodecs GPU Hardware Decoder
  // ---------------------------------------------------------------------------

  private ensureWebCodecs(codecId: number): boolean {
    const codecString = WEBCODECS_CONFIG_STRING[codecId];
    if (!codecString) return false;

    if (this.wcDecoder && this.wcCodecId === codecId && this.wcDecoder.state === "configured") {
      return true;
    }

    this.closeWebCodecs();
    this.waitingForKey = true;

    try {
      const decoder = new VideoDecoder({
        output: (frame: VideoFrame) => {
          try {
            const w = frame.displayWidth || frame.codedWidth;
            const h = frame.displayHeight || frame.codedHeight;
            if (this.canvas && this.ctx2d && w > 0 && h > 0) {
              if (this.canvas.width !== w || this.canvas.height !== h) {
                this.canvas.width = w;
                this.canvas.height = h;
              }
              this.ctx2d.drawImage(frame, 0, 0, w, h);
              this.updateResolution(w, h);
              this.framesInWindow += 1;
            }
          } finally {
            frame.close();
          }
        },
        error: () => {
          this.waitingForKey = true;
          this.closeWebCodecs();
          this.requestKeyframeThrottled();
        },
      });
      decoder.configure({
        codec: codecString,
        optimizeForLatency: true,
      });
      this.wcDecoder = decoder;
      this.wcCodecId = codecId;
      return true;
    } catch (err) {
      this.callbacks.onError?.(
        err instanceof Error ? err.message : "Failed to initialize WebCodecs decoder",
      );
      return false;
    }
  }

  private decodeWebCodecs(
    codecId: number,
    isKey: boolean,
    ptsUs: number,
    payload: Uint8Array,
  ): void {
    if (!this.ensureWebCodecs(codecId) || !this.wcDecoder) return;

    if (this.waitingForKey) {
      if (!isKey) {
        this.requestKeyframeThrottled();
        return;
      }
      this.waitingForKey = false;
    }

    // Backpressure protection: if GPU decode queue falls behind, wait cleanly for next keyframe
    if (this.wcDecoder.decodeQueueSize > 4 && !isKey) {
      this.waitingForKey = true;
      this.requestKeyframeThrottled();
      return;
    }

    try {
      const chunk = new EncodedVideoChunk({
        type: isKey ? "key" : "delta",
        timestamp: ptsUs,
        data: payload,
      });
      this.wcDecoder.decode(chunk);
    } catch {
      this.waitingForKey = true;
      this.closeWebCodecs();
      this.requestKeyframeThrottled();
    }
  }

  private closeWebCodecs(): void {
    if (this.wcDecoder) {
      try {
        if (this.wcDecoder.state !== "closed") {
          this.wcDecoder.close();
        }
      } catch {
        // Ignore close errors
      }
      this.wcDecoder = null;
      this.wcCodecId = 0;
    }
  }

  // ---------------------------------------------------------------------------
  // Track 2: Plain HTTP Live WebM MediaSource Extensions (still GPU decoded)
  // ---------------------------------------------------------------------------

  private initMse(codec: WebmVideoCodec): void {
    this.closeMse();
    const MS = getMediaSourceCtor();
    const video = this.videoEl;
    if (!MS || !video) return;

    this.mseCodec = codec;
    this.mseStartedAt = performance.now();
    this.mseLastTsMs = 0;
    this.waitingForKey = true;

    const ms = new MS();
    this.mediaSource = ms;
    const url = URL.createObjectURL(ms);
    this.objectUrl = url;
    video.src = url;
    video.muted = true;
    video.playsInline = true;
    video.autoplay = true;

    ms.addEventListener("sourceopen", () => {
      if (this.destroyed || this.mediaSource !== ms) return;
      try {
        const mime =
          codec === "vp9" ? 'video/webm; codecs="vp9"' : 'video/webm; codecs="vp8"';
        const sb = ms.addSourceBuffer(mime);
        sb.mode = "segments";
        this.sourceBuffer = sb;
        sb.addEventListener("updateend", () => {
          this.flushMseQueue();
          this.syncMseLiveEdge();
        });
        sb.addEventListener("error", () => {
          this.waitingForKey = true;
          this.requestKeyframeThrottled();
        });

        // Prepend WebM init segment ahead of any waiting keyframes
        const initSeg = buildWebmInitSegment(
          codec,
          this.expectedWidth,
          this.expectedHeight,
        );
        this.mseQueue.unshift(initSeg);
        this.flushMseQueue();
      } catch (err) {
        this.callbacks.onError?.(
          err instanceof Error ? err.message : "Failed to initialize live WebM MSE buffer",
        );
      }
    });

    this.mseSyncTimer = window.setInterval(() => {
      this.syncMseLiveEdge();
    }, 250);
  }

  private decodeMse(codecId: number, isKey: boolean, payload: Uint8Array): void {
    const codec: WebmVideoCodec | null =
      codecId === 1 ? "vp9" : codecId === 3 ? "vp8" : null;
    if (!codec) return;

    if (!this.mediaSource || this.mseCodec !== codec) {
      this.initMse(codec);
    }

    if (this.waitingForKey) {
      if (!isKey) {
        this.requestKeyframeThrottled();
        return;
      }
      this.waitingForKey = false;
    }

    // Drop backlog on keyframe arrival to keep latency tight
    if (isKey && this.mseQueue.length > 6) {
      this.mseQueue = [];
    } else if (this.mseQueue.length > 24 && !isKey) {
      this.waitingForKey = true;
      this.requestKeyframeThrottled();
      return;
    }

    const nowMs = Math.max(0, Math.round(performance.now() - this.mseStartedAt));
    const tsMs = nowMs <= this.mseLastTsMs ? this.mseLastTsMs + 1 : nowMs;
    this.mseLastTsMs = tsMs;

    const cluster = buildWebmFrameCluster(tsMs, isKey, payload);
    this.mseQueue.push(cluster);
    this.framesInWindow += 1;

    if (isKey) {
      this.msePrunePending = true;
    }
    this.flushMseQueue();
  }

  private flushMseQueue(): void {
    const sb = this.sourceBuffer;
    const ms = this.mediaSource;
    if (!sb || !ms || ms.readyState !== "open" || sb.updating) return;

    // Periodically trim old played buffer so long sessions keep RAM tiny
    if (this.msePrunePending && this.videoEl && sb.buffered.length > 0) {
      this.msePrunePending = false;
      const start = sb.buffered.start(0);
      const safeCut = this.videoEl.currentTime - 2.0;
      if (safeCut > start + 1.0) {
        try {
          sb.remove(start, safeCut);
          return;
        } catch {
          // Proceed with append if remove rejected
        }
      }
    }

    const next = this.mseQueue.shift();
    if (!next) return;
    try {
      const copy = new Uint8Array(next.byteLength);
      copy.set(next);
      sb.appendBuffer(copy);
    } catch {
      this.mseQueue = [];
      this.waitingForKey = true;
      this.requestKeyframeThrottled();
    }
  }

  private syncMseLiveEdge(): void {
    const video = this.videoEl;
    if (!video || video.buffered.length === 0) return;
    const liveEdge = video.buffered.end(video.buffered.length - 1);
    const lag = liveEdge - video.currentTime;
    if (lag > 0.22) {
      try {
        video.currentTime = Math.max(0, liveEdge - 0.03);
      } catch {
        // Ignore seek errors while loading
      }
    }
    if (video.paused && video.readyState >= 2) {
      void video.play().catch(() => {});
    }
  }

  private closeMse(): void {
    if (this.mseSyncTimer !== null) {
      window.clearInterval(this.mseSyncTimer);
      this.mseSyncTimer = null;
    }
    this.mseQueue = [];
    this.sourceBuffer = null;
    if (this.mediaSource) {
      try {
        if (this.mediaSource.readyState === "open") {
          this.mediaSource.endOfStream();
        }
      } catch {
        // Ignore
      }
      this.mediaSource = null;
    }
    if (this.objectUrl) {
      URL.revokeObjectURL(this.objectUrl);
      this.objectUrl = null;
    }
    if (this.videoEl) {
      this.videoEl.removeAttribute("src");
      this.videoEl.load();
    }
    this.mseCodec = null;
  }

  destroy(): void {
    this.destroyed = true;
    if (this.fpsTimer !== null) {
      window.clearInterval(this.fpsTimer);
      this.fpsTimer = null;
    }
    this.closeWebCodecs();
    this.closeMse();
  }
}
