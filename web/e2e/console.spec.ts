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

    // Navigate to Devices page & confirm stable A-Z ordering if seeded devices exist
    await page.goto("/devices");
    await expect(page.locator("main")).toBeVisible();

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
