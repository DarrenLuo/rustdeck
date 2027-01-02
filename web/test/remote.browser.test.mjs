// Mocked browser tests for desktop Web Remote, terminal, audio, watermark and file transfers.
import { test } from "node:test";
import { expect } from "@playwright/test";
import { createBrowserHarness, expectBrightInk, ready, socketFor } from "./browserHarness.mjs";

const { setup } = createBrowserHarness();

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
