/** Every screen in both languages and themes, by keyboard, and at each width. */
import type { Page } from "@playwright/test";
import { HOSTED, LOCAL, SITE } from "../../playwright.config.ts";
import { accessible, expect, noSidewaysScroll, test } from "./fixtures.ts";

/** A payment on screen and an open log entry, so that the page is full. */
async function fill(page: Page): Promise<void> {
  await page.locator('[data-k="create"]').click();
  await page.locator('[data-k="act-pay"]').first().click();
  await page.locator(".log summary").last().click();
}

type Screen = { name: string; url: string; ready: (page: Page) => Promise<void> };

const open = (selector: string) => async (page: Page) => {
  await expect(page.locator(selector).first()).toBeVisible();
};

const SCREENS: Screen[] = [
  { name: "home", url: SITE, ready: open(".phone .qr") },
  {
    name: "practise",
    url: `${SITE}#/practise`,
    ready: async (page) => {
      await open('[data-k="create"]')(page);
      await fill(page);
    },
  },
  {
    name: "practise-va",
    url: `${SITE}#/practise`,
    ready: async (page) => {
      await page.locator('[data-k="product-va"]').click();
      await page.locator('[data-k="create"]').click();
      await open(".account")(page);
    },
  },
  {
    name: "practise-transfer",
    url: `${SITE}#/practise`,
    ready: async (page) => {
      await page.locator('[data-k="product-transfer"]').click();
      await page.locator('[data-k="create"]').click();
      await page.locator('[data-k="act-complete"]').click();
      await page.locator(".log summary").last().click();
    },
  },
  {
    name: "checker",
    url: `${SITE}#/check`,
    ready: async (page) => {
      await page.locator('[data-k="example"]').click();
      await expect(page.locator('[data-k="request"]')).not.toBeEmpty();
      await page.locator('[data-k="check"]').click();
      await open("#signed")(page);
    },
  },
  {
    name: "pay",
    url: `${SITE}#/practise`,
    ready: async (page) => {
      await page.locator('[data-k="product-debit"]').click();
      await page.locator('[data-k="create"]').click();
      await page.locator('[data-k="pay-page"]').click();
      await open('[data-k="act-approve"]')(page);
    },
  },
  { name: "library", url: `${SITE}#/library`, ready: open("pre.sample") },
  { name: "local-empty", url: LOCAL, ready: open(".empty") },
  { name: "local-connect", url: `${LOCAL}#/connect`, ready: open('[data-k="copy-client_id"]') },
  { name: "hosted-connect", url: `${HOSTED}#/connect`, ready: open('[data-k="copy-challenge"]') },
  { name: "hosted-start", url: new URL("/", HOSTED).href, ready: open('[data-k="start"]') },
  { name: "hosted-ended", url: new URL("/?ended", HOSTED).href, ready: open('[data-k="start"]') },
];

async function prefer(page: Page, language: string, theme: string): Promise<void> {
  await page.addInitScript(
    ([language, theme]) => {
      localStorage.setItem("language", language);
      localStorage.setItem("theme", theme);
    },
    [language, theme],
  );
}

for (const language of ["en", "id"]) {
  for (const theme of ["light", "dark"]) {
    for (const screen of SCREENS) {
      test(`${screen.name} is accessible in ${language}, ${theme}`, async ({ page }) => {
        await prefer(page, language, theme);
        await page.goto(screen.url);
        await screen.ready(page);
        await expect(page.locator("html")).toHaveAttribute("lang", language);
        await expect(page.locator("html")).toHaveAttribute("data-theme", theme);
        await accessible(page);
      });
    }
  }
}

for (const width of [360, 768, 1024, 1440]) {
  test(`no sideways scroll at ${width}`, async ({ page }) => {
    await page.setViewportSize({ width, height: 800 });
    for (const screen of SCREENS) {
      for (const language of ["en", "id"]) {
        await page.goto(screen.url);
        await page.evaluate((l) => localStorage.setItem("language", l), language);
        await page.goto("about:blank");
        await page.goto(screen.url);
        await screen.ready(page);
        await noSidewaysScroll(page);
      }
    }
  });
}

/** Moves with Tab until the control named `key` has the focus. */
async function tabTo(page: Page, key: string): Promise<void> {
  for (let i = 0; i < 80; i++) {
    if ((await page.evaluate(() => document.activeElement?.getAttribute("data-k"))) === key) return;
    await page.keyboard.press("Tab");
  }
  throw new Error(`Tab never reached ${key}`);
}

test("a whole payment by keyboard only", async ({ page }) => {
  await page.goto(`${SITE}#/practise`);
  await expect(page.locator('[data-k="create"]')).toBeVisible();
  await tabTo(page, "product-qris");
  await page.keyboard.press("ArrowRight");
  await expect(page.locator('[data-k="product-va"]')).toBeFocused();
  await page.keyboard.press("ArrowLeft");
  await tabTo(page, "create");
  await page.keyboard.press("Enter");
  await tabTo(page, "act-pay");
  await page.keyboard.press("Enter");
  await expect(page.locator("#credits")).toHaveText("1");
  const entry = await page.locator(".log summary").last().getAttribute("data-k");
  await tabTo(page, entry!);
  await page.keyboard.press("Enter");
  await expect(page.locator(".log details[open]")).toContainText("X-SIGNATURE");
  // The redraws of the next seconds keep the focus and the open entry.
  await tabTo(page, `curl-${entry}`);
  await page.waitForTimeout(1500);
  await expect(page.locator(`[data-k="curl-${entry}"]`)).toBeFocused();
});

test("language and theme switches work and are remembered", async ({ page }) => {
  await page.goto(SITE);
  await page.getByRole("radio", { name: "ID" }).click();
  await expect(page.getByText("Simulator. Tidak ada uang asli yang berpindah.")).toBeVisible();
  const dark = page.locator('[data-k="theme"]');
  await dark.click();
  await expect(dark).toHaveAttribute("aria-pressed", "true");
  await page.reload();
  await expect(page.locator("html")).toHaveAttribute("lang", "id");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
});

test("the checker names the mistake, asks no network and drops the key", async ({ page }) => {
  await page.goto(`${SITE}#/check`);
  await page.getByRole("button", { name: "Load an example" }).click();
  await expect(page.getByLabel("Client secret")).not.toBeEmpty();
  const asked: string[] = [];
  page.on("request", (request) => asked.push(request.url()));
  await page.getByRole("button", { name: "Check signature" }).click();
  await expect(page.locator("#result")).toContainText("the query is missing from the path");
  await expect(page.locator("#expected")).toContainText("?page=1");
  await expect(page.locator("#signed")).not.toContainText("?page=1");
  await expect(page.locator("#expected mark")).toHaveText("?page=1");
  await expect(page.getByLabel("Client secret")).toBeEmpty();
  expect(asked).toEqual([]);
  expect(await page.evaluate(() => JSON.stringify([{ ...localStorage }, { ...sessionStorage }]))).not.toContain("example");
});

test("the checker says what is missing", async ({ page }) => {
  await page.goto(`${SITE}#/check`);
  await page.getByRole("button", { name: "Check signature" }).click();
  await expect(page.getByText("Start with a line such as")).toBeVisible();
  await expect(page.getByLabel("Request")).toHaveAttribute("aria-invalid", "true");
});

for (const [build, url] of [["local", LOCAL], ["hosted", HOSTED]]) {
  test(`${build}: sample payment, pay page and connection values`, async ({ page }) => {
    await page.context().grantPermissions(["clipboard-read", "clipboard-write"]);
    await page.goto(url);
    await page.request.post(`${url}_latih/command`, { data: { type: "reset" } });
    await expect(page.getByText("No payments yet")).toBeVisible();
    await expect(page.getByText(`POST ${url}v1.0/access-token/b2b`)).toBeVisible();
    await page.locator('[data-k="product-debit"]').click();
    await page.getByRole("button", { name: "Create sample payment" }).click();
    const link = page.getByRole("link", { name: "Open the pay page" });
    await link.click();
    await page.getByRole("button", { name: "Approve" }).click();
    await expect(page.locator(".phone")).toContainText("Success");
    await page.reload();
    await expect(page.locator(".phone")).toContainText("Success");

    await page.goto(`${url}#/connect`);
    const secret = page.locator(".value", { hasText: "Client secret" });
    await expect(secret.locator("pre")).toHaveText("••••••••••••");
    await secret.getByRole("button", { name: "Show" }).click();
    await expect(secret.locator("pre")).toHaveText("test-client-secret-0123456789");
    await secret.getByRole("button", { name: "Copy" }).click();
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("test-client-secret-0123456789");
    if (build === "hosted") {
      await expect(page.getByText("latih-challenge-code")).toBeVisible();
      await expect(page.getByText("This session ends: 26 Dec 2026")).toBeVisible();
    }
  });
}

test("text from the app is shown as text", async ({ page }) => {
  await page.goto(LOCAL);
  await page.request.post(`${LOCAL}v1.0/access-token/b2b`, {
    headers: { "Content-Type": "application/json" },
    data: { grantType: "<img src=x onerror=alert(1)>" },
  });
  await page.locator(".log summary", { hasText: "access-token" }).first().click();
  await expect(page.locator(".log details[open]")).toContainText("<img src=x onerror=alert(1)>");
  await expect(page.locator("main img")).toHaveCount(0);
});

test("a simulator that stops answering is said so, with a retry", async ({ page }) => {
  page.removeAllListeners("console");
  await page.route("**/_latih/view", (route) => route.abort());
  await page.goto(LOCAL);
  await expect(page.locator(".alert")).toContainText("Could not reach the simulator.");
  await expect(page.locator("#announcer")).toContainText("Could not reach the simulator.");
  await page.unroute("**/_latih/view");
  await page.getByRole("button", { name: "Try again" }).click();
  await expect(page.locator(".alert")).toHaveCount(0);
});

test("a simulator that wants a token is given one, and remembers it", async ({ page }) => {
  // The browser logs each refusal.
  page.removeAllListeners("console");
  await page.route("**/_latih/**", (route) =>
    route.request().headers().authorization === "Bearer the-right-token-0001"
      ? route.continue()
      : route.fulfill({ status: 401, json: { error: "the token is missing or wrong" } }),
  );
  await page.goto(LOCAL);
  await page.getByLabel("Latih token").fill("the-right-token-0001");
  await page.getByRole("button", { name: "Use token" }).click();
  await expect(page.locator('[data-k="create"]')).toBeVisible();
  await page.goto(`${LOCAL}#/connect`);
  await expect(page.locator('[data-k="copy-client_id"]')).toBeVisible();
});

test("the start page makes a sandbox and opens it", async ({ page }) => {
  await page.goto(new URL("/?ended", HOSTED).href);
  await expect(page.getByRole("heading", { name: "This sandbox is not here" })).toBeVisible();
  await page.getByRole("button", { name: "Start a sandbox" }).click();
  await expect(page).toHaveURL(HOSTED);
  await expect(page.locator('[data-k="create"]')).toBeVisible();
});

for (const [build, url, scheme] of [["local", LOCAL, "http"], ["hosted", HOSTED, "https"]]) {
  test(`${build}: the callback address and the signing`, async ({ page }) => {
    // The browser logs each refusal.
    page.removeAllListeners("console");
    // Without this, an address left by an earlier run looks like a saved one.
    await page.request.post(`${url}_latih/target`, { data: { url: null } });
    await page.goto(`${url}#/connect`);
    const address = page.getByLabel("Where your app takes callbacks");
    await address.fill("ftp://shop.example");
    await page.getByRole("button", { name: "Save address" }).click();
    await expect(page.locator(".error")).toHaveText(`the address must be a plain ${scheme} URL`);
    await expect(address).toHaveAttribute("aria-invalid", "true");
    await address.fill(`${scheme}://shop.example`);
    await page.getByRole("button", { name: "Save address" }).click();
    await expect(page.locator("main").getByText(`Callbacks go to ${scheme}://shop.example`)).toBeVisible();
    if (build === "hosted") {
      await expect(page.getByText(`https://shop.example/.well-known/latih-challenge`)).toBeVisible();
      await page.getByRole("button", { name: "Check now" }).click();
      await expect(page.locator("#checked")).toContainText("Not confirmed");
    }
    await page.goto(`${url}#/practise`);
    await page.getByRole("radio", { name: "HMAC" }).click();
    await expect(page.getByRole("radio", { name: "HMAC" })).toBeChecked();
    await page.getByRole("radio", { name: "RSA" }).click();
    await expect(page.getByRole("radio", { name: "RSA" })).toBeChecked();
  });
}

test("the header lines up with the content, and Create with its field", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(`${SITE}#/practise`);
  await expect(page.locator('[data-k="create"]')).toBeVisible();
  const box = async (selector: string) => (await page.locator(selector).first().boundingBox())!;
  expect((await box(".brand")).x).toBe((await box("main h1")).x);
  expect((await box('[data-k="create"]')).y).toBe((await box('[data-k="amount"]')).y);
  await page.evaluate(() => scrollTo(0, 30));
  const [header, banner] = [await box("header"), await box(".banner")];
  expect(banner.y).toBeGreaterThanOrEqual(header.y + header.height);
});
