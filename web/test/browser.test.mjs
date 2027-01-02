// Isolated browser checks with mocked console APIs. Run from web/ with node --test test/browser.test.mjs.
import { after, before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { chromium, expect } from "@playwright/test";
import { createServer } from "vite";

let server, browser, baseURL;
const key = "rd_console_token";
const user = { id: 1, name: "alice", display_name: "Alice", is_admin: false };
const ready = {
  type: "ready", transport: "relay",
  peer_info: { platform: "Linux", hostname: "lab", displays: [], current_display: 0, encoding: {} },
};

before(async () => {
  server = await createServer({
    root: fileURLToPath(new URL("../", import.meta.url)),
    server: { host: "127.0.0.1", port: 0, hmr: false },
  });
  await server.listen();
  baseURL = server.resolvedUrls.local[0];
  browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_CHANNEL || undefined });
});
after(async () => {
  await browser?.close();
  await server?.close();
});

async function setup(t, token = "original", options = {}) {
  const context = await browser.newContext({ baseURL, locale: "en-US", ...options });
  const page = await context.newPage();
  const errors = [];
  page.on("pageerror", (err) => errors.push(err.message));
  page.setDefaultTimeout(8000);
  t.after(async () => {
    await context.close();
    expect(errors).toEqual([]);
  });
  await page.addInitScript(({ key, token }) => {
    if (token) localStorage.setItem(key, token);
    localStorage.setItem("rustdeck_locale", "en");
  }, { key, token });
  await page.route("/api/**", async (route) => {
    const request = route.request();
    const path = new URL(request.url()).pathname;
    if (path.endsWith("/overview")) {
      const account = request.headers().authorization === "Bearer bob"
        ? { ...user, id: 2, name: "bob", display_name: "Bob" } : user;
      return route.fulfill({ json: { user: account, server_info: { id_server: "host.example" } } });
    }
    if (path.endsWith("/client-config")) {
      const { host } = request.postDataJSON();
      return route.fulfill({ json: { host, config_string: "cfg-" + host } });
    }
    if (path.endsWith("/remote/ticket")) return route.fulfill({ json: { ticket: "ticket", hostname: "lab" } });
    if (path.endsWith("/setup/status")) return route.fulfill({ json: { initialized: true } });
    if (path.endsWith("/events")) return route.fulfill({ status: 403 });
    return route.fulfill({ json: { data: [], total: 500 } });
  });
  return page;
}

test("legacy fragment cannot replace a login, exchange runs once and storage changes switch the visible account", async (t) => {
  const page = await setup(t);
  await page.goto("/devices#oidc_token=unsolicited");
  await expect(page.locator("aside")).toContainText("Alice");
  expect(await page.evaluate((k) => localStorage.getItem(k), key)).toBe("original");
  expect(new URL(page.url()).hash).toBe("");
  const exchanges = [];
  await page.route("**/api/oidc/web/exchange", async (route) => {
    const request = route.request();
    exchanges.push([request.method(), request.postDataJSON(), request.headers().authorization]);
    await route.fulfill({ json: { access_token: "authenticated", user } });
  });
  await page.goto("/devices#oidc_code=single");
  await expect.poll(() => exchanges.length).toBe(1);
  await expect.poll(() => page.evaluate((k) => localStorage.getItem(k), key)).toBe("authenticated");
  await expect(page.locator("aside")).toContainText("Alice");
  expect(exchanges).toEqual([["POST", { code: "single" }, undefined]]);
  expect(new URL(page.url()).hash).toBe("");
  const other = await page.context().newPage();
  await other.route("/other-tab", (route) => route.fulfill({ contentType: "text/html", body: "<html></html>" }));
  await other.goto("/other-tab");
  await other.evaluate((k) => localStorage.setItem(k, "bob"), key);
  await expect(page.locator("aside")).toContainText("Bob");
  await other.evaluate((k) => localStorage.removeItem(k), key);
  await expect(page.locator('input[autocomplete="username"]')).toBeVisible();
});

test("stale JSON and blob 401s cannot clear a newer login, even with token reuse", async (t) => {
  const page = await setup(t);
  await page.goto("/devices");
  await expect(page.locator("aside")).toBeVisible();
  const results = await page.evaluate(async (key) => {
    const api = await import("/src/api/client.ts");
    const results = [];
    const saved = window.fetch;
    try {
      for (const request of [api.apiFetch, api.apiDownloadBlob]) {
        const { resolve, promise } = Promise.withResolvers();
        window.fetch = () => promise;
        const pending = request("/api/test").catch((err) => err.status);
        api.setStoredToken("original");
        resolve(new Response("expired", { status: 401 }));
        results.push([await pending, localStorage.getItem(key)]);
      }
    } finally {
      window.fetch = saved;
    }
    return results;
  }, key);
  expect(results).toEqual([[401, "original"], [401, "original"]]);
});

test("a successful export still reading its body is discarded on account change or logout", async (t) => {
  const page = await setup(t);
  await page.goto("/devices");
  await expect(page.locator("aside")).toBeVisible();
  const results = await page.evaluate(async () => {
    const api = await import("/src/api/client.ts");
    const saved = window.fetch;
    const results = [];
    try {
      for (const nextToken of ["bob", ""]) {
        const reading = Promise.withResolvers();
        const body = Promise.withResolvers();
        window.fetch = async () => ({
          status: 200, ok: true,
          blob() { reading.resolve(); return body.promise; },
        });
        const pending = api.apiDownloadBlob("/api/export").then(() => "downloaded", (err) => err.name);
        await reading.promise;
        if (nextToken) api.setStoredToken(nextToken);
        else api.clearStoredToken();
        body.resolve(new Blob(["private"]));
        results.push([await pending, api.getStoredToken()]);
      }
    } finally {
      window.fetch = saved;
    }
    return results;
  });
  expect(results).toEqual([["AbortError", "bob"], ["AbortError", ""]]);
});

test("returning from a 2FA challenge never restores the password", async (t) => {
  const page = await setup(t, "");
  await page.route("/api/login", (route) => route.fulfill({
    json: { type: "email_check", tfa_type: "tfa_check", secret: "challenge", user },
  }));
  await page.goto("/");
  await page.locator('input[autocomplete="username"]').fill("alice");
  const password = page.locator('input[autocomplete="current-password"]');
  await password.fill("private");
  await password.press("Enter");
  await expect(page.locator('input[autocomplete="one-time-code"]')).toBeVisible();
  await page.getByRole("button", { name: "Back", exact: true }).click();
  await expect(password).toHaveValue("");
});

test("sign out clears the console immediately and times out a stalled revocation", async (t) => {
  const page = await setup(t);
  await page.clock.install();
  await page.addInitScript(() => {
    const fetch = window.fetch;
    window.fetch = (url, options) => {
      if (url !== "/api/logout") return fetch(url, options);
      window.revocation = options;
      return new Promise((_, reject) => options.signal?.addEventListener("abort", () => reject(options.signal.reason)));
    };
  });
  await page.goto("/devices");
  await page.getByRole("button", { name: "Sign out" }).click();
  expect(await page.evaluate((k) => [window.revocation.headers.Authorization, localStorage.getItem(k)], key))
    .toEqual(["Bearer original", null]);
  await expect(page.locator('input[autocomplete="username"]')).toBeVisible();
  await page.clock.runFor(3000);
  expect(await page.evaluate(() => window.revocation.signal.aborted)).toBe(true);
});

test("guest links scrub both URL formats, survive page reload and post credentials in request bodies", async (t) => {
  const page = await setup(t);
  for (const url of ["/share#ticket-a", "/share/ticket-a"]) {
    const info = page.waitForRequest("**/api/public/share/info");
    await page.goto(url);
    const request = await info;
    expect(request.method()).toBe("POST");
    expect(request.postDataJSON()).toEqual({ token: "ticket-a" });
    expect(request.headers().authorization).toBeUndefined();
    await expect(page).toHaveURL(new URL("/share", baseURL).href);
  }
  const reloadInfo = page.waitForRequest("**/api/public/share/info");
  await page.reload();
  const reloadedReq = await reloadInfo;
  expect(reloadedReq.postDataJSON()).toEqual({ token: "ticket-a" });
  await expect(page).toHaveURL(new URL("/share", baseURL).href);
});

test("setup disables old artifacts on edit and requires consent before exporting a password", async (t) => {
  const page = await setup(t);
  await page.goto("/setup");
  await expect(page.locator('input[readonly]')).toHaveValue("cfg-host.example");
  await page.locator("#setup-tab-linux").click();
  await page.locator('input[autocomplete="new-password"]').fill("MySecretValue");
  await expect(page.locator("pre").last()).toContainText("<REDACTED>");
  await expect(page.locator("body")).not.toContainText("MySecretValue");
  const download = page.getByRole("button", { name: "Download Script" });
  await download.click();
  const confirmDialog = page.locator("dialog[open]");
  await expect(confirmDialog).toBeVisible();
  await expect(confirmDialog).toContainText("plaintext");
  await confirmDialog.getByRole("button", { name: "Cancel" }).click();
  await expect(confirmDialog).toHaveCount(0);
  await page.route("**/api/console/client-config", (route) => route.fulfill({ status: 400 }));
  await page.locator("#setup-id-server").fill("new.example");
  await expect(download).toBeDisabled();
  await expect(page.locator('input[readonly]')).toHaveCount(0);
});

async function socketFor(page, path, join) {
  const messages = [];
  let socket;
  await page.routeWebSocket("**/api/console/remote/ws?*", (ws) => {
    socket = ws;
    ws.onMessage((raw) => messages.push(typeof raw === "string" ? JSON.parse(raw) : raw));
  });
  await page.goto(path);
  if (join) await join();
  await expect.poll(() => messages.some((m) => m.type === "hello")).toBe(true);
  return { messages, send: (data) => socket.send(Buffer.isBuffer(data) ? data : JSON.stringify(data)) };
}

// Chrome may serialize Tailwind colors in OKLCH. Composite actual CSS colors
// onto the dark surface before calculating the WCAG contrast ratio.
async function expectBrightInk(locator) {
  await expect(locator).toBeVisible();
  await expect.poll(() => locator.evaluate((el) => {
    const ctx = document.createElement("canvas").getContext("2d");
    function paint(color) {
      ctx.fillStyle = color;
      ctx.fillRect(0, 0, 1, 1);
      const channels = [...ctx.getImageData(0, 0, 1, 1).data].map((byte) => {
        const c = byte / 255;
        return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
      });
      return 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
    }
    const surfaces = [];
    for (let node = el; node; node = node.parentElement) {
      surfaces.unshift(getComputedStyle(node).backgroundColor);
    }
    const background = surfaces.map(paint).at(-1);
    const foreground = paint(getComputedStyle(el).color);
    return (foreground + 0.05) / (background + 0.05);
  })).toBeGreaterThanOrEqual(4.5);
}

test("light console keeps terminal ink bright, shows 2FA feedback and restores its original title", async (t) => {
  const page = await setup(t);
  await page.addInitScript(() => {
    localStorage.setItem("rustdeck_theme", "light");
    window.titles = [];
    const title = Object.getOwnPropertyDescriptor(Document.prototype, "title");
    Object.defineProperty(document, "title", {
      get: title.get,
      set(value) {
        window.titles.push(value);
        title.set.call(this, value);
      },
    });
  });
  const { send } = await socketFor(page, "/terminal/123456789");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await expectBrightInk(page.locator("header").getByText("lab", { exact: true }));
  send({ type: "auth_required", reason: "password_needed" });
  await page.getByRole("checkbox").check();
  send({ type: "auth_2fa_required", message: "Incorrect verification code" });
  const alert = page.getByRole("alert");
  await expect(alert).toHaveText("Incorrect verification code");
  await expectBrightInk(alert);
  send({ ...ready, password_saved: true });
  await expect(page.getByText(/Saved salted authentication prehash/)).toBeVisible();
  send({ type: "auth_required", reason: "password_needed" });
  await expect(page.getByRole("checkbox")).not.toBeChecked();
  send(ready);
  await expect(page.getByRole("checkbox")).toHaveCount(0);
  await expect(page).toHaveTitle(/Remote Terminal/);
  await page.evaluate(() => { window.titles.length = 0; });
  await page.getByRole("button", { name: "Back to Console" }).click();
  await expect(page.locator("aside")).toBeVisible();
  expect(await page.evaluate(() => window.titles[0])).toBe("RustDeck — Self-Hosted Console");
});

test("authenticated session expiry never shows guest countdown, warnings or guest termination", async (t) => {
  const page = await setup(t);
  const { send } = await socketFor(page, "/remote/123456789");
  send({ ...ready, expires_at: Math.floor(Date.now() / 1000) + 50 });
  await expect(page.getByText("lab", { exact: true })).toBeVisible();
  await expect(page.getByTitle(/Remaining share session/)).toHaveCount(0);
  await expect(page.getByText(/this share session/i)).toHaveCount(0);
  send({ type: "closed", reason_code: "session_expired", reason: "Session expired" });
  await expect(page.getByText("Remote Session Expired")).toBeVisible();
  await expect(page.getByText("Guest Share Session Ended")).toHaveCount(0);
});

test("a guest share retains the countdown, warning and share-specific end message", async (t) => {
  const page = await setup(t, "");
  const share = { device_id: "123456789", expires_at: Math.floor(Date.now() / 1000) + 45 };
  await page.route("/api/public/share/info", (route) => route.fulfill({
    json: { ...share, status: "active", permission: "control", remaining_uses: 1 },
  }));
  await page.route("/api/public/share/ticket", (route) => route.fulfill({
    json: { ...share, ticket: "guest" },
  }));
  const { send } = await socketFor(page, "/share#guest", () =>
    page.getByRole("button", { name: "Join Remote Desktop" }).click());
  send(ready);
  await expect(page.getByTitle(/Remaining share session/)).toBeVisible();
  await expect(page.getByText(/this share session will disconnect/i)).toBeVisible();
  send({ type: "closed", reason_code: "share_expired", reason: "Share link expired" });
  await expect(page.getByText("Guest Share Session Ended")).toBeVisible();
});

test("desktop diagnostics and menus switch display, quality and shortcuts", async (t) => {
  const page = await setup(t);
  const { send, messages } = await socketFor(page, "/remote/123456789");
  send({ ...ready, peer_info: { ...ready.peer_info, displays: [
    { width: 1920, height: 1080, x: 0, y: 0, scale: 1 },
    { width: 1280, height: 720, x: 1920, y: 0, scale: 1 },
  ] } });
  const button = (name) => page.getByRole("button", { name, exact: true });
  await button("Connection & Browser Diagnostics").click();
  await expect(page.getByText("Secure Context (HTTPS)")).toBeVisible();
  await button("Display").click();
  await expect(page.getByText("Secure Context (HTTPS)")).toHaveCount(0);
  await button("Display 2 (1280×720)").click();
  await expect.poll(() => messages.find((m) => m.type === "switch_display")).toMatchObject({ display: 1 });
  await button("Quality").click();
  await page.getByRole("radio", { name: "Best" }).click();
  await expect.poll(() => messages.find((m) => m.type === "set_quality")).toMatchObject({ quality: "best" });
  await button("Shortcuts").click();
  await button("Send Win / Meta Key").click();
  await expect.poll(() => messages.filter((m) => m.type === "key").map((m) => m.down)).toEqual([true, false]);
});

test("rapid audio toggles share a single pending startup", async (t) => {
  const page = await setup(t);
  await page.addInitScript(() => {
    window.starts = 0;
    const resume = Promise.withResolvers();
    window.finishResume = resume.resolve;
    window.AudioContext = class {
      state = "suspended";
      createGain() { return { gain: {}, connect() {} }; }
      resume() { ++window.starts; return resume.promise; }
      close() {}
    };
  });
  const { send, messages } = await socketFor(page, "/remote/123456789");
  send(ready);
  const audio = page.getByRole("button", { name: /Enable remote audio/ });
  await audio.dblclick();
  expect(await page.evaluate(() => window.starts)).toBe(1);
  await page.evaluate(() => window.finishResume());
  await expect.poll(() => messages.filter((m) => m.type === "set_audio")).toEqual([{ type: "set_audio", enabled: true }]);
});

test("watermark restores hidden, class and style changes without an observer loop", async (t) => {
  const page = await setup(t);
  const { send } = await socketFor(page, "/remote/123456789");
  await page.evaluate(() => {
    const Observer = window.MutationObserver;
    window.MutationObserver = class extends Observer {
      observe(target, options) {
        if (options.attributeFilter?.includes("hidden")) window.stopWatermarkGuard = () => this.disconnect();
        super.observe(target, options);
      }
    };
  });
  send({ ...ready, watermark: "viewer" });
  const layer = page.locator('div[style*="data:image/png"]');
  await expect(layer).toBeVisible();
  const result = await layer.evaluate(async (el) => {
    const originalClass = el.className;
    const background = el.style.backgroundImage;
    let changes = 0;
    // Bound a regression so a self-triggering observer fails instead of hanging Chrome.
    const guard = new MutationObserver(() => {
      if (++changes > 8) window.stopWatermarkGuard();
    });
    guard.observe(el, { attributes: true });
    el.className = "hidden";
    el.style.cssText = "display:none; opacity:0; visibility:hidden";
    el.hidden = true;
    await new Promise(requestAnimationFrame);
    guard.disconnect();
    return { changes, hidden: el.hidden, restored: el.className === originalClass &&
      el.style.backgroundImage === background && getComputedStyle(el).opacity === "1" };
  });
  expect(result.changes).toBeLessThanOrEqual(2);
  expect(result.hidden).toBe(false);
  expect(result.restored).toBe(true);
  await expect(layer).toBeVisible();
});

test("terminal blocks input until open succeeds and retries in the same session", async (t) => {
  const page = await setup(t);
  const { send, messages } = await socketFor(page, "/terminal/123456789");
  send({ type: "auth_required", reason: "password_needed" });
  const password = page.locator('input[type="password"]');
  await password.fill("private");
  await password.press("Enter");
  await expect.poll(() => messages.some((m) => m.type === "auth")).toBe(true);
  send({ type: "auth_required", reason: "wrong_password" });
  await expect(password).toHaveValue("");
  send({ type: "auth_2fa_required", message: "tfa_check" });
  await page.getByPlaceholder("000000").fill("012345");
  await page.getByRole("button", { name: "Verify Code" }).click();
  await expect.poll(() => messages.find((m) => m.type === "auth_2fa")).toEqual({ type: "auth_2fa", code: "012345" });
  send({ type: "auth_2fa_required", message: "tfa_check" });
  await expect(page.getByPlaceholder("000000")).toHaveValue("");
  send(ready);
  const paste = page.getByTitle("Paste local clipboard into terminal");
  await expect(paste).toBeDisabled();
  send({ type: "terminal_opened", success: false, message: "Open failed" });
  await page.getByRole("button", { name: "Retry opening terminal" }).click();
  await expect.poll(() => messages.filter((m) => m.type === "open").length).toBe(1);
  send({ type: "terminal_opened", success: true });
  await expect(paste).toBeEnabled();
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { value: { readText: async () => "a\nb" } }));
  await paste.click();
  await expect.poll(() => messages.filter(Buffer.isBuffer).map((data) => data.subarray(2).toString())).toEqual(["a\rb"]);
});

test("desktop 2FA, clipboard ACKs and exact file targets work on a mocked peer", async (t) => {
  const page = await setup(t);
  const { send, messages } = await socketFor(page, "/remote/123456789");
  send({ type: "auth_required", reason: "tfa_check" });
  await page.getByPlaceholder("Enter 6-digit code").fill("012345");
  await page.getByRole("button", { name: "Verify Code" }).click();
  await expect.poll(() => messages.find((m) => m.type === "auth_2fa")).toEqual({ type: "auth_2fa", code: "012345" });
  send({ ...ready, peer_info: { ...ready.peer_info, displays: [
    { width: 1920, height: 1080, x: 0, y: 0, name: "screen", online: true },
  ] } });
  await expect(page.getByRole("button", { name: "Clipboard", exact: true })).toBeVisible();
  const surface = page.locator("main canvas, main video");
  for (const event of ["pointercancel", "lostpointercapture"]) {
    const pointer = { pointerId: 5, pointerType: "mouse", isPrimary: true, clientX: 140, clientY: 150 };
    await surface.dispatchEvent("pointerdown", { ...pointer, button: 0 });
    await surface.dispatchEvent(event, { ...pointer, button: -1 });
  }
  await expect.poll(() => messages.filter((m) => m.type === "mouse" && m.mask).map((m) => m.mask))
    .toEqual([9, 10, 9, 10]);
  await page.keyboard.down("Control");
  await page.evaluate(() => {
    window.localWrites = [];
    Object.defineProperty(navigator, "clipboard", { value: { writeText: async (text) => window.localWrites.push(text) } });
  });
  send({ type: "clipboard", text: "received" });
  await page.getByRole("button", { name: "Clipboard", exact: true }).click();
  await expect(page.getByText("received", { exact: true })).toBeVisible();
  await expect.poll(() => messages.filter((m) => m.type === "key").map((m) => m.down))
    .toEqual([true, false]);
  await page.keyboard.up("Control");
  expect(await page.evaluate(() => window.localWrites)).toEqual([]);
  await page.getByRole("button", { name: "Copy Locally" }).click();
  await expect.poll(() => page.evaluate(() => window.localWrites)).toEqual(["received"]);
  const autoSync = page.getByLabel("Auto-sync remote copies to local clipboard");
  await expect(autoSync).not.toBeChecked();
  await autoSync.check();
  send({ type: "clipboard", text: "auto-synced" });
  await expect.poll(() => page.evaluate(() => window.localWrites)).toEqual(["received", "auto-synced"]);
  await page.locator("textarea").fill("text");
  await page.getByRole("button", { name: "Push to Remote" }).click();
  await expect(page.getByText("Waiting for confirmation")).toBeVisible();
  await expect(page.getByText("Synced to remote clipboard")).toHaveCount(0);
  send({ type: "clipboard_ack", ok: false, error: "Peer refused clipboard" });
  await expect(page.getByText("Peer refused clipboard")).toBeVisible();
  await page.getByRole("button", { name: "Push to Remote" }).click();
  send({ type: "clipboard_ack", ok: true });
  await expect(page.getByText("Synced to remote clipboard")).toBeVisible();
  await page.getByRole("button", { name: "Files", exact: true }).click();
  send({ type: "file_status", state: "ready" });
  const entry = { entry_type: 4, name: " a\\b ", size: 10, modified_time: 0 };
  send({ type: "file_dir", path: "/dir ", entries: [entry] });
  await page.getByTitle("/dir / a\\b ").click();
  await expect.poll(() => messages.find((m) => m.type === "file_download")?.path).toBe("/dir / a\\b ");
  const job = messages.find((m) => m.type === "file_download");
  // Growing/changing remote file updates totalBytes from authoritative metadata without aborting
  send({ type: "file_download_meta", job_id: job.job_id, file_num: 0, file_size: 16, last_modified: 0 });
  await expect(page.getByText(/Incomplete download/)).toHaveCount(0);
  send({ type: "file_done", job_id: job.job_id, file_num: 0 });
  await expect(page.getByText(/Incomplete download/).first()).toBeVisible();
  await page.getByRole("button", { name: /^Delete:/ }).click();
  await expect(page.getByRole("button", { name: "Confirm", exact: true })).toBeVisible();
  send({ type: "file_dir", path: "/other", entries: [entry] });
  await expect(page.getByRole("button", { name: "Confirm", exact: true })).toHaveCount(0);
  await page.getByRole("button", { name: /^Download:/ }).click();
  send({ type: "closed", reason: "Done" });
  await expect(page.getByText("Remote Session Ended")).toBeVisible();
  expect(await page.evaluate(() => window.dispatchEvent(new Event("beforeunload", { cancelable: true })))).toBe(true);
});

test("closing Files or switching drawers discards canvas drops awaiting a directory", async (t) => {
  const page = await setup(t);
  const { send, messages } = await socketFor(page, "/remote/123456789");
  send(ready);
  const button = (name) => page.getByRole("button", { name, exact: true });
  await expect(button("Files")).toBeVisible();
  const connecting = page.getByText("Establishing encrypted file transfer channel...");
  const drop = async (name) => {
    await page.locator("main").evaluate((surface, name) => {
      const dataTransfer = new DataTransfer();
      dataTransfer.items.add(new File(["contents"], name));
      surface.dispatchEvent(new DragEvent("drop", { bubbles: true, dataTransfer }));
    }, name);
    await expect(connecting).toBeVisible();
  };
  const transfers = [];
  for (const dismiss of ["Close", "Escape", "Clipboard"]) {
    await drop("stale");
    if (dismiss === "Escape") await page.keyboard.press("Escape");
    else await button(dismiss).click();
    await expect(connecting).toHaveCount(0);
    await drop(dismiss);
    send({ type: "file_status", state: "ready" });
    send({ type: "file_dir", path: "/uploads", entries: [] });
    transfers.push(dismiss);
    await expect.poll(() => messages.filter((m) => m.type === "file_upload_start").map((m) => m.file_name))
      .toEqual(transfers);
    send({ type: "file_status", state: "closed", message: "Finished" });
    await expect(page.getByText("Finished", { exact: true })).toBeVisible();
    await button("Close").click();
  }
});

test("file uploads start four at a time, drop cancelled work and refresh once when drained", async (t) => {
  const page = await setup(t);
  const { send, messages } = await socketFor(page, "/remote/123456789");
  const starts = () => messages.filter((m) => m.type === "file_upload_start");
  const refreshes = () => messages.filter((m) => m.type === "file_read_dir");
  send(ready);
  await page.getByRole("button", { name: "Files", exact: true }).click();
  send({ type: "file_status", state: "ready" });
  send({ type: "file_dir", path: "/uploads", entries: [] });
  const input = page.locator('input[type="file"]');
  const file = (i) => ({ name: "file-" + i, mimeType: "text/plain", buffer: Buffer.alloc(0) });
  await input.setInputFiles(Array.from({ length: 68 }, (_, i) => file(i)));
  const cancel = (i) => page.getByRole("button", { name: "Cancel: file-" + i, exact: true });
  await expect(cancel(67)).toBeAttached();
  await expect.poll(() => starts().length).toBe(4);
  await cancel(4).click();
  await cancel(1).click();
  await expect.poll(() => starts().map((m) => m.file_name)).toEqual(["file-0", "file-1", "file-2", "file-3", "file-5"]);
  expect(messages.filter((m) => m.type === "file_cancel").map((m) => m.job_id)).toEqual([starts()[1].job_id]);
  send({ type: "file_error", job_id: starts()[0].job_id, error: "Denied" });
  await expect.poll(() => starts().length).toBe(6);
  send({ type: "file_status", state: "error", message: "Channel lost" });
  await expect(page.getByText("Channel lost")).toBeVisible();
  send({ type: "file_status", state: "ready" });
  send({ type: "file_dir", path: "/new", entries: [] });
  await input.setInputFiles([70, 71, 72, 73, 74].map(file));
  await expect.poll(() => starts().slice(6).map((m) => m.file_name)).toEqual(["file-70", "file-71", "file-72", "file-73"]);
  const finish = async (jobs) => {
    for (const { job_id } of jobs) send({ type: "file_upload_ready", job_id });
    await expect.poll(() => jobs.every(({ job_id }) =>
      messages.some((m) => m.type === "file_upload_finish" && m.job_id === job_id))).toBe(true);
    for (const { job_id } of jobs) send({ type: "file_done", job_id, file_num: 0 });
  };
  await finish(starts().slice(6));
  await expect.poll(() => starts().length).toBe(11);
  expect(refreshes()).toHaveLength(0);
  await finish(starts().slice(10));
  await expect.poll(() => refreshes().map((m) => m.path)).toEqual(["/new"]);
});

test("desktop reports congestion and one recovery, and enabling touchpad picks up the remote cursor", async (t) => {
  const page = await setup(t);
  await page.clock.install();
  const { send, messages } = await socketFor(page, "/remote/123456789");
  send({ ...ready, peer_info: { ...ready.peer_info, displays: [
    { width: 1920, height: 1080, x: 0, y: 0, name: "screen", online: true },
  ] } });
  const toggle = page.getByRole("button", { name: /Switch to mobile touchpad mode/ });
  await expect(toggle).toBeVisible();
  send({ type: "cursor_pos", x: 0, y: 0 });
  await toggle.click();
  const cursor = page.locator('main [aria-hidden="true"][style*="left"]');
  await expect(cursor).toBeVisible();
  const cursorX = () => cursor.evaluate((el) => parseFloat(el.style.left) / el.parentElement.clientWidth);
  await expect.poll(cursorX).toBeLessThan(0.1);
  send({ type: "cursor_pos", x: 960, y: 540 });
  send({ type: "cursor_pos", x: 1919, y: 1079 });
  await expect.poll(cursorX).toBeGreaterThan(0.9);

  await page.evaluate(async () => {
    const { RemoteVideoEngine } = await import("/src/remote/decoder.ts");
    const samples = [[0, 0], [4, 0], [2, 0], [1, 3], [0, 0], [0, 0]];
    RemoteVideoEngine.prototype.takeQosSnapshot = () => {
      const [backlog, dropped] = samples.shift() ?? [0, 0];
      return { backlog, dropped };
    };
  });
  await page.clock.runFor(6500);
  const qos = () => messages.filter((m) => m.type === "client_qos");
  await expect.poll(qos).toEqual([
    { type: "client_qos", backlog: 4, dropped: 0 },
    { type: "client_qos", backlog: 1, dropped: 3 },
    { type: "client_qos", backlog: 0, dropped: 0 },
  ]);
});

test("initial OIDC exchange is single-use even under Strict Mode and persistence failures preserve the current session", async (t) => {
  const page = await setup(t);
  await page.addInitScript(() => {
    const setItem = Storage.prototype.setItem;
    Storage.prototype.setItem = function (name, value) {
      if (value === "rejected") throw new DOMException("blocked", "QuotaExceededError");
      setItem.call(this, name, value);
    };
  });
  const attempts = [];
  await page.route("/api/oidc/web/exchange", async (route) => {
    attempts.push(route.request().postDataJSON());
    await route.fulfill({ json: { access_token: "rejected", user } });
  });
  await page.goto("/devices#oidc_code=initial");
  await expect(page.locator("aside")).toContainText("Alice");
  await expect(page.getByText(/Could not save the session/)).toBeVisible();
  expect(attempts).toEqual([{ code: "initial" }]);
  expect(await page.evaluate((k) => localStorage.getItem(k), key)).toBe("original");
  expect(new URL(page.url()).hash).toBe("");
});

test("disconnect while awaiting a ticket aborts the request and prevents any socket", async (t) => {
  const page = await setup(t);
  await page.addInitScript(() => {
    const fetch = window.fetch;
    window.fetch = (url, options) => {
      if (url !== "/api/console/remote/ticket") return fetch(url, options);
      return new Promise((resolve) => {
        window.ticketSignal = options.signal;
        window.returnTicket = () => resolve(Response.json({ ticket: "late" }));
      });
    };
  });
  let opened = false;
  await page.routeWebSocket("**/api/console/remote/ws?*", () => { opened = true; });
  await page.goto("/remote/123456789");
  await page.waitForFunction(() => Boolean(window.returnTicket));
  await page.getByRole("button", { name: "Cancel", exact: true }).click();
  expect(await page.evaluate(() => {
    window.returnTicket();
    return window.ticketSignal.aborted;
  })).toBe(true);
  await expect(page.getByText("Remote Session Ended")).toBeVisible();
  expect(opened).toBe(false);
});

test("audit rows and details share localized web terminal and file actions", async (t) => {
  const page = await setup(t);
  const actions = [
    ["web_terminal_start", "Web Terminal Start"], ["web_terminal_close", "Web Terminal End"],
    ["web_terminal_error", "Web Terminal Error"], ["web_file_mkdir", "Create Folder"],
    ["web_file_rename", "Rename File or Folder"], ["web_file_remove", "Delete File"],
    ["web_file_rmdir", "Delete Folder"], ["web_file_upload", "Upload File"],
    ["web_file_download", "Download File"],
  ];
  const data = actions.map(([action], index) => ({
    id: index + 1, audit_type: action.startsWith("web_file") ? "file" : "conn", action,
    info: { username: "alice" }, device_id: "123456789", peer_id: "web-console", created_at: 1700000000,
  }));
  await page.route("/api/console/audits?*", (route) => route.fulfill({ json: { data, total: data.length } }));
  await page.goto("/audits");
  for (const [, label] of actions) await expect(page.locator("table").getByText(label, { exact: true })).toBeVisible();
  await page.getByRole("row").filter({ hasText: "Web Terminal Error" }).getByRole("button", { name: "Details" }).click();
  const detail = page.getByRole("dialog");
  await expect(detail.getByText("Web Terminal Error")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(detail).not.toBeVisible();
  await page.getByRole("button", { name: "File Transfer", exact: true }).click();
  await expect(page).toHaveURL(/type=file/);
});

test("audit deep links retain page until the query returns", async (t) => {
  const page = await setup(t);
  const pages = [];
  const { promise, resolve } = Promise.withResolvers();
  await page.route("/api/console/audits?*", async (route) => {
    pages.push(new URL(route.request().url()).searchParams.get("page"));
    await promise;
    await route.fulfill({ json: { data: [], total: 500 } });
  });
  await page.goto("/audits?page=4");
  await expect.poll(() => pages.length).toBeGreaterThan(0);
  expect(new URL(page.url()).searchParams.get("page")).toBe("4");
  resolve();
  await page.waitForLoadState("networkidle");
  expect([...new Set(pages)]).toEqual(["4"]);
  expect(new URL(page.url()).searchParams.get("page")).toBe("4");
});

test("masked webhook edits preserve or explicitly clear secrets and backup credentials require an opt-in", async (t) => {
  const page = await setup(t);
  const payloads = [];
  const exports = [];
  const webhook = { id: 1, name: "test", enabled: true, provider: "generic", has_secret: true,
    events: ["login_success"], url: "https://hooks.example/" };
  await page.route("/api/console/overview", (route) => route.fulfill({ json: { user: { ...user, is_admin: true }, server_info: {} } }));
  await page.route("/api/console/webhooks", (route) => route.fulfill({ json: { data: [webhook] } }));
  await page.route("/api/console/webhooks/1", (route) => {
    payloads.push(route.request().postDataJSON());
    return route.fulfill({ json: webhook });
  });
  await page.route("/api/console/backup/export*", (route) => {
    exports.push(new URL(route.request().url()).search);
    return route.fulfill({ json: {} });
  });
  await page.goto("/system");
  const edit = page.getByRole("button", { name: "Edit", exact: true }).first();
  await expect(page.getByText("Secret configured")).toBeVisible();
  for (const clear of [false, true]) {
    await edit.click();
    const dialog = page.locator("dialog[open]");
    await expect(dialog.locator('input[type="password"]')).toHaveValue("");
    if (clear) await dialog.getByLabel("Clear secret").check();
    await dialog.getByRole("button", { name: "Save Webhook" }).click();
    await expect(dialog).toHaveCount(0);
  }
  expect(payloads[0]).not.toHaveProperty("secret");
  expect(payloads[0]).not.toHaveProperty("clear_secret");
  expect(payloads[1]).not.toHaveProperty("secret");
  expect(payloads[1].clear_secret).toBe(true);
  const exportButton = page.getByRole("button", { name: "Export JSON backup" });
  const include = page.getByLabel(/Include plaintext passwords/);
  await expect(include).not.toBeChecked();
  await exportButton.click();
  await include.check();
  await exportButton.click();
  await expect.poll(() => exports).toEqual(["", "?include_secrets=true"]);
  await expect(include).not.toBeChecked();
});

test("policy rename and permission reset retain custom options exactly", async (t) => {
  const page = await setup(t);
  const payloads = [];
  const policy = { id: 1, name: "policy", note: "", device_count: 0, group_count: 0,
    config_options: { "enable-audio": "Y", custom: "  custom value  ", whitelist: " abc " } };
  await page.route("/api/console/overview", (route) => route.fulfill({ json: { user: { ...user, is_admin: true }, server_info: {} } }));
  await page.route("/api/console/strategies", (route) => route.fulfill({ json: { data: [policy] } }));
  await page.route("/api/console/strategies/1", (route) => {
    payloads.push(route.request().postDataJSON());
    return route.fulfill({ json: policy });
  });
  await page.goto("/strategies");
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.locator("#strategy-upsert-form input").first().fill("new name");
  await page.getByRole("button", { name: "Reset All to Default" }).click();
  await page.getByRole("button", { name: "Save Policy" }).click();
  await expect.poll(() => payloads[0]?.config_options).toEqual({ custom: "  custom value  ", whitelist: " abc " });
  expect(payloads[0].name).toBe("new name");
});

test("a delayed address book detail cannot overwrite a newer selection", async (t) => {
  const page = await setup(t);
  const books = ["First", "Second"].map((name) => ({
    name, guid: name, owner: "alice", owner_id: 1, peer_count: 1, shares: [], rule: 3, is_personal: false,
  }));
  const { promise, resolve } = Promise.withResolvers();
  await page.route("/api/console/address-books", (route) => route.fulfill({ json: { data: books } }));
  await page.route("/api/console/address-books/*/detail", async (route) => {
    const first = route.request().url().includes("/First/");
    if (first) await promise;
    const book = books[first ? 0 : 1];
    return route.fulfill({ json: {
      address_book: book, tags: [],
      peers: [{ id: "123456789", alias: book.name + " peer", hostname: "host", tags: [], platform: "Linux" }],
    } });
  });
  const request = page.waitForRequest("**/address-books/First/detail");
  await page.goto("/address-books?ab=First");
  await request;
  await page.getByRole("button", { name: /Second/ }).click();
  await expect(page.locator("table")).toContainText("Second peer");
  resolve();
  await page.waitForLoadState("networkidle");
  await expect(page.locator("table")).toContainText("Second peer");
  await expect(page.locator("table")).not.toContainText("First peer");
});

test("device controls respect group roles, dialogs show errors and resizing releases overlays", async (t) => {
  const page = await setup(t);
  await page.setViewportSize({ width: 1440, height: 900 });
  const devices = [1, 2].map((id) => ({
    id: "12345678" + id, hostname: "host-" + id, ip: "192.0.2." + id, platform: "Linux", os: "", user_id: id,
    device_group_id: 4, online: true, active_conn_count: 0, status: 1, note: "", username: "",
  }));
  await page.route("/api/console/devices", (route) => route.fulfill({ json: { data: devices } }));
  await page.route("/api/console/groups", (route) => route.fulfill({ json: { data: [
    { name: "group", id: 4, members: [{ user_id: 1, role: "control" }] },
  ] } }));
  await page.route("/api/console/devices/*/shares", (route) => route.fulfill({ status: 400, json: { error: "Share refused" } }));
  await page.goto("/devices");
  const controlled = page.locator("table tbody tr").filter({ hasText: "host-2" });
  await expect(controlled.getByRole("button", { name: "Web Remote Terminal" })).toBeVisible();
  await expect(controlled.getByRole("button", { name: "Create temporary guest share link" })).toHaveCount(0);
  await controlled.locator('button[aria-haspopup="menu"]').click();
  await expect(page.getByRole("menu")).toBeVisible();
  await page.setViewportSize({ width: 1400, height: 900 });
  await expect(page.getByRole("menu")).toHaveCount(0);
  await page.getByRole("button", { name: "Create temporary guest share link" }).click();
  const dialog = page.locator("dialog[open]");
  await expect(dialog).toBeVisible();
  expect((await dialog.boundingBox()).width).toBeLessThanOrEqual(672);
  await dialog.getByRole("button", { name: "Generate Link" }).click();
  await expect(dialog.getByRole("alert")).toContainText("Share refused");
  await page.keyboard.press("Escape");
  await expect(dialog).toHaveCount(0);
  await page.setViewportSize({ width: 390, height: 820 });
  await page.getByRole("button", { name: "Open navigation menu" }).click();
  await expect.poll(() => page.evaluate(() => document.body.style.overflow)).toBe("hidden");
  await page.setViewportSize({ width: 1200, height: 820 });
  await expect.poll(() => page.evaluate(() => document.body.style.overflow)).toBe("");
});

async function mockConsoleEvents(page) {
  await page.clock.install();
  await page.addInitScript(() => {
    const fetch = window.fetch;
    window.streams = 0;
    window.requests = [];
    window.fetch = (url, options) => {
      if (url === "/api/console/events") {
        ++window.streams;
        const stream = new ReadableStream({
          start(controller) {
            window.notify = (kind) => controller.enqueue(new TextEncoder().encode(
              `data: ${JSON.stringify({ kind })}\r\n\r\n`,
            ));
            options.signal.addEventListener("abort", () => controller.close());
          },
        });
        return Promise.resolve(new Response(stream));
      }
      if (url.startsWith("/api/console/")) window.requests.push(url.split("?")[0]);
      return fetch(url, options);
    };
  });
}

test("audit events leave System alone and relay events refresh only signaling and relays", async (t) => {
  const page = await setup(t);
  await mockConsoleEvents(page);
  await page.route("/api/console/overview", (route) => route.fulfill({
    json: { user: { ...user, is_admin: true }, server_info: {} },
  }));
  await page.goto("/system");
  await page.waitForLoadState("networkidle");
  expect(await page.evaluate(() => window.requests)).toEqual(expect.arrayContaining([
    "/api/console/webhooks", "/api/console/oidc/providers", "/api/console/relays",
  ]));
  await page.evaluate(() => { window.requests.length = 0; window.notify("audits"); });
  await page.waitForFunction(() => window.requests.includes("/api/console/overview"));
  await page.evaluate(() => window.notify("relays"));
  await page.waitForFunction(() => window.requests.includes("/api/console/relays"));
  expect(await page.evaluate(() => window.requests)).toEqual([
    "/api/console/overview", "/api/console/overview", "/api/console/signaling/status", "/api/console/relays",
  ]);
});

test("background SSE topics flush immediately on a short tab switch", async (t) => {
  const page = await setup(t);
  await mockConsoleEvents(page);
  await page.goto("/devices");
  await page.waitForLoadState("networkidle");
  await page.evaluate(() => {
    window.requests.length = 0;
    Object.defineProperty(document, "visibilityState", { value: "hidden", configurable: true });
    document.dispatchEvent(new Event("visibilitychange"));
    window.notify("devices");
  });
  await page.clock.runFor(1100);
  expect(await page.evaluate(() => window.requests)).toEqual([]);
  await page.evaluate(() => {
    delete document.visibilityState;
    document.dispatchEvent(new Event("visibilitychange"));
  });
  await expect.poll(() => page.evaluate(() => window.requests)).toContain("/api/console/devices");
});

test("audit ticks replay once after a slow page one load and navigation cancels count probes", async (t) => {
  const page = await setup(t);
  await mockConsoleEvents(page);
  await page.goto("/audits");
  await page.waitForLoadState("networkidle");
  await page.evaluate(() => {
    const fetch = window.fetch;
    window.queries = [];
    window.fetch = (url, options) => {
      if (!url.startsWith("/api/console/audits?")) return fetch(url, options);
      return new Promise((resolve) => {
        window.queries.push({
          signal: options.signal,
          finish: (total) => resolve(Response.json({ data: [], total })),
        });
      });
    };
  });
  const tick = async (name) => {
    await page.route("/api/console/overview", (route) => route.fulfill({
      json: { user: { ...user, display_name: name }, server_info: {} },
    }), { times: 1 });
    await page.evaluate(() => window.notify("audits"));
    await expect(page.locator("aside")).toContainText(name);
  };
  await tick("First");
  await page.waitForFunction(() => window.queries.length === 1);
  await tick("Second");
  await tick("Third");
  expect(await page.evaluate(() => window.queries.map((q) => q.signal.aborted))).toEqual([false]);
  await page.evaluate(() => window.queries[0].finish(500));
  await page.waitForFunction(() => window.queries.length === 2);
  const next = page.getByRole("button", { name: "Next", exact: true });
  await next.click();
  await page.waitForFunction(() => window.queries.length === 3);
  expect(await page.evaluate(() => window.queries[1].signal.aborted)).toBe(true);
  await page.evaluate(() => window.queries[2].finish(500));
  await expect(next).toBeEnabled();
  await tick("Fourth");
  await page.waitForFunction(() => window.queries.length === 4);
  await next.click();
  await page.waitForFunction(() => window.queries.length === 5);
  expect(await page.evaluate(() => window.queries[3].signal.aborted)).toBe(true);
  await page.evaluate(() => { window.queries[4].finish(500); window.queries[3].finish(600); });
  await expect(next).toBeEnabled();
  await expect(page.getByText(/new log entries arrived/)).toHaveCount(0);
});

test("SSE refreshes only dirty topics, replays events during a fetch and keeps the stream open", async (t) => {
  const page = await setup(t);
  await mockConsoleEvents(page);
  await page.goto("/audits");
  await page.waitForFunction(() => window.notify && window.requests.includes("/api/console/audits"));
  await page.waitForLoadState("networkidle");
  const streams = await page.evaluate(() => {
    window.requests.length = 0;
    window.notify("audits");
    return window.streams;
  });
  await page.waitForFunction(() => window.requests.includes("/api/console/audits"));
  expect(await page.evaluate(() => window.requests)).toEqual([
    "/api/console/overview", "/api/console/audits",
  ]);

  const delayed = Promise.withResolvers();
  await page.route("/api/console/devices", async (route) => {
    await delayed.promise;
    await route.fulfill({ json: { data: [] } });
  });
  await page.evaluate(() => {
    window.requests.length = 0;
    window.notify("devices");
    window.notify("conns");
  });
  await page.waitForFunction(() => window.requests.includes("/api/console/devices"));
  await page.evaluate(() => window.notify("audits"));
  await page.clock.runFor(350);
  expect(await page.evaluate(() => window.requests)).toEqual([
    "/api/console/overview", "/api/console/devices", "/api/console/devices/active-conns",
  ]);
  delayed.resolve();
  await page.waitForFunction(() => window.requests.includes("/api/console/audits"));
  await page.waitForLoadState("networkidle");
  expect(await page.evaluate(() => window.streams)).toBe(streams);
  expect(await page.evaluate(() => window.requests.slice(3))).toEqual([
    "/api/console/overview", "/api/console/audits",
  ]);

  // A continuous stream never reaches the quiet period, so the 1s deadline must flush it.
  await page.evaluate(() => {
    window.requests.length = 0;
    window.notify("conns");
    for (let ms = 150; ms < 1000; ms += 150) setTimeout(() => window.notify("conns"), ms);
  });
  await page.clock.runFor(1050);
  expect(await page.evaluate(() => window.requests)).toEqual([
    "/api/console/overview", "/api/console/devices/active-conns",
  ]);
});

const portraitPhone = { width: 390, height: 844 };
const landscapePhone = { width: 844, height: 390 };

async function mobilePeer(t, viewport = portraitPhone, { platform = "Linux", readOnly = false } = {}) {
  const page = await setup(t, "original", { viewport, hasTouch: true, isMobile: true });
  await page.addInitScript(() => localStorage.setItem("rustdeck_theme", "light"));
  const { send, messages } = await socketFor(page, "/remote/123456789");
  send({ ...ready, read_only: readOnly, peer_info: {
    ...ready.peer_info, platform, terminal_supported: true, privacy_mode_supported: true,
    displays: [
      { width: 1920, height: 1080, scale: 1.5, x: 0, y: 0, online: true },
      { width: 1280, height: 720, scale: 1, x: -1280, y: 0, online: true },
    ],
  } });
  const button = (name) => page.getByRole("button", { name, exact: true });
  const pill = button("Remote controls");
  const surface = page.locator("main canvas, main video");
  const sheet = page.getByRole("dialog", { name: "Remote controls" });
  await expect(pill).toBeVisible();
  const cdp = await page.context().newCDPSession(page);
  const touch = (type, ...points) => cdp.send("Input.dispatchTouchEvent", {
    type, touchPoints: points.map(([x, y], id) => ({ x, y, id })),
  });
  return { page, send, messages, button, pill, surface, sheet, touch };
}

test("light console keeps mobile remote badges bright and notifications in the open dialog", async (t) => {
  const { page, pill, sheet, button, send } = await mobilePeer(t);
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await pill.tap();
  await expectBrightInk(button("Disconnect"));
  await button("Privacy mode").tap();
  send({ type: "privacy_mode", state: 2 });
  const toast = sheet.locator("[data-rd-notifications]").getByRole("status");
  await expect(toast).toHaveText("Remote privacy mode enabled");
  await expect(toast).toBeInViewport();
  await page.keyboard.press("Escape");
  await expect(sheet).toHaveCount(0);
  await expect(page.getByText("Remote privacy mode enabled")).toBeVisible();
});

test("portrait direct touch can pinch across the letterbox without sending mouse clicks", async (t) => {
  const { page, button, pill, surface, messages, touch } = await mobilePeer(t);
  await pill.tap();
  await button("Direct touch").tap();
  const screen = await surface.boundingBox();
  expect(screen.y).toBeGreaterThan(150);
  await page.touchscreen.tap(180, 120);
  await touch("touchStart", [160, 200], [160, 400]);
  await touch("touchMove", [160, 80], [160, 480]);
  await touch("touchEnd");
  await expect.poll(async () => (await surface.boundingBox()).width).toBeCloseTo(780, 0);
  expect(messages.filter((m) => m.type === "mouse")).toEqual([]);
});

test("mobile portrait deck shares the stage, real cursor hotspot, tap deadzone and pinch focus", async (t) => {
  const { page, send, messages, button, surface, touch } = await mobilePeer(t);
  const main = page.locator("main");
  const pad = page.getByRole("group", { name: "Move pointer" });
  // Portrait starts with a compact bottom dock so the video stage gets almost the whole screen.
  await expect(pad).toHaveCount(0);
  expect((await main.boundingBox()).height).toBeGreaterThan(750);
  for (const label of ["Left click", "Right click", "Keyboard", "Show touchpad"]) {
    expect((await button(label).boundingBox()).height).toBeGreaterThanOrEqual(44);
  }

  // Touching the empty letterbox space below the 16:9 video in <main> drives the touchpad cleanly.
  const cursor = page.locator('main [aria-hidden="true"][style*="left"]');
  await expect(cursor.locator("svg")).toBeVisible();
  const packet = Buffer.alloc(17 + 32 * 32 * 4, 255);
  packet[0] = 2;
  packet.writeInt16LE(4, 1);
  packet.writeInt16LE(8, 3);
  packet.writeUInt16LE(32, 5);
  packet.writeUInt16LE(32, 7);
  packet.writeBigUInt64LE(1234567890123456789n, 9);
  send(packet);
  send({ type: "cursor_pos", x: 640, y: 360 });
  const image = cursor.locator("img");
  await expect(image).toHaveAttribute("src", /^data:image\/png;base64,/);
  await expect(image).toHaveCSS("margin-left", "-2.75px");
  await expect(image).toHaveCSS("margin-top", "-5.5px");
  await expect(image).toHaveCSS("width", "22px");
  send({ type: "cursor_id", id: "999" });
  await expect(cursor.locator("svg")).toBeVisible();
  send({ type: "cursor_id", id: "1234567890123456789" });
  await expect(image).toBeVisible();

  const mouse = () => messages.filter((m) => m.type === "mouse");
  await touch("touchStart", [180, 620]);
  await touch("touchMove", [184, 625]);
  await touch("touchEnd");
  await expect.poll(() => mouse().map(({ mask, x, y }) => [mask, x, y]))
    .toEqual([[0, 640, 360], [9, 640, 360], [10, 640, 360]]);

  // Expanding the dedicated touchpad stays compact (~176px) while <main> keeps >540px of room
  // and the floating pill stays strictly above the expanded touchpad without overlapping it.
  await button("Show touchpad").tap();
  await expect(pad).toBeVisible();
  const mainExpanded = await main.boundingBox();
  const padBox = await pad.boundingBox();
  const pillExpanded = await page.getByRole("button", { name: "Remote controls" }).boundingBox();
  expect(mainExpanded.height).toBeGreaterThan(540);
  expect(padBox.height).toBeLessThan(210);
  expect(pillExpanded.y + pillExpanded.height).toBeLessThanOrEqual(mainExpanded.height);
  const screen = await surface.boundingBox();
  expect(screen.width).toBeCloseTo(390, 1);
  expect(screen.height).toBeCloseTo(390 * 9 / 16, 1);
  expect(padBox.y).toBeGreaterThanOrEqual(mainExpanded.height);

  await button("Left click").tap();
  await button("Right click").tap();
  await expect.poll(() => mouse().filter((m) => m.mask).map((m) => m.mask)).toEqual([9, 10, 9, 10, 17, 18]);

  const pinchY = screen.y + screen.height / 2;
  await touch("touchStart", [100, pinchY], [200, pinchY]);
  await touch("touchMove", [80, pinchY + 10], [280, pinchY + 10]);
  await expect.poll(async () => (await surface.boundingBox()).width).toBeCloseTo(780, 0);
  const first = await surface.boundingBox();
  expect(first.x).toBeCloseTo(-120, 0);
  // Zoomed height expands freely inside the full flex-1 viewport instead of a 219px slit.
  expect(first.height).toBeGreaterThan(430);
  await touch("touchMove", [120, pinchY + 20], [320, pinchY + 20]);
  await touch("touchEnd");
  await expect.poll(async () => (await surface.boundingBox()).x).toBeCloseTo(-80, 0);
  expect((await image.boundingBox()).width).toBeCloseTo(22, 1);
  expect((await image.boundingBox()).x).toBeCloseTo(-80 + 780 * 640 / 1279 - 2.75, 0);
  const padMidY = padBox.y + padBox.height / 2;
  await touch("touchStart", [65, padMidY]);
  await touch("touchMove", [320, padMidY]);
  await touch("touchEnd");
  await expect.poll(async () => (await surface.boundingBox()).x).toBeLessThan(-260);
  expect((await cursor.boundingBox()).x).toBeLessThanOrEqual(390);
  await expect.poll(() => mouse().at(-1).x).toBe(1279);
  await touch("touchStart", [160, padMidY]);
  await expect(cursor.locator("span")).toBeVisible();
  await expect.poll(() => mouse().at(-1).mask).toBe(9);
  await expectBrightInk(pad);
  const beforeResize = await surface.boundingBox();
  send({ type: "display_changed", display: {
    display: 0, width: 1600, height: 1200, x: 0, y: 0, cursor_embedded: false,
  } });
  await expect.poll(async () => (await surface.boundingBox()).height).toBeCloseTo(585, 0);
  expect((await surface.boundingBox()).x).toBeCloseTo(beforeResize.x, 0);
  await expect(cursor.locator("span")).toBeVisible();
  expect(mouse().at(-1).mask).toBe(9);
  await touch("touchEnd");
  await expect(cursor.locator("span")).toHaveCount(0);
  await expect.poll(() => mouse().at(-1).mask).toBe(10);
  await button("Reset zoom").tap();
  await expect.poll(async () => (await surface.boundingBox()).width).toBeCloseTo(390, 1);
  await button("Collapse touchpad").tap();
  await expect(pad).toHaveCount(0);
  await page.setViewportSize(landscapePhone);
  await expect(page.getByRole("button", { name: "Remote controls" })).toBeVisible();
  await expect.poll(async () => (await surface.boundingBox()).height).toBeCloseTo(390, 0);
});

test("mobile pill snaps to an edge, opens scoped tools and requires disconnect confirmation", async (t) => {
  const { page, button, pill, sheet, touch, messages } = await mobilePeer(t, { width: 360, height: 780 });
  const box = await pill.boundingBox();
  expect(box.x).toBeLessThan(12);
  await touch("touchStart", [box.x + 20, box.y + 20]);
  await touch("touchMove", [210, 400]);
  await touch("touchMove", [300, 510]);
  await touch("touchEnd");
  await expect.poll(async () => (await pill.boundingBox()).x).toBeGreaterThan(290);
  await expect(sheet).toHaveCount(0);
  await pill.tap();
  await expect(sheet).toBeVisible();
  expect(await sheet.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  for (const name of ["Win", "Alt+Tab", "Ctrl+Alt+Del", "Ctrl+Shift+Esc", "Lock screen",
    "Remote Terminal", "Clipboard", "Files", "Privacy mode", "Display 2 (1280×720)", "Refresh Video Frame"]) {
    await expect(button(name)).toBeVisible();
  }
  await expect(sheet.getByText("Connection & Browser Diagnostics")).toBeVisible();
  await button("Best").tap();
  await expect.poll(() => messages.some((m) => m.type === "set_quality" && m.quality === "best")).toBe(true);
  await button("Alt+Tab").tap();
  await expect.poll(() => messages.filter((m) => m.type === "key").map((m) => m.control_key)).toEqual([1, 31, 31, 1]);
  await pill.tap();
  await button("Disconnect").tap();
  await expect(button("Tap again to disconnect")).toBeVisible();
  expect(messages.some((m) => m.type === "disconnect")).toBe(false);
  await button("Tap again to disconnect").tap();
  await expect(page.getByText("Remote Session Ended")).toBeVisible();
  await expect.poll(() => messages.filter((m) => m.type === "disconnect").length).toBe(1);
});

test("mobile live keyboard commits text, IME and hotkeys once, batch waits, and drawer inputs stay 16px", async (t) => {
  const { page, button, pill, messages, send } = await mobilePeer(t);
  await button("Keyboard").tap();
  const live = page.getByRole("textbox", { name: "Type to send immediately" });
  await expect(live).toBeFocused();
  await expect(live).toHaveCSS("font-size", "16px");
  await live.evaluate((el) => { el.setSelectionRange(0, 0); el.click(); });
  await expect.poll(() => live.evaluate((el) => [el.selectionStart, el.selectionEnd])).toEqual([1, 1]);
  await page.keyboard.type("hi");
  await page.keyboard.press("Backspace");
  await page.keyboard.press("Enter");
  await live.evaluate((el) => {
    el.dispatchEvent(new InputEvent("beforeinput", { bubbles: true, cancelable: true, inputType: "deleteContentBackward" }));
    el.dispatchEvent(new CompositionEvent("compositionstart", { bubbles: true }));
    el.dispatchEvent(new InputEvent("input", { bubbles: true, data: "你", isComposing: true }));
    el.dispatchEvent(new CompositionEvent("compositionend", { bubbles: true, data: "你好" }));
    el.dispatchEvent(new InputEvent("input", { bubbles: true, inputType: "insertFromComposition", data: "你好" }));
  });
  const keys = () => messages.filter((m) => m.type === "key");
  await expect.poll(() => keys().map((m) => m.seq || m.control_key)).toEqual(["h", "i", 2, 2, 27, 27, 2, 2, "你好"]);
  await button("Ctrl").tap();
  await page.keyboard.type("a");
  await expect.poll(() => keys().slice(-4).map((m) => [m.control_key || m.chr, m.down]))
    .toEqual([[4, true], [97, true], [97, false], [4, false]]);
  await expect(button("Ctrl")).toHaveAttribute("aria-pressed", "false");
  await button("Batch").tap();
  const batch = page.locator("textarea");
  await expect(batch).toHaveCSS("font-size", "16px");
  await batch.fill("echo hello\necho world");
  expect(keys()).toHaveLength(13);
  await button("Send").tap();
  await expect.poll(() => keys().at(-1).seq).toBe("echo hello\necho world");
  await button("Close").tap();
  await pill.tap();
  await button("Clipboard").tap();
  await expect(page.locator("textarea")).toHaveCSS("font-size", "16px");
  await expect(page.getByText("Bidirectional Text Clipboard")).toBeVisible();
  const drawer = page.getByRole("complementary");
  expect((await drawer.boundingBox()).width).toBeCloseTo(374, 0);
  await drawer.getByRole("button", { name: "Close" }).tap();
  await pill.tap();
  await button("Files").tap();
  await expect(page.getByText("Streaming File Transfer")).toBeVisible();
  expect((await drawer.boundingBox()).width).toBeCloseTo(374, 0);
  send({ type: "file_status", state: "ready" });
  send({ type: "file_dir", path: "/home", entries: [] });
  await button("Edit path").tap();
  await expect(drawer.getByRole("textbox")).toHaveCSS("font-size", "16px");
});

test("mobile landscape authentication fits below the header and keeps form fields at 16px", async (t) => {
  const page = await setup(t, "original", { viewport: landscapePhone, hasTouch: true, isMobile: true });
  const { send } = await socketFor(page, "/remote/123456789");
  send({ type: "auth_required", reason: "password_needed" });
  const password = page.getByPlaceholder("Enter the password configured in RustDesk on this device");
  await expect(password).toHaveCSS("font-size", "16px");
  const heading = page.getByRole("heading", { name: "Password Required" });
  await heading.scrollIntoViewIfNeeded();
  expect((await heading.boundingBox()).y).toBeGreaterThanOrEqual(44);
  send({ type: "auth_required", reason: "tfa_check" });
  await expect(page.getByPlaceholder("Enter 6-digit code")).toHaveCSS("font-size", "16px");
});

test("mobile landscape stays immersive across rotation and direct touch supports right-click, scrolling and pinch", async (t) => {
  const { page, button, pill, surface, sheet, touch, messages } = await mobilePeer(t, landscapePhone, { platform: "macOS" });
  const pad = page.getByRole("group", { name: "Move pointer" });
  await expect(pad).toHaveCount(0);
  await expect(page.getByRole("textbox")).toHaveCount(0);
  await expect.poll(async () => (await surface.boundingBox()).height).toBeCloseTo(390, 1);
  await page.setViewportSize(portraitPhone);
  await expect(button("Show touchpad")).toBeVisible();
  await button("Show touchpad").tap();
  await expect(pad).toBeVisible();
  await page.setViewportSize(landscapePhone);
  await expect(pad).toHaveCount(0);
  await expect(button("Show touchpad")).toHaveCount(0);
  await pill.tap();
  for (const name of ["Cmd+Space", "Cmd+Tab", "Cmd+Opt+Esc", "Lock screen"]) await expect(button(name)).toBeVisible();
  expect(await sheet.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
  await button("Direct touch").tap();
  await page.touchscreen.tap(422, 195);
  const mouse = () => messages.filter((m) => m.type === "mouse");
  await expect.poll(() => mouse().map(({ mask, x, y }) => [mask, x, y]))
    .toEqual([[0, 960, 540], [9, 960, 540], [10, 960, 540]]);
  await touch("touchStart", [320, 150]);
  await expect.poll(() => mouse().at(-1).mask).toBe(18);
  await touch("touchEnd");
  await touch("touchStart", [300, 100], [400, 100]);
  await touch("touchMove", [340, 170], [440, 170]);
  await touch("touchEnd");
  await expect.poll(() => mouse().at(-1).mask).toBe(3);
  await touch("touchStart", [300, 100], [400, 100]);
  await touch("touchMove", [220, 100], [480, 100]);
  await touch("touchEnd");
  await expect.poll(async () => (await surface.boundingBox()).width).toBeGreaterThan(1500);
  expect(mouse().filter((m) => m.mask === 9)).toHaveLength(1);
  await pill.tap();
  await button("Keyboard").tap();
  await expect(page.getByRole("textbox")).toBeFocused();
  await expect(page.getByRole("textbox")).toHaveCSS("font-size", "16px");
});

test("mobile view-only native scale pans with one finger without sending mouse or key commands", async (t) => {
  const { page, button, pill, surface, touch, messages } = await mobilePeer(t, landscapePhone, { readOnly: true });
  await pill.tap();
  await expectBrightInk(button("Disconnect"));
  await expectBrightInk(page.getByText("View-Only", { exact: true }));
  await expect(button("Keyboard")).toHaveCount(0);
  await expect(button("Files")).toHaveCount(0);
  await button("1:1 Native").tap();
  await expect.poll(async () => (await surface.boundingBox()).width).toBeCloseTo(1920, 0);
  const box = await surface.boundingBox();
  await touch("touchStart", [200, 130]);
  await touch("touchMove", [270, 160]);
  await touch("touchEnd");
  await expect.poll(async () => (await surface.boundingBox()).x).toBeCloseTo(box.x + 70, 0);
  expect(messages.filter((m) => m.type === "mouse" || m.type === "key")).toEqual([]);
});
