/** Amounts that must be refused, and a payment pressed more than once. */
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { OWN, SITE } from "../../playwright.config.ts";
import { stub } from "../stub.ts";
import { expect, test } from "./fixtures.ts";

const credits = (page: Page) => page.locator("#credits");
const press = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).click();

async function open(page: Page): Promise<void> {
  await page.goto(`${SITE}#/practise`);
  await expect(page.getByRole("button", { name: "Create payment" })).toBeVisible();
}

for (const typed of ["", "0", "-5000", "12,5", "1.5", "25000.00", "1e5", "99999999999"]) {
  test(`the amount "${typed}" is refused`, async ({ page }) => {
    await open(page);
    await page.getByLabel("Amount").fill(typed);
    await press(page, "Create payment");
    await expect(page.locator(".error")).toContainText("Enter a whole number");
    await expect(page.getByLabel("Amount")).toHaveAttribute("aria-invalid", "true");
    await expect(page.getByText("No payments yet")).toBeVisible();
  });
}

test("the largest amount is taken, and one rupiah more is refused", async ({ page }) => {
  await open(page);
  await page.getByLabel("Amount").fill("10.000.001");
  await press(page, "Create payment");
  await expect(page.locator(".alert")).toContainText("Exceeds Transaction Amount Limit", { ignoreCase: true });
  await expect(page.getByText("No payments yet")).toBeVisible();
  await page.getByLabel("Amount").fill("10.000.000");
  await press(page, "Create payment");
  await expect(page.locator(".phone")).toContainText("10.000.000");
  await press(page, "Pay");
  await expect(credits(page)).toHaveText("1");
});

for (const [product, action] of [["QRIS", "Pay"], ["Virtual account", "Pay"], ["E-wallet", "Approve"], ["Transfer", "Complete"]]) {
  test(`${product}: a double click pays once`, async ({ page }) => {
    await open(page);
    await page.getByRole("radio", { name: product }).click();
    await press(page, "Create payment");
    await page.getByRole("button", { name: action, exact: true }).dblclick();
    await expect(page.locator("#payment-status")).toHaveText("Success");
    await expect(credits(page)).toHaveText("1");
    await expect(page.locator(".log summary", { hasText: "Latih to your app" })).toHaveCount(1);
  });
}

test("a bad amount for a virtual account that takes any amount is refused, not ignored", async ({ page }) => {
  // A server of its own: another test resets the shared one.
  const port = OWN + test.info().parallelIndex;
  const server = stub(fileURLToPath(new URL("../../dist-local", import.meta.url)), port, "/", "local");
  await page.route("**/_latih/view", async (route) => {
    const response = await route.fetch();
    const view = await response.json();
    for (const payment of view.payments) if (payment.product === "va") payment.details.trx_type = "O";
    await route.fulfill({ response, json: view });
  });
  const paid: { amount?: string }[] = [];
  page.on("request", (request) => {
    const body = request.url().endsWith("/command") ? request.postDataJSON() : {};
    if (body.action === "pay") paid.push(body);
  });
  await page.goto(`http://127.0.0.1:${port}/#/practise`);
  await page.locator('[data-k="product-va"]').click();
  await page.locator('[data-k="create"]').click();
  const amount = page.getByLabel("Amount to pay");
  for (const typed of ["abc", "0", "1.5"]) {
    await amount.fill(typed);
    await page.locator('[data-k="act-pay"]').click();
    await expect(page.locator(".phone .error")).toContainText("Enter a whole number");
    await expect(page.locator("#announcer")).toContainText("Enter a whole number");
    await expect(amount).toBeFocused();
  }
  expect(paid).toEqual([]);
  await amount.fill("25.000");
  await page.locator('[data-k="act-pay"]').click();
  await expect.poll(() => paid.map((command) => command.amount)).toEqual(["25000.00"]);
  await page.unrouteAll({ behavior: "wait" });
  await page.goto("about:blank");
  server.closeAllConnections();
  server.close();
});
