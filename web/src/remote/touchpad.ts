import {
  buildMouseButtonCmd, buildMouseMoveCmd, buildMouseWheelCmd,
  type MouseCmdPayload,
} from "./input.ts";
import { clamp, type CoordSpace, type Point } from "./viewport.ts";

const TAP_MAX_DURATION_MS = 260;
const TAP_MAX_DIST_PX = 12;
const TAP_DEADZONE_PX = 8;
const DIRECT_DRAG_DELAY_MS = 120;
const PAN_DEADZONE_PX = 4;
const PINCH_DIST_THRESHOLD_PX = 14;

export interface Gesture {
  mode: "touchpad" | "direct" | "view";
  space: CoordSpace;
  mapPoint: (point: Point) => Point | null;
  send: (cmd: MouseCmdPayload) => void;
  transform: (from: Point, to: Point, factor: number) => void;
  panWithTwo: () => boolean;
  feedback: (point: Point, kind: "click" | "lock" | "unlock" | "context") => void;
}

interface Contact extends Point { start: Point }
const distance = (a: Point, b: Point) => Math.hypot(a.x - b.x, a.y - b.y);

function pair(contacts: Map<number, Contact>) {
  const [a, b] = contacts.values();
  return { center: { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 }, distance: distance(a, b) };
}

// Both the video and the portrait pad feed this state machine. A gesture keeps
// its initial target until all contacts lift, including after a pinch.
export class TouchpadController {
  private contacts = new Map<number, Contact>();
  private gesture!: Gesture;
  private cursor: Point = { x: 0, y: 0 };
  private startTime = 0;
  private travel = 0;
  private multi = false;
  private consumed = false;
  private dragging = false;
  private timer?: ReturnType<typeof setTimeout>;
  private wheel = { x: 0, y: 0 };
  private previousPair!: ReturnType<typeof pair>;
  private pairOrigin!: Point;
  private pinching = false;
  private pairFrame: number | null = null;

  get dragLocked() {
    return this.dragging && this.gesture.mode === "touchpad";
  }

  get position(): Point {
    return { x: Math.round(this.cursor.x), y: Math.round(this.cursor.y) };
  }

  syncCursor(point: Point) {
    this.cursor = point;
  }

  private button(button: 0 | 2, down: boolean) {
    const { x, y } = this.position;
    this.gesture.send(buildMouseButtonCmd(button, down, x, y, [])!);
  }

  click(button: 0 | 2, gesture: Gesture) {
    if (this.dragging || gesture.mode === "view") return;
    this.gesture = gesture;
    const { x, y } = this.position;
    gesture.send(buildMouseMoveCmd(x, y));
    this.button(button, true);
    this.button(button, false);
    gesture.feedback(this.position, button === 2 ? "context" : "click");
  }

  private releaseDrag() {
    if (!this.dragging) return;
    this.button(0, false);
    if (this.dragLocked) this.gesture.feedback(this.position, "unlock");
    this.dragging = false;
  }

  reset() {
    clearTimeout(this.timer);
    if (this.pairFrame !== null) cancelAnimationFrame(this.pairFrame);
    this.pairFrame = null;
    this.contacts.clear();
    this.releaseDrag();
  }

  // Keep the original target, but use fresh coordinates after a display resize.
  updateGesture(gesture: Gesture) {
    if (this.contacts.size) this.gesture = { ...gesture, mode: this.gesture.mode };
  }

  private startPair() {
    this.previousPair = pair(this.contacts);
    this.pairOrigin = this.previousPair.center;
    this.pinching = false;
  }

  onPointerDown(id: number, point: Point, gesture: Gesture) {
    this.contacts.set(id, { ...point, start: point });
    clearTimeout(this.timer);
    if (this.contacts.size > 1) {
      this.releaseDrag();
      this.multi = true;
      // A second finger in the letterbox makes the pair a local view gesture.
      if (gesture.mode === "view") this.gesture = gesture;
      if (this.contacts.size === 2) {
        this.startPair();
      } else {
        this.consumed = true;
        if (this.pairFrame !== null) cancelAnimationFrame(this.pairFrame);
        this.pairFrame = null;
      }
      return;
    }

    this.gesture = gesture;
    this.startTime = performance.now();
    this.travel = 0;
    this.multi = this.consumed = this.pinching = false;
    this.wheel = { x: 0, y: 0 };
    if (gesture.mode === "view") return;
    const direct = gesture.mode === "direct";
    // Defer button-down until tap, drag or long-press is unambiguous. A
    // second finger can then start scrolling without a stray remote click.
    this.timer = setTimeout(() => {
      this.consumed = true;
      if (direct) {
        const mapped = this.gesture.mapPoint(point);
        if (!mapped) return;
        this.cursor = mapped;
        this.click(2, this.gesture);
      } else {
        this.dragging = true;
        this.button(0, true);
        gesture.feedback(this.position, "lock");
      }
    }, direct ? 450 : 420);
  }

  onPointerMove(id: number, point: Point) {
    const prev = this.contacts.get(id);
    if (!prev) return;
    this.contacts.set(id, { ...point, start: prev.start });
    const { mode, transform, mapPoint, send } = this.gesture;
    const travel = distance(point, prev.start);
    const previousTravel = this.travel;
    this.travel = Math.max(travel, this.travel);
    if (this.multi) {
      // Pointer events arrive one finger at a time. Sample both together
      // so a parallel swipe doesn't briefly look like a pinch.
      if (this.contacts.size === 2 && this.pairFrame === null) {
        this.pairFrame = requestAnimationFrame(() => this.updatePair());
      }
      return;
    }
    if (mode === "view") return transform(prev, point, 1);
    if (mode === "direct") {
      if (this.consumed) return;
      if (!this.dragging) {
        if (travel <= 10 || previousTravel > 10) return;
        clearTimeout(this.timer);
        const remaining = DIRECT_DRAG_DELAY_MS - (performance.now() - this.startTime);
        if (remaining > 0) {
          this.timer = setTimeout(() => this.beginDirectDrag(this.contacts.get(id)!), remaining);
          return;
        }
        return this.beginDirectDrag(this.contacts.get(id)!);
      }
      const mapped = mapPoint(point);
      if (!mapped) return;
      this.cursor = mapped;
    } else {
      if (this.travel <= TAP_DEADZONE_PX && !this.dragging) return;
      clearTimeout(this.timer);
      // Only apply the part of the first step beyond the deadzone.
      const start = previousTravel <= TAP_DEADZONE_PX && !this.dragging ? {
        x: prev.start.x + (point.x - prev.start.x) * TAP_DEADZONE_PX / travel,
        y: prev.start.y + (point.y - prev.start.y) * TAP_DEADZONE_PX / travel,
      } : prev;
      this.moveRelative(point.x - start.x, point.y - start.y);
    }
    const { x, y } = this.position;
    send(buildMouseMoveCmd(x, y));
  }

  private beginDirectDrag(contact: Contact) {
    const { mapPoint, send } = this.gesture;
    const start = mapPoint(contact.start);
    const end = mapPoint(contact);
    if (!start || !end) {
      this.consumed = true;
      return;
    }
    this.dragging = true;
    this.cursor = start;
    send(buildMouseMoveCmd(this.cursor.x, this.cursor.y));
    this.button(0, true);
    this.cursor = end;
    send(buildMouseMoveCmd(this.cursor.x, this.cursor.y));
  }

  private moveRelative(dx: number, dy: number) {
    const { x, y, width, height } = this.gesture.space;
    const gain = clamp(width / 960, 1.25, 3.2) * (1 + Math.min(1.1, Math.hypot(dx, dy) / 26));
    this.cursor = {
      x: clamp(this.cursor.x + dx * gain, x, x + width - 1),
      y: clamp(this.cursor.y + dy * gain, y, y + height - 1),
    };
  }

  private updatePair() {
    this.pairFrame = null;
    const next = pair(this.contacts);
    const { center, distance: previousDistance } = this.previousPair;
    const { panWithTwo, transform, send } = this.gesture;
    const pinch = previousDistance > 0 &&
      (this.pinching || Math.abs(next.distance - previousDistance) >= PINCH_DIST_THRESHOLD_PX);
    if (pinch) {
      this.pinching = this.consumed = true;
      transform(center, next.center, next.distance / previousDistance);
    } else {
      if (distance(this.pairOrigin, next.center) > PAN_DEADZONE_PX) this.consumed = true;
      if (this.gesture.mode === "view" || panWithTwo()) {
        transform(center, next.center, 1);
      } else {
        const cmd = buildMouseWheelCmd(
          (center.x - next.center.x) * 3.2, (center.y - next.center.y) * 3.2, 0, [], this.wheel,
        );
        if (cmd) send(cmd);
      }
      // Keep accumulating small changes in separation until pinch intent is clear.
      next.distance = previousDistance;
    }
    this.previousPair = next;
  }

  onPointerUpOrCancel(id: number, cancelled: boolean) {
    const contact = this.contacts.get(id);
    if (!contact) return;
    if (this.pairFrame !== null) {
      cancelAnimationFrame(this.pairFrame);
      this.updatePair();
    }
    this.contacts.delete(id);
    clearTimeout(this.timer);
    if (cancelled) this.consumed = true;
    if (this.contacts.size === 2) this.startPair();
    if (this.contacts.size) return;
    // A quick single-finger swipe can finish before the two-finger window closes.
    const direct = this.gesture.mode === "direct";
    if (direct && !this.consumed && !this.multi && !this.dragging && this.travel > 10) {
      this.beginDirectDrag(contact);
    }
    if (this.dragging) {
      if (direct && !cancelled) this.cursor = this.gesture.mapPoint(contact) ?? this.cursor;
      this.releaseDrag();
      return;
    }
    if (this.consumed || this.gesture.mode === "view" || this.travel > TAP_MAX_DIST_PX) return;
    if (direct) {
      if (this.multi) return;
      const mapped = this.gesture.mapPoint(contact.start);
      if (!mapped) return;
      this.cursor = mapped;
    } else if (performance.now() - this.startTime > TAP_MAX_DURATION_MS) return;
    this.click(this.multi ? 2 : 0, this.gesture);
  }
}
