import type { SupportedDecoding } from "../api/remote";
import {
  buildWebmFrameCluster,
  buildWebmInitSegment,
  type WebmVideoCodec,
} from "./webmMuxer.ts";

export type DecoderMode = "webcodecs" | "mse" | "unsupported";
export type CodecPreference = "auto" | "h264" | "vp9" | "h265" | "vp8" | "av1";
type VideoCodec = Exclude<CodecPreference, "auto">;

// SupportedDecoding.prefer uses different IDs from the video packet header.
const CODEC_PREFERENCE_IDS: Record<CodecPreference, number> = {
  auto: 0, vp9: 1, h264: 2, h265: 3, vp8: 4, av1: 5,
};

export interface DecoderProbeResult {
  mode: DecoderMode;
  decoding: SupportedDecoding;
  supportedCodecs: VideoCodec[];
  secureContext: boolean;
}

export function isCodecPreference(value: unknown): value is CodecPreference {
  return typeof value === "string" && Object.hasOwn(CODEC_PREFERENCE_IDS, value);
}

export function applyCodecPreference(probe: DecoderProbeResult, pref: CodecPreference): SupportedDecoding {
  if (probe.mode !== "webcodecs") return probe.decoding;
  const prefer = pref === "auto" || probe.supportedCodecs.includes(pref) ? CODEC_PREFERENCE_IDS[pref] : 0;
  return { ...probe.decoding, prefer };
}

export function coalesceUint8Arrays(chunks: Uint8Array[]): Uint8Array<ArrayBuffer> {
  if (chunks.length === 1) return new Uint8Array(chunks[0]);
  const merged = new Uint8Array(chunks.reduce((size, chunk) => size + chunk.byteLength, 0));
  let offset = 0;
  for (const chunk of chunks) {
    merged.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return merged;
}

export interface DecodedVideoStats {
  fps: number;
  codec: string;
  width: number;
  height: number;
  mode: DecoderMode;
  hardwareAcceleration: "hardware" | "software" | "mse";
}

export interface ParsedCursorData {
  id: string;
  hotx: number;
  hoty: number;
  width: number;
  height: number;
  cssCursor: string;
  dataUrl: string;
}

/** Matches Rust `VideoCodec` enum in `src/remote/wire.rs`. */
const CODEC_ID_TO_NAME: Record<number, string> = {
  1: "vp9",
  2: "h264",
  3: "vp8",
  4: "av1",
  5: "h265",
};

/** 4K@60-capable WebCodecs codec strings used for probing & fallback config. */
const WEBCODECS_CONFIG_STRING: Record<number, string> = {
  1: "vp09.00.51.08",
  2: "avc1.640033", // High Profile L5.1 fallback; overridden by SPS when present
  3: "vp8",
  4: "av01.0.12M.08",
  5: "hev1.1.6.L153.B0",
};

const MAX_CSS_CURSOR_DIM = 128;
const MAX_CONSECUTIVE_WC_ERRORS = 6;
const KEYFRAME_REQUEST_COOLDOWN_MS = 800;
const MSE_PERIODIC_PRUNE_MS = 12_000;

function getMediaSourceCtor(): typeof MediaSource | undefined {
  if (typeof window === "undefined") return undefined;
  if (typeof window.MediaSource !== "undefined") return window.MediaSource;
  const managed = (window as unknown as { ManagedMediaSource?: typeof MediaSource })
    .ManagedMediaSource;
  return managed;
}

/**
 * Extracts exact `avc1.PPCCLL` codec string from an H.264 Annex-B bitstream by locating
 * the SPS NAL unit (type 7) and reading `[profile_idc, constraint_flags, level_idc]`.
 */
function parseH264CodecFromAnnexB(data: Uint8Array): string | null {
  const len = data.length;
  let i = 0;
  while (i + 4 < len) {
    let startLen = 0;
    if (data[i] === 0 && data[i + 1] === 0) {
      if (data[i + 2] === 1) {
        startLen = 3;
      } else if (data[i + 2] === 0 && data[i + 3] === 1) {
        startLen = 4;
      }
    }
    if (startLen > 0) {
      const nalIdx = i + startLen;
      if (nalIdx + 3 < len) {
        const nalType = data[nalIdx] & 0x1f;
        if (nalType === 7) {
          const p = data[nalIdx + 1].toString(16).padStart(2, "0").toUpperCase();
          const c = data[nalIdx + 2].toString(16).padStart(2, "0").toUpperCase();
          const l = data[nalIdx + 3].toString(16).padStart(2, "0").toUpperCase();
          return `avc1.${p}${c}${l}`;
        }
      }
      i = nalIdx + 1;
    } else {
      i += 1;
    }
  }
  return null;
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

    const [vp9, h264High, h264Base, vp8, av1, h265] = await Promise.all([
      check(WEBCODECS_CONFIG_STRING[1]),
      check(WEBCODECS_CONFIG_STRING[2]),
      check("avc1.42E01F"),
      check(WEBCODECS_CONFIG_STRING[3]),
      check(WEBCODECS_CONFIG_STRING[4]),
      check(WEBCODECS_CONFIG_STRING[5]),
    ]);
    const h264 = h264High || h264Base;

    const supportedCodecs: VideoCodec[] = [];
    if (vp9) supportedCodecs.push("vp9");
    if (h264) supportedCodecs.push("h264");
    if (vp8) supportedCodecs.push("vp8");
    if (av1) supportedCodecs.push("av1");
    if (h265) supportedCodecs.push("h265");

    if (supportedCodecs.length > 0) {
      return {
        mode: "webcodecs",
        decoding: {
          vp9: vp9 ? 1 : 0,
          h264: h264 ? 1 : 0,
          h265: h265 ? 1 : 0,
          vp8: vp8 ? 1 : 0,
          av1: av1 ? 1 : 0,
          prefer: 0,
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
    const supportedCodecs: VideoCodec[] = [];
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
 * Automatically downscales cursors larger than 128×128 so browsers do not silently ignore them.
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
  if (width === 0 || height === 0 || width > 512 || height > 512) return null;
  if (buf.byteLength < 17 + expectedBytes) return null;

  const rgba = new Uint8ClampedArray(buf, 17, expectedBytes);
  const srcCanvas = document.createElement("canvas");
  srcCanvas.width = width;
  srcCanvas.height = height;
  const srcCtx = srcCanvas.getContext("2d");
  if (!srcCtx) return null;
  srcCtx.putImageData(new ImageData(new Uint8ClampedArray(rgba), width, height), 0, 0);

  let finalW = width;
  let finalH = height;
  let finalHotX = hotx;
  let finalHotY = hoty;
  let outCanvas = srcCanvas;

  if (width > MAX_CSS_CURSOR_DIM || height > MAX_CSS_CURSOR_DIM) {
    const scale = Math.min(MAX_CSS_CURSOR_DIM / width, MAX_CSS_CURSOR_DIM / height);
    finalW = Math.max(1, Math.round(width * scale));
    finalH = Math.max(1, Math.round(height * scale));
    finalHotX = Math.round(hotx * scale);
    finalHotY = Math.round(hoty * scale);
    const dst = document.createElement("canvas");
    dst.width = finalW;
    dst.height = finalH;
    const dstCtx = dst.getContext("2d");
    if (dstCtx) {
      dstCtx.imageSmoothingEnabled = true;
      dstCtx.drawImage(srcCanvas, 0, 0, finalW, finalH);
      outCanvas = dst;
    }
  }

  const dataUrl = outCanvas.toDataURL("image/png");
  const clampedHotX = Math.max(0, Math.min(finalW - 1, finalHotX));
  const clampedHotY = Math.max(0, Math.min(finalH - 1, finalHotY));

  return {
    id,
    hotx: clampedHotX,
    hoty: clampedHotY,
    width: finalW,
    height: finalH,
    dataUrl,
    cssCursor: `url(${dataUrl}) ${clampedHotX} ${clampedHotY}, auto`,
  };
}

export interface VideoEngineCallbacks {
  onStats?: (stats: DecodedVideoStats) => void;
  onResolution?: (width: number, height: number) => void;
  onFrameDecoded?: () => void;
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
  private pendingFrame: VideoFrame | null = null;
  private renderRafId: number | null = null;
  private wcCodecId = 0;
  private wcCodecString = "";
  private wcPreferSoftware = false;
  private wcConsecutiveErrors = 0;
  private tabHidden = false;
  private waitingForKey = true;
  private lastKeyframeReqAt = -Infinity;

  // MSE state
  private mediaSource: MediaSource | null = null;
  private objectUrl: string | null = null;
  private sourceBuffer: SourceBuffer | null = null;
  private mseCodec: WebmVideoCodec | null = null;
  private mseQueue: Uint8Array[] = [];
  private mseInitAppended = false;
  private mseStartedAt = 0;
  private mseLastTsMs = 0;
  private mseSyncTimer: number | null = null;
  private msePruneTimer: number | null = null;
  private msePrunePending = false;
  private mseUnsupportedReportedCodec: number | null = null;
  private expectedDisplay = 0;
  private expectedWidth = 1920;
  private expectedHeight = 1080;

  // Telemetry
  private activeCodecName = "";
  private currentWidth = 0;
  private currentHeight = 0;
  private framesInWindow = 0;
  private droppedSinceQos = 0;
  private hasEmittedFrame = false;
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
        hardwareAcceleration:
          this.mode === "mse"
            ? "mse"
            : this.wcPreferSoftware
              ? "software"
              : "hardware",
      });
      this.framesInWindow = 0;
    }, 1000);
  }

  takeQosSnapshot(): { backlog: number; dropped: number } {
    const backlog = this.mode === "mse" ? this.mseQueue.length : this.wcDecoder?.decodeQueueSize ?? 0;
    const dropped = this.droppedSinceQos;
    this.droppedSinceQos = 0;
    return { backlog, dropped };
  }

  attachCanvas(canvas: HTMLCanvasElement | null): void {
    this.canvas = canvas;
    this.ctx2d = canvas
      ? canvas.getContext("2d", { alpha: false, desynchronized: true })
      : null;
  }

  attachVideo(video: HTMLVideoElement | null): void {
    if (this.videoEl === video) return;
    if (this.videoEl) {
      this.videoEl.onresize = null;
      this.videoEl.onloadeddata = null;
    }
    this.videoEl = video;
    if (video) {
      if (this.mseCodec && !this.mediaSource) this.requestKeyframeThrottled();
      video.onresize = () => {
        if (this.destroyed || this.videoEl !== video) return;
        if (video.videoWidth > 0 && video.videoHeight > 0) {
          this.updateResolution(video.videoWidth, video.videoHeight);
          this.markFrameDecoded();
        }
      };
      video.onloadeddata = () => {
        if (this.destroyed || this.videoEl !== video) return;
        if (video.videoWidth > 0 && video.videoHeight > 0) {
          this.updateResolution(video.videoWidth, video.videoHeight);
        }
        this.markFrameDecoded();
      };
    }
  }

  setExpectedDisplay(display: number): void {
    if (display >= 0) {
      this.expectedDisplay = display;
    }
  }

  setExpectedDisplaySize(width: number, height: number): void {
    if (width > 0 && height > 0) {
      this.expectedWidth = width;
      this.expectedHeight = height;
    }
  }

  resetForDisplaySwitch(): void {
    // Avoid redundant double-reset freeze when both local switch and peer echo fire back-to-back.
    const alreadyReset =
      this.waitingForKey &&
      (this.mode === "webcodecs" ? this.wcDecoder === null : this.mediaSource === null);
    this.waitingForKey = true;
    this.hasEmittedFrame = false;
    if (alreadyReset) return;

    if (this.mode === "webcodecs") {
      this.closeWebCodecs();
    } else if (this.mode === "mse") {
      this.closeMse();
    }
  }

  setTabHidden(hidden: boolean): void {
    if (this.tabHidden === hidden) return;
    this.tabHidden = hidden;
    if (!hidden) this.notifyTabVisible();
  }

  private notifyTabVisible(): void {
    if (this.destroyed) return;
    if (this.mode === "mse") {
      this.syncMseLiveEdge();
    }
    this.lastKeyframeReqAt = -Infinity;
    this.requestKeyframeThrottled();
  }

  /**
   * Feeds a binary `0x01` VideoFrame packet from RustDeck:
   * `[0x01, codec(u8), key(u8), display(u8), pts(i64le), raw_frame_bytes...]`
   */
  feedVideoPacket(buf: ArrayBuffer): void {
    if (this.destroyed || buf.byteLength <= 12) return;
    if (this.tabHidden) {
      this.waitingForKey = true;
      return;
    }
    const view = new DataView(buf);
    if (view.getUint8(0) !== 0x01) return;

    const codecId = view.getUint8(1);
    const isKey = view.getUint8(2) !== 0;
    const display = view.getUint8(3);
    if (display !== this.expectedDisplay) {
      return;
    }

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

  private markFrameDecoded(): void {
    if (!this.hasEmittedFrame) {
      this.hasEmittedFrame = true;
      this.callbacks.onFrameDecoded?.();
    }
  }

  private requestKeyframeThrottled(): void {
    if (this.destroyed || this.tabHidden) return;
    const now = performance.now();
    if (now - this.lastKeyframeReqAt >= KEYFRAME_REQUEST_COOLDOWN_MS) {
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
  // Track 1: WebCodecs GPU Hardware Decoder (with automatic software fallback)
  // ---------------------------------------------------------------------------

  private resolveWebCodecsString(codecId: number, isKey: boolean, payload: Uint8Array): string | null {
    if (codecId === 2 && isKey) {
      const parsed = parseH264CodecFromAnnexB(payload);
      if (parsed) return parsed;
    }
    return WEBCODECS_CONFIG_STRING[codecId] ?? null;
  }

  private renderPendingFrame = () => {
    this.renderRafId = null;
    const frame = this.pendingFrame!;
    this.pendingFrame = null;
    try {
      const w = frame.displayWidth || frame.codedWidth;
      const h = frame.displayHeight || frame.codedHeight;
      if (!this.canvas || !this.ctx2d || !w || !h) return;
      if (this.canvas.width !== w || this.canvas.height !== h) {
        this.canvas.width = w;
        this.canvas.height = h;
      }
      this.ctx2d.drawImage(frame, 0, 0, w, h);
      this.updateResolution(w, h);
    } finally {
      frame.close();
    }
  };

  private ensureWebCodecs(codecId: number, isKey: boolean, payload: Uint8Array): boolean {
    const codecString = this.resolveWebCodecsString(codecId, isKey, payload);
    if (!codecString) return false;

    if (
      this.wcDecoder &&
      this.wcCodecId === codecId &&
      this.wcCodecString === codecString &&
      this.wcDecoder.state === "configured"
    ) {
      return true;
    }

    // Do not reconfigure mid-GOP on a delta frame unless no decoder exists yet
    if (this.wcDecoder && this.wcCodecId === codecId && !isKey && this.wcDecoder.state === "configured") {
      return true;
    }

    this.closeWebCodecs();
    this.waitingForKey = true;

    try {
      const createdDecoder = new VideoDecoder({
        output: (frame: VideoFrame) => {
          if (this.destroyed || this.wcDecoder !== createdDecoder) {
            frame.close();
            return;
          }
          this.pendingFrame?.close();
          this.pendingFrame = frame;
          this.framesInWindow += 1;
          this.wcConsecutiveErrors = 0;
          if (this.renderRafId === null) {
            this.renderRafId = window.requestAnimationFrame(this.renderPendingFrame);
          }
          this.markFrameDecoded();
        },
        error: () => {
          if (this.destroyed || this.wcDecoder !== createdDecoder) return;
          this.wcConsecutiveErrors += 1;
          if (!this.wcPreferSoftware && this.wcConsecutiveErrors >= 2) {
            this.wcPreferSoftware = true;
          }
          this.waitingForKey = true;
          this.closeWebCodecs();
          if (this.wcConsecutiveErrors <= MAX_CONSECUTIVE_WC_ERRORS) {
            this.requestKeyframeThrottled();
          } else {
            this.callbacks.onError?.("Video decoder encountered repeated errors");
          }
        },
      });
      createdDecoder.configure({
        codec: codecString,
        optimizeForLatency: true,
        hardwareAcceleration: this.wcPreferSoftware ? "prefer-software" : "no-preference",
      });
      this.wcDecoder = createdDecoder;
      this.wcCodecId = codecId;
      this.wcCodecString = codecString;
      return true;
    } catch (err) {
      if (!this.wcPreferSoftware) {
        this.wcPreferSoftware = true;
        return this.ensureWebCodecs(codecId, isKey, payload);
      }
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
    if (!this.ensureWebCodecs(codecId, isKey, payload) || !this.wcDecoder) return;

    // Backpressure protection: if GPU decode queue falls behind, wait cleanly for next keyframe
    if (this.wcDecoder.decodeQueueSize > 10 && !isKey) {
      this.droppedSinceQos++;
      this.waitingForKey = true;
    }
    if (this.waitingForKey && !isKey) {
      this.requestKeyframeThrottled();
      return;
    }
    this.waitingForKey = false;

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
    if (this.renderRafId !== null) {
      window.cancelAnimationFrame(this.renderRafId);
      this.renderRafId = null;
    }
    this.pendingFrame?.close();
    this.pendingFrame = null;
    if (this.wcDecoder) {
      const prev = this.wcDecoder;
      this.wcDecoder = null;
      this.wcCodecId = 0;
      this.wcCodecString = "";
      if (prev.state !== "closed") prev.close();
    }
  }

  // ---------------------------------------------------------------------------
  // Track 2: Plain HTTP Live WebM MediaSource Extensions (still GPU decoded)
  // ---------------------------------------------------------------------------

  private initMse(codec: WebmVideoCodec): boolean {
    this.closeMse();
    const MS = getMediaSourceCtor();
    const video = this.videoEl;
    this.waitingForKey = true;
    this.mseCodec = codec;
    if (!MS || !video) return false;

    this.mseStartedAt = performance.now();
    this.mseLastTsMs = 0;
    this.mseInitAppended = false;

    const ms = new MS();
    this.mediaSource = ms;
    const url = URL.createObjectURL(ms);
    this.objectUrl = url;

    // Safari 17+ ManagedMediaSource requires disableRemotePlayback BEFORE assigning src
    (video as HTMLVideoElement & { disableRemotePlayback?: boolean }).disableRemotePlayback = true;
    video.muted = true;
    video.playsInline = true;
    video.autoplay = true;
    video.src = url;

    ms.addEventListener("sourceopen", () => {
      if (this.destroyed || this.mediaSource !== ms) return;
      try {
        const mime =
          codec === "vp9" ? 'video/webm; codecs="vp9"' : 'video/webm; codecs="vp8"';
        const sb = ms.addSourceBuffer(mime);
        sb.mode = "segments";
        this.sourceBuffer = sb;
        sb.addEventListener("updateend", () => {
          if (this.destroyed || this.sourceBuffer !== sb) return;
          this.flushMseQueue();
          this.syncMseLiveEdge();
        });
        sb.addEventListener("error", () => {
          if (this.destroyed || this.sourceBuffer !== sb) return;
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
    }, 120);

    // Periodic pruning keeps RAM bounded even on long sessions with infrequent keyframes
    this.msePruneTimer = window.setInterval(() => {
      if (!this.destroyed) {
        this.msePrunePending = true;
        this.flushMseQueue();
      }
    }, MSE_PERIODIC_PRUNE_MS);
    return true;
  }

  private decodeMse(codecId: number, isKey: boolean, payload: Uint8Array): void {
    const codec: WebmVideoCodec | null =
      codecId === 1 ? "vp9" : codecId === 3 ? "vp8" : null;
    if (!codec) {
      if (this.mseUnsupportedReportedCodec !== codecId) {
        this.mseUnsupportedReportedCodec = codecId;
        const name = CODEC_ID_TO_NAME[codecId] ?? `codec-${codecId}`;
        this.callbacks.onError?.(`MSE_UNSUPPORTED_CODEC:${name}`);
      }
      return;
    }

    if (!this.mediaSource || this.mseCodec !== codec) {
      if (!this.initMse(codec)) return;
    }

    // Drop backlog on keyframe arrival while preserving an un-appended WebM init segment at index 0
    if (isKey && this.mseQueue.length > 6) {
      const keep = !this.mseInitAppended && this.sourceBuffer !== null ? 1 : 0;
      this.droppedSinceQos += this.mseQueue.length - keep;
      this.mseQueue.length = keep;
    } else if (this.mseQueue.length > 24 && !isKey) {
      this.droppedSinceQos++;
      this.waitingForKey = true;
    }
    if (this.waitingForKey && !isKey) {
      this.requestKeyframeThrottled();
      return;
    }
    this.waitingForKey = false;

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

  private tryPruneMseBuffer(sb: SourceBuffer, keepTailSecs: number): boolean {
    if (!this.videoEl || sb.buffered.length === 0) return false;
    const start = sb.buffered.start(0);
    const safeCut = this.videoEl.currentTime - keepTailSecs;
    if (safeCut > start + 0.5) {
      try {
        sb.remove(start, safeCut);
        return true;
      } catch {
        return false;
      }
    }
    return false;
  }

  private flushMseQueue(): void {
    const sb = this.sourceBuffer;
    const ms = this.mediaSource;
    if (!sb || !ms || ms.readyState !== "open" || sb.updating) return;

    if (this.mseQueue.length === 0) {
      if (this.msePrunePending) {
        this.msePrunePending = false;
        this.tryPruneMseBuffer(sb, 2.0);
      }
      return;
    }

    // Keep the original segments (including init) queued until the whole batch is accepted.
    const merged = coalesceUint8Arrays(this.mseQueue);
    try {
      sb.appendBuffer(merged);
      this.mseQueue.length = 0;
      this.mseInitAppended = true;
    } catch (err) {
      const isQuota = err instanceof DOMException && err.name === "QuotaExceededError";
      if (isQuota) {
        if (this.tryPruneMseBuffer(sb, 0.5)) return;
        this.droppedSinceQos += this.mseQueue.length - (this.mseInitAppended ? 0 : 1);
      }
      // Re-init cleanly if SourceBuffer entered an unrecoverable state
      const codec = this.mseCodec;
      this.waitingForKey = true;
      if (codec) {
        this.initMse(codec);
      }
      this.requestKeyframeThrottled();
    }
  }

  private syncMseLiveEdge(): void {
    const video = this.videoEl;
    if (!video || video.buffered.length === 0) return;
    const lastRangeIdx = video.buffered.length - 1;
    const rangeStart = video.buffered.start(lastRangeIdx);
    const liveEdge = video.buffered.end(lastRangeIdx);
    const lag = liveEdge - video.currentTime;
    if (lag > 0.10 || video.currentTime < rangeStart) {
      try {
        // Never seek before the start of the latest contiguous buffered range (prevents static-screen gap stalls)
        video.currentTime = Math.max(rangeStart, liveEdge - 0.02);
      } catch {
        // Ignore seek errors while loading
      }
    }
    if (video.paused && video.readyState >= 2) {
      void video.play().catch(() => {});
    }
    if (video.readyState >= 2 && video.videoWidth > 0) {
      this.markFrameDecoded();
    }
  }

  private closeMse(): void {
    if (this.mseSyncTimer !== null) {
      window.clearInterval(this.mseSyncTimer);
      this.mseSyncTimer = null;
    }
    if (this.msePruneTimer !== null) {
      window.clearInterval(this.msePruneTimer);
      this.msePruneTimer = null;
    }
    this.mseQueue = [];
    this.mseInitAppended = false;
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
    if (this.videoEl) {
      this.videoEl.onresize = null;
      this.videoEl.onloadeddata = null;
    }
    this.closeWebCodecs();
    this.closeMse();
    this.canvas = null;
    this.ctx2d = null;
    this.videoEl = null;
  }
}
