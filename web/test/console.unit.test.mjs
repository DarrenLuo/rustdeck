// Console SSE, batch reconciliation, provisioning, policy catalog and i18n unit tests.
import assert from "node:assert/strict";
import { readdir } from "node:fs/promises";
import { register } from "node:module";
import test from "node:test";
import { setImmediate } from "node:timers/promises";
import { createSseParser } from "../src/api/sseParser.ts";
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
