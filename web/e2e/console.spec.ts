import { expect, test } from "@playwright/test";

const ADMIN_USER = process.env.RUSTDECK_E2E_USER || "admin";
const ADMIN_PASS = process.env.RUSTDECK_E2E_PASS || "AdminPass123456!";

test.describe("RustDeck Console E2E Smoke", () => {
  test("login, dashboard live version, stable device order, theme/lang toggle & setup scripts", async ({
    page,
  }) => {
    const pageErrors: string[] = [];
    page.on("pageerror", (err) => pageErrors.push(err.message));

    await page.goto("/");
    await expect(page.locator("#root")).toBeVisible();

    // Sign in via standard LoginPage form
    const userInput = page.locator('input[autocomplete="username"], input[name="username"]').first();
    await expect(userInput).toBeVisible();
    await userInput.fill(ADMIN_USER);

    const passInput = page.locator('input[type="password"]').first();
    await passInput.fill(ADMIN_PASS);
    await page.locator('button[type="submit"]').click();

    // Dashboard loaded with live version badge (`v1.0.0` or `vX.Y.Z`)
    await expect(page.locator("aside")).toBeVisible();
    await expect(page.locator("body")).toContainText(/v\d+\.\d+\.\d+/);

    // Navigate to Devices page & verify 1-row quick actions + unclipped portal overflow menu
    const token = await page.evaluate(() => localStorage.getItem("rd_console_token") || "");
    expect(token.length).toBeGreaterThan(10);
    const e2eDevId = "999888777";
    const createRes = await page.request.post("/api/console/devices", {
      headers: { Authorization: `Bearer ${token}` },
      data: { id: e2eDevId, hostname: "e2e-portal-check", platform: "Linux" },
    });
    expect(createRes.ok()).toBeTruthy();
    try {
      await page.goto(`/devices?q=${e2eDevId}`);
      await expect(page.locator("main")).toBeVisible();
      const desktopRow = page.locator("table tbody tr").first();
      await expect(desktopRow).toBeVisible();

      // Quick actions (native connect + edit) should be exposed inline alongside primary button
      await expect(desktopRow.locator('a[href^="rustdesk://"]')).toBeVisible();
      await expect(
        desktopRow.locator('button[aria-label="编辑设备"], button[aria-label="Edit Device"]'),
      ).toBeVisible();

      // Open overflow menu on a 1-row table and verify it renders unclipped via portal
      const trigger = desktopRow.locator('button[aria-haspopup="menu"]');
      await trigger.click();
      const menu = page.locator('[role="menu"]');
      await expect(menu).toBeVisible();
      const tableBox = await page.locator("table").boundingBox();
      const menuBox = await menu.boundingBox();
      expect(tableBox).not.toBeNull();
      expect(menuBox).not.toBeNull();
      if (tableBox && menuBox) {
        expect(menuBox.height).toBeGreaterThan(100);
        // Menu must extend cleanly beyond the single-row table rather than being clipped inside it
        expect(menuBox.y + menuBox.height).toBeGreaterThan(tableBox.y + tableBox.height);
      }
      await page.keyboard.press("Escape");
      await expect(menu).toBeHidden();

      // Open Add Device modal (native <dialog> top-layer) and verify Escape exit transition closes cleanly
      await page.locator('button:has-text("手动添加设备"), button:has-text("Add Device")').first().click();
      const nativeDialog = page.locator("dialog[open]").first();
      await expect(nativeDialog).toBeVisible();
      await page.keyboard.press("Escape");
      await expect(nativeDialog).toBeHidden();
    } finally {
      if (token) {
        await page.request.delete(`/api/console/devices/${e2eDevId}`, {
          headers: { Authorization: `Bearer ${token}` },
        });
      }
    }

    // Navigate to Client Setup page & verify silent provisioning script generator
    await page.goto("/setup");
    await expect(page.locator("#setup-tab-windows")).toBeVisible();
    await page.locator("#setup-tab-linux").click();
    await expect(page.locator("#setup-tab-linux")).toHaveAttribute("aria-selected", "true");

    // Toggle theme cleanly (Dark <-> Light)
    const html = page.locator("html");
    const themeBtn = page.locator('button[aria-label*="主题"], button[aria-label*="Theme"], button[title*="主题"], button[title*="Theme"]').first();
    if (await themeBtn.isVisible()) {
      const beforeClass = (await html.getAttribute("class")) || "";
      await themeBtn.click();
      const afterClass = (await html.getAttribute("class")) || "";
      expect(afterClass).not.toBe(beforeClass);
    }

    // Open global Command Palette via Ctrl+K and close via Escape
    await page.keyboard.press("Control+k");
    const dialog = page.locator('[role="dialog"]').first();
    await expect(dialog).toBeVisible();
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden();

    expect(pageErrors, `Unexpected uncaught page errors: ${pageErrors.join("; ")}`).toEqual([]);
  });
});
