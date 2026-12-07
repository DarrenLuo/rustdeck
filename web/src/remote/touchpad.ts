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
const RELATIVE_GAIN = 1.45;

/**
 * Relative laptop-style Touchpad gesture state machine for mobile & tablet touch screens.
 *
 * Supported gestures:
 * - 1-finger drag: relative cursor movement with gentle acceleration
 * - 1-finger tap: left click at current virtual cursor position
 * - 1-finger long-press (>420ms) & drag: left-button drag lock (releases on lift)
 * - 2-finger tap: right click at current virtual cursor position
 * - 2-finger drag: smooth vertical & horizontal scroll wheel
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

  public syncCursor(x: number, y: number): void {
    this.cursorX = x;
    this.cursorY = y;
    this.initialized = true;
  }

  public reset(send?: (cmd: MouseCmdPayload) => void): void {
    this.clearLongPressTimer();
    if (this.dragLocked && send) {
      const up = buildMouseButtonCmd(0, false, Math.round(this.cursorX), Math.round(this.cursorY), []);
      if (up) send(up);
    }
    this.dragLocked = false;
    this.pointers.clear();
    this.maxPointerCount = 0;
    this.maxTravelPx = 0;
    this.wheelAccum = { x: 0, y: 0 };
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
      this.clearLongPressTimer();
      this.longPressTimer = window.setTimeout(() => {
        if (this.pointers.size === 1 && this.maxPointerCount === 1 && this.maxTravelPx < TAP_MAX_DIST_PX) {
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
  ): void {
    const prev = this.pointers.get(pointerId);
    if (!prev) return;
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
      this.cursorX = Math.max(bounds.minX, Math.min(bounds.maxX, this.cursorX + dx * RELATIVE_GAIN));
      this.cursorY = Math.max(bounds.minY, Math.min(bounds.maxY, this.cursorY + dy * RELATIVE_GAIN));
      send(buildMouseMoveCmd(Math.round(this.cursorX), Math.round(this.cursorY)));
    } else if (this.pointers.size === 2 && !this.dragLocked) {
      // Natural two-finger scroll (inverted delta matches trackpad scroll direction)
      const cmd = buildMouseWheelCmd(-dx * 1.6, -dy * 1.6, 0, [], this.wheelAccum);
      if (cmd) send(cmd);
    }
  }

  public onPointerUpOrCancel(
    pointerId: number,
    cancelled: boolean,
    send: (cmd: MouseCmdPayload) => void,
  ): void {
    if (!this.pointers.has(pointerId)) return;
    this.pointers.delete(pointerId);
    this.clearLongPressTimer();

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
    const w = display && display.width > 0 ? display.width : Math.max(videoWidth, 1280);
    const h = display && display.height > 0 ? display.height : Math.max(videoHeight, 720);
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
