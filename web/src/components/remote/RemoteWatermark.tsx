import { useEffect, useMemo, useRef, useState } from "react";

interface RemoteWatermarkProps {
  text: string | null | undefined;
}

function formatMinuteStamp(tsMs: number): string {
  const d = new Date(tsMs);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function renderWatermarkTile(primaryText: string, timestamp: string): string {
  if (typeof document === "undefined") return "";
  const canvas = document.createElement("canvas");
  const width = 380;
  const height = 220;
  canvas.width = width;
  canvas.height = height;
  const ctx = canvas.getContext("2d");
  if (!ctx) return "";

  ctx.clearRect(0, 0, width, height);
  ctx.translate(width / 2, height / 2);
  ctx.rotate((-24 * Math.PI) / 180);
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";

  // Subtle dark shadow + crisp light fill so the watermark remains legible on both white and black desktops
  ctx.font = "600 13px ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";
  ctx.fillStyle = "rgba(0, 0, 0, 0.24)";
  ctx.fillText(primaryText, 1, -7);
  ctx.fillStyle = "rgba(255, 255, 255, 0.19)";
  ctx.fillText(primaryText, 0, -8);

  ctx.font = "500 11px ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace";
  ctx.fillStyle = "rgba(0, 0, 0, 0.20)";
  ctx.fillText(timestamp, 1, 13);
  ctx.fillStyle = "rgba(255, 255, 255, 0.15)";
  ctx.fillText(timestamp, 0, 12);

  try {
    return canvas.toDataURL("image/png");
  } catch {
    return "";
  }
}

/**
 * Tiled diagonal session watermark overlay for Web Remote Control.
 * Uses a canvas-rendered background pattern + MutationObserver integrity guard
 * so the overlay stays non-intrusive (pointer-events-none) and tamper-resistant.
 */
export function RemoteWatermark({ text }: RemoteWatermarkProps) {
  const cleanText = (text ?? "").trim();
  const [stamp, setStamp] = useState(() => formatMinuteStamp(Date.now()));
  const hostRef = useRef<HTMLDivElement | null>(null);
  const layerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!cleanText) return;
    setStamp(formatMinuteStamp(Date.now()));
    const id = window.setInterval(() => {
      setStamp(formatMinuteStamp(Date.now()));
    }, 60_000);
    return () => window.clearInterval(id);
  }, [cleanText]);

  const tileUrl = useMemo(() => {
    if (!cleanText) return "";
    return renderWatermarkTile(cleanText, stamp);
  }, [cleanText, stamp]);

  // Basic anti-tamper guard: restore overlay style/presence if altered via DevTools
  useEffect(() => {
    if (!cleanText || !tileUrl) return;
    const host = hostRef.current;
    const layer = layerRef.current;
    if (!host || !layer) return;

    const className = layer.className;
    const styles = {
      position: "fixed", inset: "0px", "pointer-events": "none", "user-select": "none",
      "z-index": "20", opacity: "1", display: "block", visibility: "visible",
      "background-image": `url("${tileUrl}")`, "background-repeat": "repeat",
      "background-size": "380px 220px",
    };
    const enforceStyles = () => {
      if (layer.hidden) layer.removeAttribute("hidden");
      if (layer.className !== className) layer.className = className;
      for (const [property, value] of Object.entries(styles)) {
        if (layer.style.getPropertyValue(property) !== value) layer.style.setProperty(property, value);
      }
    };

    enforceStyles();

    const observer = new MutationObserver(() => {
      if (!host.contains(layer)) {
        host.appendChild(layer);
      }
      enforceStyles();
      observer.takeRecords();
    });
    observer.observe(host, { childList: true });
    observer.observe(layer, { attributes: true, attributeFilter: ["style", "class", "hidden"] });

    return () => observer.disconnect();
  }, [cleanText, tileUrl]);

  if (!cleanText || !tileUrl) {
    return null;
  }

  return (
    <div
      ref={hostRef}
      aria-hidden="true"
      className="pointer-events-none fixed inset-0 z-20 overflow-hidden select-none"
    >
      <div
        ref={layerRef}
        className="pointer-events-none fixed inset-0 select-none"
        style={{
          backgroundImage: `url("${tileUrl}")`,
          backgroundRepeat: "repeat",
          backgroundSize: "380px 220px",
        }}
      />
    </div>
  );
}
