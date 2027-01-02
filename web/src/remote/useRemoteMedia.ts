import { useCallback, useEffect, useMemo, useRef, useState, type RefObject } from "react";
import type { RemoteServerEvent } from "../api/remote";
import type { RemoteSessionStage } from "../components/remote/RemoteHud";
import { useToast } from "../components/ToastProvider";
import { useI18n } from "../i18n";
import { readStorage, writeStorage } from "../utils/storage";
import { isWebCodecsAudioSupported, RemoteAudioPlayer } from "./audio";
import {
  applyCodecPreference,
  isCodecPreference,
  probeBrowserDecoder,
  RemoteVideoEngine,
  type CodecPreference,
  type DecodedVideoStats,
  type DecoderMode,
  type DecoderProbeResult,
} from "./decoder";

const CODEC_STORAGE_KEY = "rustdeck_remote_codec";

interface MediaOptions {
  stage: RemoteSessionStage;
  stageRef: RefObject<RemoteSessionStage>;
  currentDisplay: number;
  sendWsJson: (payload: unknown) => void;
}

export function useRemoteMedia({ stage, stageRef, currentDisplay, sendWsJson }: MediaOptions) {
  const { t } = useI18n();
  const { showToast } = useToast();
  const tRef = useRef(t);
  tRef.current = t;
  const currentDisplayRef = useRef(currentDisplay);
  currentDisplayRef.current = currentDisplay;

  const engineRef = useRef<RemoteVideoEngine | null>(null);
  const audioPlayerRef = useRef<RemoteAudioPlayer | null>(null);
  const audioPendingRef = useRef(false);
  const audioFormatRef = useRef<{ sampleRate: number; channels: number }>({
    sampleRate: 48_000,
    channels: 2,
  });
  const videoCanvasRef = useRef<HTMLCanvasElement | null>(null);
  const videoElementRef = useRef<HTMLVideoElement | null>(null);
  const audioSupported = useMemo(() => isWebCodecsAudioSupported(), []);
  const [audioEnabled, setAudioEnabled] = useState(false);
  const [probeInfo, setProbeInfo] = useState<DecoderProbeResult | null>(null);
  const decoderMode = probeInfo?.mode ?? "webcodecs";
  const [codecPreference, setCodecPreference] = useState<CodecPreference>(() => {
    const stored = readStorage<unknown>(CODEC_STORAGE_KEY, "auto");
    return isCodecPreference(stored) ? stored : "auto";
  });
  const [videoSize, setVideoSize] = useState({ width: 0, height: 0 });
  const [hasVideoFrame, setHasVideoFrame] = useState(false);
  const [waitingFrameSlow, setWaitingFrameSlow] = useState(false);
  const [stats, setStats] = useState<DecodedVideoStats>({
    fps: 0,
    codec: "",
    width: 0,
    height: 0,
    mode: "webcodecs",
    hardwareAcceleration: "hardware",
  });

  const probeDecoder = useCallback(async (signal: AbortSignal) => {
    setHasVideoFrame(false);
    setWaitingFrameSlow(false);
    setVideoSize({ width: 0, height: 0 });
    const probe = await probeBrowserDecoder();
    if (!signal.aborted) setProbeInfo(probe);
    return probe;
  }, []);

  const startDecoder = useCallback((mode: DecoderMode, signal: AbortSignal) => {
    const engine = new RemoteVideoEngine(mode, {
      onStats: (stats) => {
        if (!signal.aborted) setStats(stats);
      },
      onResolution: (width, height) => {
        if (!signal.aborted) setVideoSize({ width, height });
      },
      onFrameDecoded: () => {
        if (signal.aborted) return;
        setHasVideoFrame(true);
        setWaitingFrameSlow(false);
      },
      onRequestKeyframe: () => {
        if (signal.aborted || stageRef.current !== "ready") return;
        sendWsJson({ type: "refresh_video", display: currentDisplayRef.current });
      },
      onError: (msg) => {
        if (signal.aborted) return;
        if (msg.startsWith("MSE_UNSUPPORTED_CODEC:")) {
          const codec = msg.slice("MSE_UNSUPPORTED_CODEC:".length);
          showToast(tRef.current("remote.error.mseUnsupportedCodec", { codec }), "error");
        } else {
          showToast(msg, "error");
        }
      },
    });
    engine.attachCanvas(mode === "webcodecs" ? videoCanvasRef.current : null);
    engine.attachVideo(mode === "mse" ? videoElementRef.current : null);
    engine.setTabHidden(document.visibilityState === "hidden");
    engineRef.current = engine;
  }, [sendWsJson, showToast, stageRef]);

  const disconnect = useCallback(() => {
    setAudioEnabled(false);
    audioPlayerRef.current?.destroy();
    audioPlayerRef.current = null;
    engineRef.current?.destroy();
    engineRef.current = null;
  }, []);

  // Attach canvas/video ref whenever decoderMode or stage changes
  useEffect(() => {
    const engine = engineRef.current;
    if (!engine) return;
    engine.attachCanvas(decoderMode === "webcodecs" ? videoCanvasRef.current : null);
    engine.attachVideo(decoderMode === "mse" ? videoElementRef.current : null);
  }, [decoderMode, stage]);

  // Skip decoding while hidden and resync on return.
  useEffect(() => {
    const onVisChange = () => {
      engineRef.current?.setTabHidden(document.visibilityState === "hidden");
    };
    document.addEventListener("visibilitychange", onVisChange);
    return () => document.removeEventListener("visibilitychange", onVisChange);
  }, []);

  useEffect(() => {
    if (stage !== "ready") return;
    let congested = false;
    const reportQoS = () => {
      const snapshot = engineRef.current?.takeQosSnapshot();
      if (!snapshot) return;
      const { backlog, dropped } = snapshot;
      if (backlog >= 4 || dropped > 0) {
        congested = true;
      } else if (congested && backlog === 0) {
        congested = false;
      } else {
        return;
      }
      sendWsJson({ type: "client_qos", backlog, dropped });
    };
    const timer = window.setInterval(reportQoS, 1000);
    return () => window.clearInterval(timer);
  }, [stage, sendWsJson]);

  // Stall recovery watchdog: if ready without a decoded frame (initial or after display switch),
  // proactively ask peer for a fresh keyframe at 2.5s and 6s, and surface manual refresh at 3.5s.
  useEffect(() => {
    if (stage !== "ready" || hasVideoFrame) {
      setWaitingFrameSlow(false);
      return;
    }
    const requestFrame = () => {
      if (document.visibilityState === "hidden") return;
      sendWsJson({ type: "refresh_video", display: currentDisplayRef.current });
    };
    const t1 = window.setTimeout(requestFrame, 2500);
    const tSlow = window.setTimeout(() => {
      setWaitingFrameSlow(true);
    }, 3500);
    const t2 = window.setTimeout(requestFrame, 6000);
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(tSlow);
      window.clearTimeout(t2);
    };
  }, [stage, hasVideoFrame, currentDisplay, sendWsJson]);

  function setDisplay(index: number, size?: { width: number; height: number }) {
    const engine = engineRef.current;
    engine?.setExpectedDisplay(index);
    if (size && size.width > 0 && size.height > 0) {
      engine?.setExpectedDisplaySize(size.width, size.height);
      setVideoSize({ width: size.width, height: size.height });
    }
  }

  function resetForDisplaySwitch() {
    setHasVideoFrame(false);
    setWaitingFrameSlow(false);
    engineRef.current?.resetForDisplaySwitch();
  }

  function refreshVideo() {
    setWaitingFrameSlow(false);
    sendWsJson({ type: "refresh_video", display: currentDisplay });
  }

  const handleCodecPreferenceChange = (nextPref: CodecPreference) => {
    setCodecPreference(nextPref);
    writeStorage(CODEC_STORAGE_KEY, nextPref);
    if (stage === "ready" && probeInfo) {
      sendWsJson({ type: "set_codec", decoding: applyCodecPreference(probeInfo, nextPref) });
    }
  };

  function handleAudioFormat(msg: Extract<RemoteServerEvent, { type: "audio_format" }>) {
    audioFormatRef.current = {
      sampleRate: msg.sample_rate || 48_000,
      channels: msg.channels || 2,
    };
    audioPlayerRef.current?.configureFormat(msg.sample_rate, msg.channels);
  }

  const handleToggleAudio = async () => {
    if (!audioSupported || audioPendingRef.current) return;
    if (audioEnabled) {
      audioPlayerRef.current?.stop();
      setAudioEnabled(false);
      sendWsJson({ type: "set_audio", enabled: false });
      return;
    }
    if (!audioPlayerRef.current) {
      audioPlayerRef.current = new RemoteAudioPlayer((err) => {
        showToast(err, "error");
      });
    }
    const { sampleRate, channels } = audioFormatRef.current;
    const player = audioPlayerRef.current;
    audioPendingRef.current = true;
    let started: boolean;
    try {
      started = await player.start(sampleRate, channels);
    } finally {
      audioPendingRef.current = false;
    }
    if (player !== audioPlayerRef.current) {
      player.destroy();
      return;
    }
    if (!started) {
      setAudioEnabled(false);
      return;
    }
    setAudioEnabled(true);
    sendWsJson({ type: "set_audio", enabled: true });
  };

  return {
    probeDecoder,
    startDecoder,
    disconnect,
    decoding: (probe: DecoderProbeResult) => applyCodecPreference(probe, codecPreference),
    handleVideoPacket: (data: ArrayBuffer) => engineRef.current?.feedVideoPacket(data),
    handleAudioPacket: (data: ArrayBuffer) => audioPlayerRef.current?.feedOpusPacket(data),
    handleAudioFormat,
    setDisplay,
    resetForDisplaySwitch,
    refreshVideo,
    changeCodecPreference: handleCodecPreferenceChange,
    hasVideoFrame,
    waitingFrameSlow,
    surface: { videoCanvasRef, videoElementRef, decoderMode, videoSize },
    secureContext: probeInfo?.secureContext ?? window.isSecureContext,
    hud: {
      decoderMode,
      probeInfo,
      stats,
      codecPreference,
      audioSupported,
      audioEnabled,
      onToggleAudio: handleToggleAudio,
    },
  };
}
