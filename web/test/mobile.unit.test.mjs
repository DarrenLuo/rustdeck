// Mobile viewport math, Linux coordinate round-trip and touchpad gesture unit tests.
import assert from "node:assert/strict";
import test from "node:test";
import { mapClientPointToRemote } from "../src/remote/input.ts";
import { TouchpadController } from "../src/remote/touchpad.ts";
import {
  clampViewport, followCursor, initialViewport, remoteToStagePx, resolveRemoteCoordSpace,
  stageOrigin, stageSize, transformViewport,
} from "../src/remote/viewport.ts";

const hd = { width: 1920, height: 1080 };

const phone = { width: 390, height: 844 };

test("fit, native pixels and centered pan limits track aspect ratio and DPR", () => {
  const fit = stageSize(phone, hd, "fit", 3);
  assert.deepEqual(fit, { width: 390, height: 219.375 });
  const actual = stageSize(phone, hd, "actual", 3);
  assert.deepEqual(actual, { width: 640, height: 360 });
  assert.deepEqual(stageOrigin(initialViewport, phone, actual), { x: -125, y: 242 });
  assert.deepEqual(clampViewport({ scale: 0.4, panX: -200, panY: 490 }, phone, actual),
    { scale: 1, panX: -125, panY: 0 });
  assert.deepEqual(clampViewport({ scale: 6, panX: 600, panY: -490 }, phone, fit),
    { scale: 4, panX: 585, panY: -16.75 });
  assert.deepEqual(clampViewport({ scale: 1, panX: 200, panY: 490 }, phone, fit), initialViewport);
  assert.deepEqual(stageSize(phone, { width: 0, height: 0 }, "fit", 1), phone);
});

test("a pinch preserves the remote focal point as its midpoint translates, even at the zoom cap", () => {
  const box = { width: 400, height: 250 };
  const from = { x: 160, y: 100 };
  const to = { x: 185, y: 120 };
  const zoom = transformViewport(initialViewport, box, box, from, to, 2);
  assert.deepEqual(zoom, { scale: 2, panX: 65, panY: 45 });
  const max = transformViewport(zoom, box, box, to, to, 3);
  const origin = stageOrigin(max, box, box);
  assert.equal(max.scale, 4);
  assert.equal(origin.x + from.x * max.scale, to.x);
  assert.equal(origin.y + from.y * max.scale, to.y);
  assert.deepEqual(transformViewport(max, box, box, to, from, 0.1), initialViewport);
});

test("cursor following preserves the interior, tracks both margins, and never exposes blank space", () => {
  const box = { width: 500, height: 300 };
  const zoom = { ...initialViewport, scale: 2 };
  assert.deepEqual(followCursor(zoom, box, box, { x: 250, y: 150 }), zoom);
  assert.deepEqual(followCursor(zoom, box, box, { x: 140, y: 200 }), { ...zoom, panX: 40 });
  assert.deepEqual(followCursor(zoom, box, box, { x: 500, y: 0 }), { ...zoom, panX: -250, panY: 150 });
  assert.deepEqual(followCursor(initialViewport, box, box, { x: 0, y: 300 }), initialViewport);
});

test("Linux logical coordinates round-trip exactly across a zoomed and panned negative-origin monitor", () => {
  const display = { x: -1280, y: 48, ...hd, scale: 1.5 };
  const logical = resolveRemoteCoordSpace(display, hd, "Linux");
  assert.deepEqual(logical, { x: -1280, y: 48, width: 1280, height: 720 });
  const physical = { x: -1280, y: 48, ...hd };
  for (const os of ["Windows", "macos"]) assert.deepEqual(resolveRemoteCoordSpace(display, hd, os), physical);
  assert.deepEqual(resolveRemoteCoordSpace({ ...display, scale: -1 }, hd, "linux"), physical);
  assert.deepEqual(resolveRemoteCoordSpace({ ...display, width: 0 }, hd, "linux"), physical);
  assert.deepEqual(resolveRemoteCoordSpace(undefined, hd, "linux"), { x: 0, y: 0, ...hd });
  const rect = { left: -301.28, top: -88.15, width: 390 * 2.87, height: 219.375 * 2.87 };
  const map = (x, y) => mapClientPointToRemote(x, y, rect, 1920, 1080, display, "linux");
  for (const point of [{ x: -1280, y: 48 }, { x: -1, y: 767 }, { x: -852, y: 264 }]) {
    const px = remoteToStagePx(point, rect, logical);
    assert.deepEqual(map(rect.left + px.x, rect.top + px.y), point);
  }
  assert.deepEqual(map(-5000, 5000), { x: -1280, y: 767 });
  assert.equal(mapClientPointToRemote(10, 5, { ...rect, height: 0 }, 1920, 1080), null);
});

function touchFixture(mode = "touchpad") {
  const pad = new TouchpadController();
  const events = [];
  const transforms = [];
  const feedback = [];
  pad.syncCursor({ x: 600, y: 400 });
  const gesture = {
    mode, space: { x: 0, y: 0, ...hd }, mapPoint: ({ x, y }) => ({ x, y }),
    send: (cmd) => events.push(cmd), transform: (...args) => transforms.push(args),
    feedback: (_, kind) => feedback.push(kind), panWithTwo: () => mode === "view",
  };
  const down = (id, x, y) => pad.onPointerDown(id, { x, y }, gesture);
  const move = (id, x, y) => pad.onPointerMove(id, { x, y });
  const up = (id, cancel = false) => pad.onPointerUpOrCancel(id, cancel);
  return { pad, gesture, down, move, up, events, transforms, feedback };
}

test("tap drift is frozen through lift-off, then relative movement starts at the deadzone boundary", () => {
  const { pad, down, move, up, events } = touchFixture();
  down(1, 10, 10);
  move(1, 14, 16);
  move(1, 18, 10);
  assert.deepEqual(events, []);
  up(1);
  assert.deepEqual(events.map(({ mask, x, y }) => [mask, x, y]), [[0, 600, 400], [9, 600, 400], [10, 600, 400]]);
  down(2, 20, 20);
  move(2, 29, 20);
  assert.deepEqual(pad.position, { x: 602, y: 400 });
  move(2, 50, 20);
  up(2);
  assert.ok(pad.position.x > 630);
  assert.deepEqual(events.slice(3).map((cmd) => cmd.mask), [0, 0]);
});

test("long-press drag locks, bypasses the deadzone and releases on lift, reset or cancel", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  for (const end of ["lift", "cancel", "reset"]) {
    const { pad, down, move, up, events, feedback } = touchFixture();
    down(1, 10, 10);
    t.mock.timers.tick(419);
    assert.equal(pad.dragLocked, false);
    t.mock.timers.tick(1);
    assert.equal(pad.dragLocked, true);
    move(1, 12, 10);
    if (end === "reset") pad.reset();
    else up(1, end === "cancel");
    assert.equal(pad.dragLocked, false);
    assert.deepEqual(events.map((cmd) => cmd.mask), [9, 0, 10]);
    assert.deepEqual(feedback, ["lock", "unlock"]);
  }
});

test("direct touch defers left-down for right-click, drag, and cancelled gestures", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { down, move, up, events, feedback } = touchFixture("direct");
  down(1, 15, 25);
  move(1, 17, 26);
  t.mock.timers.tick(450);
  up(1);
  assert.deepEqual(events.map((cmd) => cmd.mask), [0, 17, 18]);
  assert.deepEqual(feedback, ["context"]);
  down(1, 10, 10);
  move(1, 30, 40);
  up(1);
  assert.deepEqual(events.slice(3).map(({ mask, x, y }) => [mask, x, y]),
    [[0, 10, 10], [9, 10, 10], [0, 30, 40], [10, 30, 40]]);
  down(1, 30, 40);
  up(1, true);
  t.mock.timers.tick(500);
  assert.equal(events.length, 7);
  down(1, 30, 40);
  move(1, 45, 40);
  down(2, 120, 40);
  t.mock.timers.tick(500);
  up(1);
  up(2);
  assert.equal(events.length, 7, "second finger cancels early drag before any button-down");
});

function mockPairFrames(t) {
  const frames = new Map();
  globalThis.requestAnimationFrame = (fn) => { frames.set(1, fn); return 1; };
  globalThis.cancelAnimationFrame = (id) => frames.delete(id);
  t.after(() => {
    delete globalThis.requestAnimationFrame;
    delete globalThis.cancelAnimationFrame;
  });
  return () => frames.get(1)();
}

test("a short two-finger pan accumulates beyond tap slop without a right-click", (t) => {
  const frame = mockPairFrames(t);
  const { gesture, down, move, up, events } = touchFixture();
  gesture.panWithTwo = () => true;
  down(1, 10, 10);
  down(2, 110, 10);
  for (const y of [12, 14, 16]) {
    move(1, 10, y);
    move(2, 110, y);
    frame();
  }
  up(1);
  up(2);
  assert.deepEqual(events, []);
});

test("lifting a third contact re-baselines the pair and a new contact reads live zoom", (t) => {
  const frame = mockPairFrames(t);
  const { gesture, down, move, up, transforms, events } = touchFixture();
  let zoomed = false;
  gesture.panWithTwo = () => zoomed;
  down(1, 10, 20);
  down(2, 110, 20);
  move(2, 210, 20);
  frame();
  zoomed = true;
  down(3, 410, 20);
  up(1);
  move(2, 214, 20);
  move(3, 418, 20);
  up(2);
  up(3);
  assert.deepEqual(transforms[1], [{ x: 310, y: 20 }, { x: 316, y: 20 }, 1]);
  assert.deepEqual(events, []);
});

test("direct taps, long-press and drags tolerate missing surface geometry", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  const { gesture, down, move, up, events } = touchFixture("direct");
  gesture.mapPoint = () => null;
  down(1, 10, 10);
  up(1);
  down(2, 10, 10);
  t.mock.timers.tick(450);
  up(2);
  down(3, 10, 10);
  move(3, 25, 10);
  up(3);
  assert.deepEqual(events, []);
  gesture.mapPoint = ({ x, y }) => ({ x, y });
  down(4, 10, 10);
  move(4, 40, 10);
  t.mock.timers.tick(130);
  gesture.mapPoint = () => null;
  move(4, 50, 10);
  up(4);
  assert.deepEqual(events.at(-1), { ...events[1], mask: 10, x: 40 });
});

test("two fingers pan around a live pinch center or scroll both axes without an accidental left click", (t) => {
  const frame = mockPairFrames(t);
  for (const mode of ["touchpad", "direct", "view"]) {
    const { down, move, up, transforms, events } = touchFixture(mode);
    down(1, 50, 40);
    down(2, 150, 40);
    move(1, 20, 60);
    move(2, 220, 60);
    frame();
    move(1, 40, 80);
    move(2, 240, 80);
    up(2);
    move(1, 140, 20);
    up(1);
    assert.deepEqual(transforms, [
      [{ x: 100, y: 40 }, { x: 120, y: 60 }, 2],
      [{ x: 120, y: 60 }, { x: 140, y: 80 }, 1],
    ]);
    assert.deepEqual(events, []);
    down(3, 10, 20);
    down(4, 110, 20);
    move(3, 50, 100);
    move(4, 150, 100);
    up(3);
    up(4);
    if (mode === "view") {
      assert.equal(transforms.length, 3);
      assert.deepEqual(events, []);
    } else {
      assert.deepEqual(events.map(({ mask, x, y }) => [mask, x, y]), [[3, 1, 2]]);
    }
  }
});
