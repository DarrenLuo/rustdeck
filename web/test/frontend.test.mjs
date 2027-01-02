// Run from the repository root with node --experimental-strip-types --test web/test/frontend.test.mjs
import assert from "node:assert/strict";
import { readdir } from "node:fs/promises";
import { register } from "node:module";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { createSseParser } from "../src/api/sseParser.ts";
import { RemoteAudioPlayer, scheduleAudioStart } from "../src/remote/audio.ts";
import { clipboardFrame } from "../src/remote/clipboard.ts";
import { applyCodecPreference, coalesceUint8Arrays, isCodecPreference, RemoteVideoEngine } from "../src/remote/decoder.ts";
import {
  FILE_UPLOAD_CHUNK_SIZE as chunkSize, MAX_DOWNLOAD_BYTES, MAX_UPLOAD_WS_BUFFERED_BYTES,
  SESSION_UPLOAD_CREDITS, UploadCreditPool, UploadWindow,
  droppedFiles, joinRemotePath, parentRemotePath, splitPathBreadcrumbs, validDownloadSize,
} from "../src/remote/fileTransfer.ts";
import { containedVideoRect, mapClientPointToRemote, releaseKey } from "../src/remote/input.ts";
import { TouchpadController } from "../src/remote/touchpad.ts";
import {
  clampViewport, followCursor, initialViewport, remoteToStagePx, resolveRemoteCoordSpace,
  stageOrigin, stageSize, transformViewport,
} from "../src/remote/viewport.ts";
import { buildWebmFrameCluster, buildWebmInitSegment } from "../src/remote/webmMuxer.ts";
import { terminalFrames } from "../src/remote/terminal.ts";
import { runDeviceBatches } from "../src/utils/deviceBatch.ts";
import { buildProvisioningScript } from "../src/utils/provisioning.ts";

// Stub the token provider and translator so Node doesn't have to load the React i18n tree.
register("data:text/javascript," + encodeURIComponent(`
  export function resolve(name, context, next) {
    if (name === "./client" && context.parentURL.endsWith("/api/events.ts")) {
      return { url: "data:text/javascript,export const getStoredToken = () => 'token'", shortCircuit: true };
    }
    if (name === "../i18n" && context.parentURL.endsWith("/utils/strategyCatalog.ts")) {
      return { url: "data:text/javascript,export const translate = (key, params) => params ? key + ':' + params.count : key", shortCircuit: true };
    }
    return next(name, context);
  }
`));
const { SSE_READ_TIMEOUT_MS, subscribeConsoleEvents } = await import("../src/api/events.ts");

test("WebCodecs preferences use negotiation IDs and fall back to auto without changing MSE", () => {
  const decoding = Object.freeze({ vp9: 1, h264: 1, h265: 1, vp8: 1, av1: 1, prefer: 1 });
  const probe = { mode: "webcodecs", decoding, supportedCodecs: ["vp9", "h264", "h265", "vp8", "av1"] };
  for (const [pref, prefer] of Object.entries({ auto: 0, vp9: 1, h264: 2, h265: 3, vp8: 4, av1: 5 })) {
    assert.equal(isCodecPreference(pref), true);
    assert.deepEqual(applyCodecPreference(probe, pref), { ...decoding, prefer });
  }
  for (const stored of [null, ["vp9"], "toString", "H.264", "invalid"]) {
    assert.equal(isCodecPreference(stored), false);
  }
  const limited = {
    ...probe, supportedCodecs: ["vp9", "vp8"],
    decoding: Object.freeze({ ...decoding, h264: 0, h265: 0, av1: 0 }),
  };
  assert.deepEqual(applyCodecPreference(limited, "h264"), { ...limited.decoding, prefer: 0 });
  const mse = { ...limited, mode: "mse" };
  for (const pref of ["auto", "vp8", "h264"]) {
    assert.deepEqual(applyCodecPreference(mse, pref), limited.decoding);
  }
});

test("both file drop targets skip directories and retain ordinary files", () => {
  const file = new File(["text"], "example.txt");
  const items = [
    { kind: "string" },
    { kind: "file", webkitGetAsEntry: () => ({ isDirectory: true }) },
    { kind: "file", getAsFile: () => file },
  ];
  assert.deepEqual(droppedFiles({ items }), { files: [file], skippedDir: true });
  assert.deepEqual(droppedFiles({ items: [], files: [file] }), { files: [file], skippedDir: false });
});

test("WebM init advertises a streaming segment, millisecond timebase and VP8/VP9 geometry", () => {
  for (const codec of ["vp8", "vp9"]) {
    const init = Buffer.from(buildWebmInitSegment(codec, 1920, 1080));
    assert.equal(init.readUInt32BE(), 0x1a45dfa3);
    const segment = 5 + (init[4] & 0x7f);
    assert.ok(init.subarray(5, segment).includes("webm"));
    assert.equal(init.subarray(segment, segment + 12).toString("hex"), "1853806701ffffffffffffff");
    assert.ok(init.includes(Buffer.from("2ad7b1830f4240", "hex")));
    assert.ok(init.includes("V_" + codec.toUpperCase()));
    assert.ok(init.includes(Buffer.from("b0820780ba820438", "hex")));
  }
});

test("WebM clusters carry absolute timestamps and a zero-offset SimpleBlock with key flag", () => {
  const frame = Uint8Array.of(0xab, 0xcd);
  const key = buildWebmFrameCluster(0x1234 + 0.9, true, frame);
  assert.equal(Buffer.from(key).toString("hex"), "1f43b6758ce7821234a38681000080abcd");
  const delta = buildWebmFrameCluster(-1, false, frame);
  assert.equal(Buffer.from(delta).toString("hex"), "1f43b6758be78100a38681000000abcd");
  const large = Buffer.from(buildWebmFrameCluster(2 ** 32 + 42, false, new Uint8Array(128)));
  assert.equal(large.readUInt16BE(4) & 0x3fff, large.length - 6);
  assert.equal(large.readBigUInt64BE(8), 2n ** 32n + 42n);
  assert.equal(large.readUInt16BE(17) & 0x3fff, 132);
});

test("MSE requests a new keyframe once when the first packet predates the video element", (t) => {
  globalThis.window = { setInterval, clearInterval, MediaSource: class {} };
  const request = t.mock.fn();
  const engine = new RemoteVideoEngine("mse", { onRequestKeyframe: request });
  t.after(() => { engine.destroy(); delete globalThis.window; });
  const key = Uint8Array.of(1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1);
  engine.feedVideoPacket(key.buffer);
  assert.equal(engine.waitingForKey, true);
  assert.equal(engine.takeQosSnapshot().backlog, 0);
  const video = { removeAttribute() {}, load() {} };
  engine.attachVideo(video);
  engine.attachVideo(video);
  assert.equal(request.mock.callCount(), 1);
});

test("MSE batches copy single chunks and preserve exact byte ranges in order", () => {
  const init = Uint8Array.of(0, 26, 69, 223, 163, 0).subarray(1, 5);
  const copy = coalesceUint8Arrays([init]);
  assert.notEqual(copy.buffer, init.buffer);
  assert.deepEqual([...copy], [26, 69, 223, 163]);
  const batch = coalesceUint8Arrays([init, Uint8Array.of(31, 67), Uint8Array.of(0, 255, 1)]);
  assert.deepEqual([...batch], [26, 69, 223, 163, 31, 67, 0, 255, 1]);
});

test("video QoS reports live backlog and counts only drops since the last snapshot", (t) => {
  globalThis.window = { setInterval, clearInterval };
  const wc = new RemoteVideoEngine("webcodecs", {});
  const mse = new RemoteVideoEngine("mse", {});
  t.after(() => { wc.destroy(); mse.destroy(); delete globalThis.window; });
  wc.wcDecoder = { state: "configured", decodeQueueSize: 11, close() {} };
  wc.wcCodecId = 1;
  wc.waitingForKey = false;
  const delta = Uint8Array.of(1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1);
  wc.feedVideoPacket(delta.buffer);
  wc.feedVideoPacket(delta.buffer);
  assert.deepEqual(wc.takeQosSnapshot(), { backlog: 11, dropped: 2 });
  wc.wcDecoder.decodeQueueSize = 0;
  assert.deepEqual(wc.takeQosSnapshot(), { backlog: 0, dropped: 0 });

  mse.mediaSource = { readyState: "closed" };
  mse.mseCodec = "vp9";
  mse.sourceBuffer = { updating: true };
  mse.mseQueue = Array.from({ length: 26 }, () => new Uint8Array(1));
  mse.waitingForKey = false;
  mse.feedVideoPacket(delta.buffer);
  assert.deepEqual(mse.takeQosSnapshot(), { backlog: 26, dropped: 1 });
  const key = delta.slice();
  key[2] = 1;
  mse.feedVideoPacket(key.buffer);
  assert.deepEqual(mse.takeQosSnapshot(), { backlog: 2, dropped: 25 });
  assert.deepEqual(mse.takeQosSnapshot(), { backlog: 2, dropped: 0 });
});

test("hidden tabs skip both video pipelines and request one keyframe on resume", (t) => {
  globalThis.window = { setInterval, clearInterval };
  const key = Uint8Array.of(1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1);
  for (const mode of ["webcodecs", "mse"]) {
    const request = t.mock.fn();
    const engine = new RemoteVideoEngine(mode, { onRequestKeyframe: request });
    t.after(() => engine.destroy());
    const decode = t.mock.method(engine, mode === "webcodecs" ? "decodeWebCodecs" : "decodeMse", () => {});
    engine.waitingForKey = false;
    engine.setTabHidden(false);
    engine.setTabHidden(true);
    engine.feedVideoPacket(key.buffer);
    assert.equal(engine.waitingForKey, true);
    assert.equal(decode.mock.callCount(), 0);
    assert.equal(request.mock.callCount(), 0);
    engine.setTabHidden(false);
    engine.setTabHidden(false);
    assert.equal(request.mock.callCount(), 1);
    engine.feedVideoPacket(key.buffer);
    assert.equal(decode.mock.callCount(), 1);
  }
  t.after(() => { delete globalThis.window; });
});

test("muting and destroying audio retire scheduled sources before suspending playback", () => {
  const player = new RemoteAudioPlayer();
  const events = [];
  const sources = [];
  player.ctx = {
    state: "running", currentTime: 1,
    createBuffer: () => ({ duration: 0.02, getChannelData: () => new Float32Array(1) }),
    createBufferSource() {
      const id = sources.length;
      const source = {
        connect() {}, start() {},
        stop() { events.push("stop" + id); },
        disconnect() { events.push("disconnect" + id); },
      };
      sources.push(source);
      return source;
    },
    async suspend() { events.push("suspend"); },
    async close() { events.push("close"); },
  };
  player.gain = {};
  player.active = true;
  const frame = { numberOfFrames: 1, numberOfChannels: 1, format: "f32-planar", copyTo() {}, close() {} };
  player.handleDecodedAudio(frame);
  player.handleDecodedAudio(frame);
  sources[0].onended();
  player.stop();
  assert.deepEqual(events, ["stop1", "disconnect1", "suspend"]);
  player.active = true;
  player.handleDecodedAudio(frame);
  player.destroy();
  assert.deepEqual(events.slice(3), ["stop2", "disconnect2", "suspend", "close"]);
});

test("stopping audio cancels decoder recovery even if playback is restarted immediately", (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  globalThis.window = { setTimeout, clearTimeout };
  const decoders = [];
  globalThis.AudioDecoder = class {
    constructor(callbacks) { decoders.push(callbacks); }
    configure() {}
    close() {}
  };
  t.after(() => { delete globalThis.window; delete globalThis.AudioDecoder; });
  const player = new RemoteAudioPlayer();
  player.active = true;
  player.reconfigureDecoder();
  decoders[0].error();
  assert.notEqual(player.reconfigTimer, null);
  player.stop();
  assert.equal(player.reconfigTimer, null);
  player.active = true;
  player.reconfigureDecoder();
  t.mock.timers.tick(150);
  assert.equal(decoders.length, 2);
  player.destroy();
});

test("an audio burst drops excess packets without overlapping scheduled playback", () => {
  let next = 0;
  let dropped = 0;
  for (let i = 0; i < 10; i++) {
    const start = scheduleAudioStart(1, next);
    if (start === null) {
      dropped++;
      continue;
    }
    assert.equal(start, i === 0 ? 1.04 : next);
    next = start + 0.02;
  }
  assert.ok(dropped > 0);
  assert.equal(scheduleAudioStart(1.1, next), next);
  assert.equal(scheduleAudioStart(2, next), 2.04);
});

test("remote paths retain exact POSIX bytes and Windows drive and UNC prefixes", () => {
  const dir = "/home/ real \\dir\\ ";
  const name = " file \\ ";
  const path = joinRemotePath(dir, name, "Linux");
  assert.equal(path, dir + "/" + name);
  assert.equal(parentRemotePath(path, "Linux"), dir);
  assert.equal(joinRemotePath("/a\\", " b ", "Linux"), "/a\\/ b ");
  assert.equal(splitPathBreadcrumbs(path, "Linux").at(-1).path, path);
  assert.equal(joinRemotePath("C:\\ dir ", " file ", "Windows"), "C:\\ dir \\ file ");
  assert.equal(parentRemotePath("C:\\ dir ", "Windows"), "C:\\");
  assert.equal(parentRemotePath("C:\\", "Windows"), "");
  const unc = "\\\\server\\share\\ folder ";
  assert.equal(splitPathBreadcrumbs(unc, "Windows").at(-1).path, unc);
});

test("SSE handles every CRLF/CR/LF split and bounds unclosed events", () => {
  for (const ending of ["\r\n", "\r", "\n"]) {
    const input = [":ping", "", 'data: {"kind":', 'data: "devices"}', "", "data: invalid", "",
      'data: {"kind":"all"}', "", ""].join(ending);
    for (let i = 0; i <= input.length; ++i) {
      const events = [];
      const parse = createSseParser((event) => events.push(event));
      parse(input.slice(0, i));
      parse(input.slice(i));
      assert.deepEqual(events, ["devices", "all"]);
    }
  }
  const parse = createSseParser(assert.fail);
  assert.throws(() => parse("x".repeat(65537)), RangeError);
});

function mockConsoleStream(t) {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  globalThis.window = Object.assign(new EventTarget(), { setTimeout, clearTimeout });
  t.after(() => { delete globalThis.window; });
  const streams = [];
  t.mock.method(globalThis, "fetch", async (_url, { signal }) => new Response(new ReadableStream({
    start(stream) {
      streams.push({ signal, stream });
      signal.addEventListener("abort", () => stream.error(signal.reason));
    },
  })));
  const statuses = [];
  const unsubscribe = subscribeConsoleEvents({ onEvent: assert.fail, onStatusChange: (v) => statuses.push(v) });
  return { streams, statuses, unsubscribe };
}

test("SSE keepalives renew the read timeout and a stalled stream aborts before a jittered retry", async (t) => {
  t.mock.method(Math, "random", () => 0.75);
  const { streams, statuses, unsubscribe } = mockConsoleStream(t);
  await setImmediate();
  assert.equal(SSE_READ_TIMEOUT_MS, 50_000);
  t.mock.timers.tick(20_000);
  streams[0].stream.enqueue(new TextEncoder().encode(":ping\n\n"));
  await setImmediate();
  t.mock.timers.tick(SSE_READ_TIMEOUT_MS - 1);
  assert.equal(streams[0].signal.aborted, false);
  t.mock.timers.tick(1);
  await setImmediate();
  assert.equal(streams[0].signal.aborted, true);
  assert.deepEqual(statuses, [true, false]);
  t.mock.timers.tick(2249);
  assert.equal(streams.length, 1);
  t.mock.timers.tick(1);
  await setImmediate();
  assert.equal(streams.length, 2);
  assert.deepEqual(statuses, [true, false, true]);
  unsubscribe();
  assert.equal(streams[1].signal.aborted, true);
  t.mock.timers.tick(60_000);
  await setImmediate();
  assert.equal(streams.length, 2);
});

test("SSE online recovery cancels backoff, leaves a live stream alone and stops on cleanup", async (t) => {
  const { streams, unsubscribe } = mockConsoleStream(t);
  await setImmediate();
  window.dispatchEvent(new Event("online"));
  assert.equal(streams.length, 1);
  streams[0].stream.close();
  await setImmediate();
  window.dispatchEvent(new Event("online"));
  assert.equal(streams.length, 2);
  await setImmediate();
  t.mock.timers.tick(3000);
  assert.equal(streams.length, 2);
  streams[1].stream.close();
  await setImmediate();
  unsubscribe();
  window.dispatchEvent(new Event("online"));
  t.mock.timers.tick(3000);
  await setImmediate();
  assert.equal(streams.length, 2);
});

test("SSE ignores a stale response when online replaces an in-flight connection", async (t) => {
  const { streams, statuses, unsubscribe } = mockConsoleStream(t);
  window.dispatchEvent(new Event("online"));
  assert.equal(streams[0].signal.aborted, true);
  await setImmediate();
  assert.equal(streams.length, 2);
  assert.deepEqual(statuses, [true]);
  unsubscribe();
});

test("uploads stay ordered under reentry, count exact lengths and finish only after all unique ACKs", async () => {
  assert.equal(SESSION_UPLOAD_CREDITS, 16);
  const upload = new UploadWindow(new Blob([new Uint8Array(16 * chunkSize + 13)]));
  const sent = [];
  let finished = 0;
  const pump = () => upload.pump((id, data) => sent.push([id, data.byteLength]), () => ++finished);
  await Promise.all([pump(), pump()]);
  assert.deepEqual(sent.map(([id]) => id), Array.from({ length: 16 }, (_, id) => id));
  assert.equal(upload.acknowledge(16), false);
  assert.equal(upload.acknowledge(2), true);
  assert.equal(upload.acknowledge(2), false);
  await pump();
  assert.deepEqual(sent[16], [16, 13]);
  assert.equal(upload.acknowledge(16), true);
  assert.equal(upload.ackedBytes, chunkSize + 13);
  for (const [id] of sent) {
    if (id === 1 || id === 2 || id === 16) continue;
    upload.acknowledge(id);
    await pump();
    assert.equal(finished, 0);
  }
  upload.acknowledge(1);
  await pump();
  await pump();
  assert.equal(finished, 1);
  assert.equal(upload.ackedBytes, upload.file.size);
});

test("nine uploads rotate through one 16-block budget and cancellation returns all credits", async () => {
  const pool = new UploadCreditPool();
  const file = new Blob([new Uint8Array(32 * chunkSize)]);
  const jobs = Array.from({ length: 9 }, () => new UploadWindow(file, pool));
  const pending = new Set();
  const order = [];
  const pump = (job, index) => job.pump((id) => {
    order.push(index);
    pending.add(`${index}:${id}`);
    assert.ok(pending.size <= 16);
  }, assert.fail);
  await Promise.all(jobs.map(pump));
  assert.deepEqual(order, Array.from({ length: 16 }, (_, i) => i % 9));
  for (let i = 0; i < 20; i++) {
    const key = pending.values().next().value;
    const [index, id] = key.split(":").map(Number);
    pending.delete(key);
    assert.equal(jobs[index].acknowledge(id), true);
    await pump(jobs[index], index);
    assert.equal(pending.size, 16);
    assert.equal(order.at(-1), (16 + i) % 9);
  }
  for (let i = 0; i < 8; i++) {
    jobs[i].cancelled = true;
    for (const key of pending) if (key.startsWith(i + ":")) pending.delete(key);
  }
  await pump(jobs[8], 8);
  assert.equal(pending.size, 16);
  assert.ok([...pending].every((key) => key.startsWith("8:")));
});

test("upload backpressure pauses on a full socket, retries after 20ms and stops on cancellation", async (t) => {
  t.mock.timers.enable({ apis: ["setTimeout"] });
  assert.equal(MAX_UPLOAD_WS_BUFFERED_BYTES, 512 * 1024);
  let buffered = MAX_UPLOAD_WS_BUFFERED_BYTES;
  const sent = [];
  const upload = new UploadWindow(new Blob([new Uint8Array(3 * chunkSize)]));
  await upload.pump((id, data) => {
    sent.push(id);
    buffered += data.byteLength;
  }, assert.fail, () => buffered <= MAX_UPLOAD_WS_BUFFERED_BYTES);
  assert.deepEqual(sent, [0]);
  buffered = 0;
  t.mock.timers.tick(19);
  await setImmediate();
  assert.deepEqual(sent, [0]);
  t.mock.timers.tick(1);
  await setImmediate();
  assert.deepEqual(sent, [0, 1, 2]);
  const cancelled = new UploadWindow(new Blob(["a"]));
  let checks = 0;
  await cancelled.pump(assert.fail, assert.fail, () => { checks++; return false; });
  cancelled.cancelled = true;
  t.mock.timers.tick(20);
  await setImmediate();
  assert.equal(checks, 1);
});

test("a socket that fills during a file read blocks the pending chunk until it drains", async () => {
  const read = Promise.withResolvers();
  const upload = new UploadWindow({ size: 1, slice: () => ({ arrayBuffer: () => read.promise }) });
  let writable = true;
  const sent = [];
  const pump = () => upload.pump((id) => sent.push(id), assert.fail, () => writable);
  const pending = pump();
  await Promise.resolve();
  writable = false;
  read.resolve(new ArrayBuffer(1));
  await pending;
  assert.deepEqual(sent, []);
  writable = true;
  await pump();
  assert.deepEqual(sent, [0]);
});

test("failed upload sends free outstanding credits for other jobs", async () => {
  const pool = new UploadCreditPool();
  const file = new Blob([new Uint8Array(16 * chunkSize)]);
  const failed = new UploadWindow(file, pool);
  await assert.rejects(failed.pump((id) => {
    if (id === 3) throw new Error("socket closed");
  }, assert.fail), /socket closed/);
  assert.equal(failed.acknowledge(0), false);
  let sent = 0;
  await new UploadWindow(file, pool).pump(() => sent++, assert.fail);
  assert.equal(sent, 16);
});

test("cancelled reads never leak blocks, zero-length uploads finish once, downloads share a budget", async () => {
  const cancelled = new UploadWindow(new Blob(["a"]));
  const pumping = cancelled.pump(assert.fail, assert.fail);
  await Promise.resolve();
  cancelled.cancelled = true;
  await pumping;
  const empty = new UploadWindow(new Blob());
  let finished = 0;
  await empty.pump(assert.fail, () => ++finished);
  assert.equal(finished, 1);
  assert.ok(validDownloadSize(MAX_DOWNLOAD_BYTES));
  for (const size of [MAX_DOWNLOAD_BYTES, -1, NaN, Infinity, 1.5]) assert.equal(validDownloadSize(size, 1), false);
});

test("batch results reconcile omitted, duplicate, conflicting and unrequested IDs across sequential chunks", async () => {
  const ids = Array.from({ length: 405 }, (_, i) => String(i));
  const chunks = [];
  let active = false;
  const result = await runDeviceBatches(ids, async (chunk) => {
    assert.equal(active, false);
    active = true;
    chunks.push(chunk.length);
    await Promise.resolve();
    active = false;
    return { succeeded: [...chunk.slice(1), chunk[1], "hidden"], failed: [{ device_id: chunk[2], error: "conflict" }] };
  }, "missing");
  assert.deepEqual(chunks, [200, 200, 5]);
  assert.equal(result.succeeded.length, 399);
  assert.deepEqual(result.failed.map((f) => f.device_id), ["0", "2", "200", "202", "400", "402"]);
  assert.equal(result.failed[0].error, "missing");
  assert.equal(result.failed[1].error, "conflict");
  const partial = await runDeviceBatches(ids, async (chunk) => {
    if (chunk[0] === "200") throw new Error("network");
    return { succeeded: chunk, failed: [] };
  }, "missing");
  assert.deepEqual(partial.failed.map((f) => f.device_id), ids.slice(200));
});

test("terminal frames preserve UTF-8 and bracketed paste across 200 KiB boundaries", () => {
  const text = "\x1b[200~" + "x".repeat(204793) + "中文🚀\r".repeat(60000) + "\x1b[201~";
  const decoder = new TextDecoder("utf-8", { fatal: true });
  const frames = [...terminalFrames(text)];
  assert.ok(frames.length > 2);
  assert.equal(frames.map((frame) => {
    assert.ok(frame.length <= 204802);
    assert.deepEqual([...frame.slice(0, 2)], [0x54, 0]);
    return decoder.decode(frame.subarray(2));
  }).join(""), text);
});

test("clipboard limits account for Unicode and JSON escaping", () => {
  const frame = (text) => clipboardFrame({ type: "clipboard", text });
  assert.ok(frame("🚀".repeat(262144)));
  assert.equal(frame("🚀".repeat(262144) + "x"), null);
  assert.equal(frame("\0".repeat(1048576)), null);
  assert.ok(clipboardFrame({ type: "clipboard_image", png_b64: "a".repeat(5592408) }));
});

test("letterboxed zoom projection and key release use the emitted mapping", () => {
  const zoomed = { width: 2000, height: 2000, left: -500, top: -500 };
  const rect = containedVideoRect(zoomed, 1920, 1080);
  assert.ok(Math.abs(rect.width - 2000) < 1e-6 && Math.abs(rect.left + 500) < 1e-6);
  assert.equal(rect.height, 1125);
  assert.equal(rect.top, -62.5);
  assert.deepEqual(mapClientPointToRemote(500, 500, zoomed, 1920, 1080,
    { width: 1920, height: 1080, x: -1920, y: 0 }), { x: -960, y: 540 });
  const cmd = { type: "key", chr: 93, down: true, mode: 1, modifiers: [1] };
  assert.deepEqual(releaseKey(cmd), { ...cmd, down: false });
});

test("PowerShell provisioning passes UTF-8 passwords as data and preserves redacted previews", () => {
  const script = (permanentPassword) => buildProvisioningScript("windows", { config_string: "abc" },
    { autoInstall: false, permanentPassword }).content;
  const password = "密码\u2018\u2019\u201a\u201b'\"$env:PATH\r\n$(Get-Date)\t";
  const content = script(password);
  const encoded = Buffer.from(password, "utf8").toString("base64");
  assert.ok(content.includes(`& $Exe --password ([System.Text.Encoding]::UTF8.GetString([System.Convert]::FromBase64String('${encoded}')))`));
  assert.doesNotMatch(content, /Get-Date|env:PATH/);
  assert.match(script("<REDACTED>"), /--password '<REDACTED>'/);
  assert.doesNotMatch(script(""), /--password/);
});

test("Linux installer uses private temp dirs, verifies SHA-256 when available and falls back without python3", () => {
  const { content } = buildProvisioningScript("linux", { config_string: "abc" },
    { autoInstall: true, permanentPassword: "p'ass" });
  assert.ok(content.includes('TMP_DIR="$(mktemp -d)"'));
  assert.ok(content.includes("trap 'rm -rf \"$TMP_DIR\"' EXIT"));
  assert.doesNotMatch(content, /\/tmp\/rustdesk/);
  assert.match(content, /command -v python3[\s\S]+sed -n/);
  assert.match(content, /sha256sum --check --strict -[\s\S]+RUSTDESK_REQUIRE_SHA256[\s\S]+apt-get install/);
  assert.match(content, /--proto-redir "=https"/);
  assert.ok(content.includes("'p'\\''ass'"));
});

test("IP blocklist rules show the blocked address count in rose", async () => {
  const { describeStrategyOptions } = await import("../src/utils/strategyCatalog.ts");
  const [rule] = describeStrategyOptions({ "ip-blacklist": "203.0.113.0/24, 198.51.100.7" });
  assert.equal(rule.key, "ip-blacklist");
  assert.equal(rule.tone, "rose");
  assert.equal(rule.text, "strategies.rule.ipBlacklistText:2");
});

test("English and Simplified Chinese locale files, keys and placeholders match", async (t) => {
  const root = new URL("../src/i18n/locales/", import.meta.url);
  const files = async (lang) => (await readdir(new URL(lang + "/", root))).filter((f) => f !== "index.ts").sort();
  const names = await files("en");
  assert.deepEqual(names, await files("zh-CN"));
  let count = 0;
  for (const name of names) {
    const load = async (lang) => Object.values(await import(new URL(lang + "/" + name, root)))[0];
    const en = await load("en");
    const zh = await load("zh-CN");
    assert.deepEqual(Object.keys(en).sort(), Object.keys(zh).sort());
    const placeholders = (s) => (s.match(/\{\w+\}/g) ?? []).sort();
    for (const key of Object.keys(en)) {
      assert.deepEqual(placeholders(en[key]), placeholders(zh[key]), key);
      ++count;
    }
  }
  t.diagnostic(count + " keys per locale, 0 missing keys, 0 placeholder mismatches");
});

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
