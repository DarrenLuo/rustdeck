import type { RemoteDisplayInfo } from "../api/remote";
import {
  buildMouseButtonCmd,
  buildMouseMoveCmd,
  buildMouseWheelCmd,
  type MouseCmdPayload,
  type WheelAccumulator,
} from "./input";

interface TrackedTouch {
  x: number;
  y: number;
  startX: number;
  startY: number;
}

const TAP_MAX_DURATION_MS = 260;
const TAP_MAX_DIST_PX = 12;
const LONG_PRESS_DRAG_MS = 420;
const PINCH_DIST_THRESHOLD_PX = 14;

/**
 * Relative laptop-style Touchpad gesture state machine for mobile & tablet touch screens.
 *
 * Supported gestures:
 * - 1-finger drag: resolution-aware relative cursor movement with velocity acceleration
 * - 1-finger tap: left click at current virtual cursor position
 * - 1-finger long-press (>420ms) & drag: left-button drag lock (releases on lift)
 * - 2-finger tap: right click at current virtual cursor position
 * - 2-finger parallel drag: smooth vertical & horizontal scroll wheel
 * - 2-finger pinch/spread: optional viewport zoom callback
 */
export class TouchpadController {
  private pointers = new Map<number, TrackedTouch>();
  private cursorX = 0;
  private cursorY = 0;
  private initialized = false;
  private gestureStartMs = 0;
  private maxPointerCount = 0;
  private maxTravelPx = 0;
  private dragLocked = false;
  private longPressTimer: number | null = null;
  private wheelAccum: WheelAccumulator = { x: 0, y: 0 };
  private lastPinchDist: number | null = null;
  private pinchModeActive = false;

  public syncCursor(x: number, y: number): void {
    this.cursorX = x;
    this.cursorY = y;
    this.initialized = true;
  }

  public getCursorPosition(): { x: number; y: number; dragLocked: boolean } | null {
    if (!this.initialized) return null;
    return {
      x: Math.round(this.cursorX),
      y: Math.round(this.cursorY),
      dragLocked: this.dragLocked,
    };
  }

  public recenter(
    display: RemoteDisplayInfo | undefined, width: number, height: number,
    send: (cmd: MouseCmdPayload) => void,
  ) {
    this.reset(send);
    this.initialized = false;
    this.ensureInitialized(display, width, height);
    return this.getCursorPosition();
  }

  public reset(send?: (cmd: MouseCmdPayload) => void): void {
    this.clearLongPressTimer();
    if (this.dragLocked && send) {
      const up = buildMouseButtonCmd(
        0,
        false,
        Math.round(this.cursorX),
        Math.round(this.cursorY),
        [],
      );
      if (up) send(up);
    }
    this.dragLocked = false;
    this.pointers.clear();
    this.maxPointerCount = 0;
    this.maxTravelPx = 0;
    this.wheelAccum = { x: 0, y: 0 };
    this.lastPinchDist = null;
    this.pinchModeActive = false;
  }

  public onPointerDown(
    pointerId: number,
    clientX: number,
    clientY: number,
    display: RemoteDisplayInfo | undefined,
    videoWidth: number,
    videoHeight: number,
    send: (cmd: MouseCmdPayload) => void,
  ): void {
    this.ensureInitialized(display, videoWidth, videoHeight);
    this.pointers.set(pointerId, {
      x: clientX,
      y: clientY,
      startX: clientX,
      startY: clientY,
    });

    if (this.pointers.size === 1) {
      this.gestureStartMs = performance.now();
      this.maxPointerCount = 1;
      this.maxTravelPx = 0;
      this.wheelAccum = { x: 0, y: 0 };
      this.lastPinchDist = null;
      this.pinchModeActive = false;
      this.clearLongPressTimer();
      this.longPressTimer = window.setTimeout(() => {
        if (
          this.pointers.size === 1 &&
          this.maxPointerCount === 1 &&
          this.maxTravelPx < TAP_MAX_DIST_PX
        ) {
          this.dragLocked = true;
          const x = Math.round(this.cursorX);
          const y = Math.round(this.cursorY);
          const down = buildMouseButtonCmd(0, true, x, y, []);
          if (down) send(down);
        }
      }, LONG_PRESS_DRAG_MS);
    } else {
      this.maxPointerCount = Math.max(this.maxPointerCount, this.pointers.size);
      this.clearLongPressTimer();
      if (this.pointers.size === 2) {
        const pts = Array.from(this.pointers.values());
        this.lastPinchDist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
        this.pinchModeActive = false;
      }
    }
  }

  public onPointerMove(
    pointerId: number,
    clientX: number,
    clientY: number,
    display: RemoteDisplayInfo | undefined,
    videoWidth: number,
    videoHeight: number,
    send: (cmd: MouseCmdPayload) => void,
    onPinchZoom?: (scaleFactor: number) => void,
  ): { x: number; y: number } | null {
    const prev = this.pointers.get(pointerId);
    if (!prev) return null;
    const dx = clientX - prev.x;
    const dy = clientY - prev.y;
    prev.x = clientX;
    prev.y = clientY;

    const travel = Math.hypot(clientX - prev.startX, clientY - prev.startY);
    if (travel > this.maxTravelPx) {
      this.maxTravelPx = travel;
      if (travel >= TAP_MAX_DIST_PX) {
        this.clearLongPressTimer();
      }
    }

    if (this.pointers.size === 1) {
      this.ensureInitialized(display, videoWidth, videoHeight);
      const bounds = this.resolveBounds(display, videoWidth, videoHeight);
      const remoteWidth = Math.max(bounds.maxX - bounds.minX + 1, 1280);
      // Resolution-proportional base gain + smooth velocity curve for 1080p/4K screens
      const baseGain = Math.max(1.25, Math.min(3.2, remoteWidth / 960));
      const stepDist = Math.hypot(dx, dy);
      const velocityBoost = 1 + Math.min(1.1, stepDist / 26);
      const gain = baseGain * velocityBoost;
      this.cursorX = Math.max(
        bounds.minX,
        Math.min(bounds.maxX, this.cursorX + dx * gain),
      );
      this.cursorY = Math.max(
        bounds.minY,
        Math.min(bounds.maxY, this.cursorY + dy * gain),
      );
      const rx = Math.round(this.cursorX);
      const ry = Math.round(this.cursorY);
      send(buildMouseMoveCmd(rx, ry));
      return { x: rx, y: ry };
    } else if (this.pointers.size === 2 && !this.dragLocked) {
      const pts = Array.from(this.pointers.values());
      const dist = Math.hypot(pts[1].x - pts[0].x, pts[1].y - pts[0].y);
      if (onPinchZoom && this.lastPinchDist !== null && this.lastPinchDist > 10) {
        const distDelta = Math.abs(dist - this.lastPinchDist);
        if (this.pinchModeActive || distDelta >= PINCH_DIST_THRESHOLD_PX) {
          this.pinchModeActive = true;
          const ratio = dist / this.lastPinchDist;
          this.lastPinchDist = dist;
          if (Math.abs(ratio - 1) > 0.005) {
            onPinchZoom(ratio);
          }
          return null;
        }
      }
      if (!this.pinchModeActive) {
        // Natural two-finger scroll (inverted delta matches trackpad scroll direction)
        const cmd = buildMouseWheelCmd(-dx * 1.6, -dy * 1.6, 0, [], this.wheelAccum);
        if (cmd) send(cmd);
      }
    }
    return null;
  }

  public onPointerUpOrCancel(
    pointerId: number,
    cancelled: boolean,
    send: (cmd: MouseCmdPayload) => void,
  ): void {
    if (!this.pointers.has(pointerId)) return;
    this.pointers.delete(pointerId);
    this.clearLongPressTimer();
    if (this.pointers.size < 2) {
      this.lastPinchDist = null;
      this.pinchModeActive = false;
    }

    if (this.pointers.size > 0) return;

    const x = Math.round(this.cursorX);
    const y = Math.round(this.cursorY);

    if (this.dragLocked) {
      this.dragLocked = false;
      const up = buildMouseButtonCmd(0, false, x, y, []);
      if (up) send(up);
      return;
    }

    if (!cancelled) {
      const elapsed = performance.now() - this.gestureStartMs;
      if (elapsed <= TAP_MAX_DURATION_MS && this.maxTravelPx <= TAP_MAX_DIST_PX) {
        const button = this.maxPointerCount >= 2 ? 2 : 0; // 2-finger tap = right click, 1-finger = left
        send(buildMouseMoveCmd(x, y));
        const down = buildMouseButtonCmd(button, true, x, y, []);
        const up = buildMouseButtonCmd(button, false, x, y, []);
        if (down) send(down);
        if (up) send(up);
      }
    }
    this.maxPointerCount = 0;
    this.maxTravelPx = 0;
  }

  private clearLongPressTimer(): void {
    if (this.longPressTimer !== null) {
      window.clearTimeout(this.longPressTimer);
      this.longPressTimer = null;
    }
  }

  private resolveBounds(
    display: RemoteDisplayInfo | undefined,
    videoWidth: number,
    videoHeight: number,
  ): { minX: number; maxX: number; minY: number; maxY: number } {
    const minX = display?.x ?? 0;
    const minY = display?.y ?? 0;
    const w =
      display && display.width > 0 ? display.width : videoWidth || 1280;
    const h =
      display && display.height > 0 ? display.height : videoHeight || 720;
    return {
      minX,
      maxX: minX + Math.max(w - 1, 0),
      minY,
      maxY: minY + Math.max(h - 1, 0),
    };
  }

  private ensureInitialized(
    display: RemoteDisplayInfo | undefined,
    videoWidth: number,
    videoHeight: number,
  ): void {
    if (this.initialized) return;
    const b = this.resolveBounds(display, videoWidth, videoHeight);
    this.cursorX = Math.round((b.minX + b.maxX) / 2);
    this.cursorY = Math.round((b.minY + b.maxY) / 2);
    this.initialized = true;
  }
}
