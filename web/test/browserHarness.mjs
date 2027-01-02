// Shared Playwright + Vite dev-server harness for mocked console/remote/mobile browser tests.
import { after, before } from "node:test";
import { fileURLToPath } from "node:url";
import { chromium, expect } from "@playwright/test";
import { createServer } from "vite";

export const key = "rd_console_token";
export const user = { id: 1, name: "alice", display_name: "Alice", is_admin: false };
export const ready = {
  type: "ready", transport: "relay",
  peer_info: { platform: "Linux", hostname: "lab", displays: [], current_display: 0, encoding: {} },
};

export function createBrowserHarness() {
  let server, browser, baseURL;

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

  return { setup, getBaseURL: () => baseURL };
}

export async function socketFor(page, path, join) {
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
export async function expectBrightInk(locator) {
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

export async function mockConsoleEvents(page) {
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
