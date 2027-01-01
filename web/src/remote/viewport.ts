import type { RemoteDisplayInfo } from "../api/remote";

export interface Size { width: number; height: number }
export interface Point { x: number; y: number }
export type CoordSpace = Size & Point;
export type StageRect = Size & { left: number; top: number };
export interface Viewport { scale: number; panX: number; panY: number }

export const initialViewport: Viewport = { scale: 1, panX: 0, panY: 0 };
export const clamp = (n: number, min: number, max: number) => Math.min(max, Math.max(min, n));

export function resolveRemoteCoordSpace(
  display: RemoteDisplayInfo | undefined, video: Size, platform: string,
): CoordSpace {
  const origin = { x: display?.x ?? 0, y: display?.y ?? 0 };
  if (!display || display.width <= 0 || display.height <= 0) return { ...origin, ...video };
  // RustDesk reports Linux display dimensions in physical pixels but accepts logical input.
  const scale = platform.toLowerCase() === "linux" && display.scale > 0 ? display.scale : 1;
  return {
    ...origin,
    width: Math.round(display.width / scale),
    height: Math.round(display.height / scale),
  };
}

export function stageSize(container: Size, video: Size, mode: "fit" | "actual", dpr: number): Size {
  if (!video.width || !video.height) return container;
  const ratio = mode === "actual" ? 1 / dpr
    : Math.min(container.width / video.width, container.height / video.height);
  return { width: video.width * ratio, height: video.height * ratio };
}

export function containedVideoRect(rect: StageRect, width: number, height: number): StageRect {
  const size = stageSize(rect, { width, height }, "fit", 1);
  return {
    ...size,
    left: rect.left + (rect.width - size.width) / 2,
    top: rect.top + (rect.height - size.height) / 2,
  };
}

// Pan is the displacement of the stage center from the viewport center.
export function clampViewport(view: Viewport, container: Size, stage: Size): Viewport {
  const scale = clamp(view.scale, 1, 4);
  const x = Math.max(0, (stage.width * scale - container.width) / 2);
  const y = Math.max(0, (stage.height * scale - container.height) / 2);
  return {
    scale,
    panX: x ? clamp(view.panX, -x, x) : 0,
    panY: y ? clamp(view.panY, -y, y) : 0,
  };
}

export function stageOrigin(view: Viewport, container: Size, stage: Size): Point {
  return {
    x: (container.width - stage.width * view.scale) / 2 + view.panX,
    y: (container.height - stage.height * view.scale) / 2 + view.panY,
  };
}

export function transformViewport(
  view: Viewport, container: Size, stage: Size, from: Point, to: Point, factor: number,
): Viewport {
  const scale = clamp(view.scale * factor, 1, 4);
  const ratio = scale / view.scale;
  const cx = container.width / 2;
  const cy = container.height / 2;
  return clampViewport({
    scale,
    panX: to.x - cx - (from.x - cx - view.panX) * ratio,
    panY: to.y - cy - (from.y - cy - view.panY) * ratio,
  }, container, stage);
}

export function followCursor(view: Viewport, container: Size, stage: Size, cursor: Point): Viewport {
  const origin = stageOrigin(view, container, stage);
  const x = origin.x + cursor.x * view.scale;
  const y = origin.y + cursor.y * view.scale;
  return clampViewport({
    ...view,
    panX: view.panX + clamp(x, container.width * 0.14, container.width * 0.86) - x,
    panY: view.panY + clamp(y, container.height * 0.14, container.height * 0.86) - y,
  }, container, stage);
}

// Project from inclusive remote pixel bounds into the live (transformed) stage.
export function remoteToStagePx(point: Point, stage: Size, space: CoordSpace): Point {
  return {
    x: stage.width * clamp((point.x - space.x) / Math.max(1, space.width - 1), 0, 1),
    y: stage.height * clamp((point.y - space.y) / Math.max(1, space.height - 1), 0, 1),
  };
}

export function mapClientPointToRemote(
  clientX: number, clientY: number, rect: StageRect, videoWidth: number, videoHeight: number,
  display?: RemoteDisplayInfo, platform = "",
): Point | null {
  const space = resolveRemoteCoordSpace(display, { width: videoWidth, height: videoHeight }, platform);
  if (space.width <= 0 || space.height <= 0 || rect.width <= 0 || rect.height <= 0) return null;
  return {
    x: space.x + Math.round(clamp((clientX - rect.left) / rect.width, 0, 1) * (space.width - 1)),
    y: space.y + Math.round(clamp((clientY - rect.top) / rect.height, 0, 1) * (space.height - 1)),
  };
}
