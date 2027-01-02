// Mocked browser tests for mobile portrait/landscape remote controls, gestures and keyboard.
import { test } from "node:test";
import { expect } from "@playwright/test";
import { createBrowserHarness, expectBrightInk, ready, socketFor } from "./browserHarness.mjs";

const { setup } = createBrowserHarness();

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
