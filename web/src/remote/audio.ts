/**
 * Clean-room WebCodecs Opus + WebAudio PCM remote audio player.
 *
 * Designed for interactive remote desktop sessions:
 * - Zero transcoding on the server: receives raw Opus packets in binary `0x03` WS frames.
 * - Starts only on explicit user interaction (HUD audio toggle) so browser autoplay policies
 *   never block playback.
 * - Uses a tight 40ms–180ms jitter playout window and drops frames if WebCodecs backs up so
 *   audio never drifts seconds behind video.
 */

type AudioContextCtor = typeof AudioContext;

function getAudioContextCtor(): AudioContextCtor | null {
  if (typeof window === "undefined") return null;
  const w = window as unknown as {
    AudioContext?: AudioContextCtor;
    webkitAudioContext?: AudioContextCtor;
  };
  return w.AudioContext ?? w.webkitAudioContext ?? null;
}

export function isWebCodecsAudioSupported(): boolean {
  return (
    typeof window !== "undefined" &&
    window.isSecureContext &&
    typeof AudioDecoder === "function" &&
    typeof EncodedAudioChunk === "function" &&
    getAudioContextCtor() !== null
  );
}

const TARGET_LEAD_SEC = 0.04;
const MAX_LEAD_SEC = 0.18;
const MAX_DECODE_QUEUE = 8;

export function scheduleAudioStart(now: number, nextPlayTime: number): number | null {
  if (nextPlayTime - now > MAX_LEAD_SEC) return null;
  return nextPlayTime < now ? now + TARGET_LEAD_SEC : nextPlayTime;
}

export class RemoteAudioPlayer {
  private ctx: AudioContext | null = null;
  private gain: GainNode | null = null;
  private decoder: AudioDecoder | null = null;
  private reconfigTimer: number | null = null;
  private activeSources = new Set<AudioBufferSourceNode>();
  private active = false;
  private sampleRate = 48_000;
  private channels = 2;
  private nextPlayTime = 0;
  private timestampUs = 0;
  private readonly onError?: (msg: string) => void;

  constructor(onError?: (msg: string) => void) {
    this.onError = onError;
  }

  public isActive(): boolean {
    return this.active;
  }

  public async start(sampleRate?: number, channels?: number): Promise<boolean> {
    if (!isWebCodecsAudioSupported()) {
      return false;
    }
    if (sampleRate && sampleRate >= 8000 && sampleRate <= 96_000) {
      this.sampleRate = sampleRate;
    }
    if (channels && channels >= 1 && channels <= 2) {
      this.channels = channels;
    }

    const Ctor = getAudioContextCtor();
    if (!Ctor) return false;

    try {
      if (!this.ctx || this.ctx.state === "closed") {
        this.ctx = new Ctor({
          sampleRate: this.sampleRate,
          latencyHint: "interactive",
        });
        this.gain = this.ctx.createGain();
        this.gain.gain.value = 1.0;
        this.gain.connect(this.ctx.destination);
      }
      if (this.ctx.state === "suspended") {
        await this.ctx.resume();
      }
    } catch (err) {
      this.onError?.(err instanceof Error ? err.message : "Failed to initialize audio playback");
      this.stop();
      return false;
    }

    this.active = true;
    this.nextPlayTime = 0;
    this.timestampUs = 0;
    this.reconfigureDecoder();
    return this.decoder !== null;
  }

  public configureFormat(sampleRate: number, channels: number): void {
    const validRate = sampleRate >= 8000 && sampleRate <= 96_000 ? sampleRate : 48_000;
    const validCh = channels === 1 ? 1 : 2;
    const changed = validRate !== this.sampleRate || validCh !== this.channels;
    this.sampleRate = validRate;
    this.channels = validCh;
    if (this.active && changed) {
      this.reconfigureDecoder();
    }
  }

  public feedOpusPacket(buffer: ArrayBuffer): void {
    if (!this.active || !this.decoder || this.decoder.state !== "configured") {
      return;
    }
    if (buffer.byteLength <= 1) return;
    if (this.decoder.decodeQueueSize > MAX_DECODE_QUEUE) {
      // Drop frame under backpressure to keep interactive audio latency tight
      return;
    }

    const payload = new Uint8Array(buffer, 1);
    try {
      const chunk = new EncodedAudioChunk({
        type: "key",
        timestamp: this.timestampUs,
        data: payload,
      });
      this.timestampUs += 20_000;
      this.decoder.decode(chunk);
    } catch {
      // Ignore transient malformed Opus frame
    }
  }

  private cancelRecovery(): void {
    if (this.reconfigTimer === null) return;
    window.clearTimeout(this.reconfigTimer);
    this.reconfigTimer = null;
  }

  public stop(): void {
    this.cancelRecovery();
    this.active = false;
    this.nextPlayTime = 0;
    for (const source of this.activeSources) {
      try {
        source.stop();
      } catch (err) {
        if (!(err instanceof DOMException && err.name === "InvalidStateError")) throw err;
      }
      source.disconnect();
    }
    this.activeSources.clear();
    if (this.decoder) {
      try {
        if (this.decoder.state !== "closed") {
          this.decoder.close();
        }
      } catch {
        // Ignore
      }
      this.decoder = null;
    }
    if (this.ctx && this.ctx.state === "running") {
      void this.ctx.suspend().catch(() => {});
    }
  }

  public destroy(): void {
    this.stop();
    if (this.ctx) {
      try {
        void this.ctx.close();
      } catch {
        // Ignore
      }
      this.ctx = null;
      this.gain = null;
    }
  }

  private reconfigureDecoder(): void {
    this.cancelRecovery();
    if (this.decoder) {
      try {
        if (this.decoder.state !== "closed") {
          this.decoder.close();
        }
      } catch {
        // Ignore
      }
      this.decoder = null;
    }
    if (!this.active) return;

    try {
      const decoder = new AudioDecoder({
        output: (data) => this.handleDecodedAudio(data),
        error: () => {
          // Recover silently on next key Opus packet if decoder encounters a corrupt frame
          if (this.active && this.decoder === decoder && this.reconfigTimer === null) {
            this.reconfigTimer = window.setTimeout(() => this.reconfigureDecoder(), 120);
          }
        },
      });
      decoder.configure({
        codec: "opus",
        sampleRate: this.sampleRate,
        numberOfChannels: this.channels,
      });
      this.decoder = decoder;
    } catch (err) {
      this.decoder = null;
      this.onError?.(err instanceof Error ? err.message : "Opus audio decoder is unavailable");
    }
  }

  private handleDecodedAudio(data: AudioData): void {
    try {
      if (!this.active || !this.ctx || !this.gain || this.ctx.state !== "running") {
        return;
      }
      const now = this.ctx.currentTime;
      const start = scheduleAudioStart(now, this.nextPlayTime);
      if (start === null) return;
      const frames = data.numberOfFrames;
      const chCount = Math.min(Math.max(data.numberOfChannels, 1), 2);
      if (frames <= 0) return;

      const audioBuf = this.ctx.createBuffer(chCount, frames, data.sampleRate);
      const format = data.format;

      if (format === "f32-planar") {
        for (let ch = 0; ch < chCount; ch++) {
          const dest = audioBuf.getChannelData(ch);
          data.copyTo(dest, { planeIndex: ch, format: "f32-planar" });
        }
      } else if (format === "f32") {
        const interleaved = new Float32Array(frames * chCount);
        data.copyTo(interleaved, { planeIndex: 0, format: "f32" });
        deinterleaveFloat(interleaved, audioBuf, chCount, frames);
      } else {
        // Fallback: copy as interleaved f32 (supported by Chromium/WebKit WebCodecs)
        const interleaved = new Float32Array(frames * chCount);
        data.copyTo(interleaved, { planeIndex: 0, format: "f32" });
        deinterleaveFloat(interleaved, audioBuf, chCount, frames);
      }

      const source = this.ctx.createBufferSource();
      source.buffer = audioBuf;
      source.connect(this.gain);
      source.start(start);
      this.activeSources.add(source);
      source.onended = () => this.activeSources.delete(source);
      this.nextPlayTime = start + audioBuf.duration;
    } catch (err) {
      this.onError?.(err instanceof Error ? err.message : "Audio playback failed");
    } finally {
      data.close();
    }
  }
}

function deinterleaveFloat(
  src: Float32Array,
  dest: AudioBuffer,
  channels: number,
  frames: number,
): void {
  for (let ch = 0; ch < channels; ch++) {
    const out = dest.getChannelData(ch);
    for (let i = 0; i < frames; i++) {
      out[i] = src[i * channels + ch];
    }
  }
}
