// Mocked browser tests for console auth, OIDC, setup, fleet, audits, overlays and SSE.
import { test } from "node:test";
import { expect } from "@playwright/test";
import { createBrowserHarness, key, mockConsoleEvents, user } from "./browserHarness.mjs";

const { setup, getBaseURL } = createBrowserHarness();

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
    await expect(page).toHaveURL(new URL("/share", getBaseURL()).href);
  }
  const reloadInfo = page.waitForRequest("**/api/public/share/info");
  await page.reload();
  const reloadedReq = await reloadInfo;
  expect(reloadedReq.postDataJSON()).toEqual({ token: "ticket-a" });
  await expect(page).toHaveURL(new URL("/share", getBaseURL()).href);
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
  await expect(page.locator("dialog[open]")).toBeVisible();
  await page.setViewportSize({ width: 1200, height: 820 });
  await expect(page.locator("dialog[open]")).toHaveCount(0);
});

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
