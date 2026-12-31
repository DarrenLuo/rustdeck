// Run from the repository root with node --experimental-strip-types --test web/test/frontend.test.mjs
import assert from "node:assert/strict";
import { readdir } from "node:fs/promises";
import { register } from "node:module";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { createSseParser } from "../src/api/sseParser.ts";
import { clipboardFrame } from "../src/remote/clipboard.ts";
import { applyCodecPreference, coalesceUint8Arrays, isCodecPreference } from "../src/remote/decoder.ts";
import {
  FILE_UPLOAD_CHUNK_SIZE as chunkSize, MAX_DOWNLOAD_BYTES, UploadWindow,
  joinRemotePath, parentRemotePath, splitPathBreadcrumbs, validDownloadSize,
} from "../src/remote/fileTransfer.ts";
import { containedVideoRect, mapClientPointToRemote, releaseKey } from "../src/remote/input.ts";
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

test("MSE batches copy single chunks and preserve exact byte ranges in order", () => {
  const init = Uint8Array.of(0, 26, 69, 223, 163, 0).subarray(1, 5);
  const copy = coalesceUint8Arrays([init]);
  assert.notEqual(copy.buffer, init.buffer);
  assert.deepEqual([...copy], [26, 69, 223, 163]);
  const batch = coalesceUint8Arrays([init, Uint8Array.of(31, 67), Uint8Array.of(0, 255, 1)]);
  assert.deepEqual([...batch], [26, 69, 223, 163, 31, 67, 0, 255, 1]);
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
  const upload = new UploadWindow(new Blob([new Uint8Array(4 * chunkSize + 13)]));
  const sent = [];
  let finished = 0;
  const pump = () => upload.pump((id, data) => sent.push([id, data.byteLength]), () => ++finished);
  await Promise.all([pump(), pump()]);
  assert.deepEqual(sent.map(([id]) => id), [0, 1, 2, 3]);
  assert.equal(upload.acknowledge(4), false);
  assert.equal(upload.acknowledge(2), true);
  assert.equal(upload.acknowledge(2), false);
  await pump();
  assert.deepEqual(sent[4], [4, 13]);
  assert.equal(upload.acknowledge(4), true);
  assert.equal(upload.ackedBytes, chunkSize + 13);
  for (const id of [0, 3]) {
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

test("cancelled reads never leak blocks, zero-length uploads finish once, downloads share a budget", async () => {
  const cancelled = new UploadWindow(new Blob(["a"]));
  const pumping = cancelled.pump(assert.fail, assert.fail);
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
