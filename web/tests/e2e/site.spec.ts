import type { Page } from "@playwright/test";
import { SITE } from "../../playwright.config.ts";
import { expect, test } from "./fixtures.ts";

async function open(page: Page): Promise<void> {
  await page.goto(`${SITE}#/practise`);
  await expect(page.getByRole("button", { name: "Create payment" })).toBeVisible();
}

const credits = (page: Page) => page.locator("#credits");
const status = (page: Page) => page.locator("#payment-status");
const sent = (page: Page) => page.locator(".log summary", { hasText: "Latih to your app" });
const press = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).click();

test("home shows the working demo", async ({ page }) => {
  await page.goto(SITE);
  await expect(page.getByRole("img", { name: /QR code/ })).toBeVisible();
  await expect(page.getByText("Simulator. No real money moves.")).toBeVisible();
  await press(page, "Pay");
  await expect(page.locator(".outcome")).toContainText("Times credited: 1");
  await expect(page.locator(".outcome")).toContainText("200");
  await expect(page.locator(".outcome")).toContainText("Success");
  await expect(page.locator(".outcome")).toContainText("X-SIGNATURE");
});

for (const [product, action] of [["QRIS", "Pay"], ["Virtual account", "Pay"], ["E-wallet", "Approve"], ["Transfer", "Complete"]]) {
  test(`${product}: create, pay, one credit`, async ({ page }) => {
    await open(page);
    await page.getByRole("radio", { name: product }).click();
    await press(page, "Create payment");
    await press(page, action);
    await expect(status(page)).toHaveText("Success");
    await expect(credits(page)).toHaveText("1");
    await expect(sent(page).last()).toContainText("Succeeded");
    await sent(page).last().click();
    const entry = page.locator(".log details[open]");
    await expect(entry).toContainText("X-SIGNATURE");
    await expect(entry).toContainText("String to sign");
    await expect(entry.getByRole("button", { name: "Copy as curl" })).toBeVisible();
  });
}

test("a virtual account bill held by the app", async ({ page }) => {
  await open(page);
  await page.getByRole("radio", { name: "Virtual account" }).click();
  await press(page, "Ask for the bill");
  await expect(page.locator(".phone")).toContainText("Latih Demo Customer");
  await press(page, "Pay");
  await expect(status(page)).toHaveText("Success");
  await expect(credits(page)).toHaveText("1");
});

test("the e-wallet approval page keeps the demo", async ({ page }) => {
  await open(page);
  await page.getByRole("radio", { name: "E-wallet" }).click();
  await press(page, "Create payment");
  await page.getByRole("link", { name: "Open the pay page" }).click();
  await expect(page).toHaveURL(/\/latih\/pay\/\w+$/);
  await press(page, "Approve");
  await expect(page.locator(".phone")).toContainText("Success");
  await page.getByRole("link", { name: "Back to practise" }).click();
  await expect(credits(page)).toHaveText("1");
});

test("a pay page opened afresh says the payment is not here", async ({ page }) => {
  const errors: string[] = [];
  page.on("console", (m) => errors.push(m.text()));
  // GitHub Pages answers 404 with the page, which the console reports.
  page.removeAllListeners("console");
  await page.goto(`${SITE}pay/unknown`);
  await expect(page.getByText("This payment is not here.")).toBeVisible();
});

/** Each wrong callback, and what the shop then has. */
const FAULTS: [label: string, credits: number, outcome: string][] = [
  ["Signed with the wrong key", 0, "Failed 401"],
  ["No signature", 0, "Failed 401"],
  ["Empty signature", 0, "Failed 401"],
  ["Amount changed after signing", 0, "Failed 401"],
  ["Signed for another path", 0, "Failed 401"],
  ["Wrong amount, validly signed", 0, "Failed 404"],
  ["Says not paid", 0, "Succeeded 200"],
  ["Sent twice, same ID", 1, "Succeeded 200"],
  ["Sent twice, new ID", 1, "Succeeded 200"],
  ["Five at once", 1, "Succeeded 200"],
  ["Out of order", 1, "Succeeded 200"],
  ["Never sent", 0, "Dropped"],
];

for (const [label, expected, outcome] of FAULTS) {
  test(`wrong callback: ${label}`, async ({ page }) => {
    await open(page);
    await press(page, "Create payment");
    await page.getByLabel("Next callback").selectOption({ label });
    await press(page, "Pay");
    await expect(sent(page).last()).toContainText(outcome);
    await expect(credits(page)).toHaveText(String(expected));
  });
}

test("wrong callback: A minute late", async ({ page }) => {
  await open(page);
  await press(page, "Create payment");
  await page.getByLabel("Next callback").selectOption({ label: "A minute late" });
  await press(page, "Pay");
  await expect(credits(page)).toHaveText("0");
  await press(page, "+1 minute");
  await expect(credits(page)).toHaveText("1");
});

test("wrong callback: a token the shop never issued, in HMAC mode", async ({ page }) => {
  await open(page);
  await page.getByRole("radio", { name: "HMAC" }).click();
  await press(page, "Create payment");
  await page.getByLabel("Next callback").selectOption({ label: "Token you never issued (HMAC only)" });
  await press(page, "Pay");
  await expect(sent(page).last()).toContainText("Failed 401");
  await expect(credits(page)).toHaveText("0");
});

test("the shop's bug credits a forgery and a repeat", async ({ page }) => {
  await open(page);
  await page.getByLabel("Turn on the shop's bug").check();
  for (const [label, expected, warning] of [
    ["Signed with the wrong key", "1", "should have been refused"],
    ["Sent twice, same ID", "2", "Credited more than once"],
  ]) {
    await press(page, "Create payment");
    await page.getByLabel("Next callback").selectOption({ label });
    await press(page, "Pay");
    await expect(credits(page)).toHaveText(expected);
    await expect(page.locator(".shop")).toContainText(warning);
  }
});

test("expire, next reply, clock and reset", async ({ page }) => {
  await open(page);
  await press(page, "Create payment");
  await press(page, "Expire");
  await expect(status(page)).toHaveText("Expired");
  await page.getByLabel("Next reply to your app").selectOption({ label: "500 error" });
  await press(page, "Create payment");
  await expect(page.locator(".alert")).toContainText("That did not work");
  await expect(page.locator("#announcer")).toContainText("That did not work");
  await press(page, "Reset");
  await expect(page.getByText("No payments yet")).toBeVisible();
});
