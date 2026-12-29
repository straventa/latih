/** Failures a reader, a keyboard user or a screen reader user would meet. */
import type { Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { HOSTED, LOCAL, SITE } from "../../playwright.config.ts";
import { expect, test } from "./fixtures.ts";

const said = (page: Page) => page.locator("#announcer");
const press = (page: Page, name: string) => page.getByRole("button", { name, exact: true }).click();
const focused = (page: Page) =>
  page.evaluate(() => ({ tag: document.activeElement?.tagName, key: document.activeElement?.getAttribute("data-k") }));

async function open(page: Page): Promise<void> {
  await page.goto(`${SITE}#/practise`);
  await expect(page.getByRole("button", { name: "Create payment" })).toBeVisible();
}

test("the checker drops a private key as it is pasted", async ({ page }) => {
  await page.goto(`${SITE}#/check`);
  const key = page.getByLabel("Client secret");
  await key.fill("-----BEGIN PRIVATE KEY-----\nMIIEvQIBADANBg\n-----END PRIVATE KEY-----");
  await expect(key).toHaveValue("");
  await expect(page.locator(".error")).toContainText("A private key is never needed here");
  await expect(said(page)).toContainText("A private key is never needed here");
});

test("the checker clears the key on a bad request, and focuses the first error", async ({ page }) => {
  await page.goto(`${SITE}#/check`);
  const request = page.getByLabel("Request");
  const key = page.getByLabel("Client secret");
  await expect(request).toHaveAttribute("aria-required", "true");
  await expect(key).toHaveAttribute("aria-required", "true");
  await request.fill("not a request");
  await key.fill("some-secret");
  await press(page, "Check signature");
  await expect(key).toHaveValue("");
  await expect(request).toBeFocused();
});

test("the checker says the verdict and where the strings differ", async ({ page }) => {
  await page.goto(`${SITE}#/check`);
  await press(page, "Load an example");
  await expect(page.getByLabel("Request")).not.toBeEmpty();
  await press(page, "Check signature");
  await expect(said(page)).toContainText("Signature is wrong");
  await expect(said(page)).toContainText("the query is missing from the path");
  await expect(page.locator("#difference")).toContainText('correct has "?page=1", what was signed has nothing');
});

test("install lines work when followed", async ({ page }) => {
  await page.goto(SITE);
  const lines = page.getByRole("group", { name: "Install and first command" });
  // The README's lines are run by scripts/check-docs.mjs, so these must be the same.
  const readme = readFileSync(new URL("../../../README.md", import.meta.url), "utf8");
  const shown = (await lines.first().textContent())!.trim();
  const [download, move] = [shown.slice(0, shown.lastIndexOf("\n")), shown.slice(shown.lastIndexOf("\n") + 1)];
  expect(readme).toContain(`\`\`\`sh\n${download}\n\`\`\``);
  expect(readme).toContain(`\n${move}\n`);
  await expect(lines.last()).toHaveText("latih init\nlatih up");
  const cargo = (await page.getByRole("group", { name: "With Rust" }).textContent())!;
  expect(readme).toContain(`\`\`\`sh\n${cargo}\n\`\`\``);
  const after = { Node: " (", PHP: " (", Go: " (", Java: " on Maven Central (", Rust: " (" };
  for (const [language, next] of Object.entries(after)) {
    const line = (await page.getByRole("group", { name: language, exact: true }).textContent())!;
    expect(readme).toContain(`| \`${line}\`${next}`);
  }
  await expect(page.getByRole("link", { name: "Source code" })).toHaveAttribute("href", "https://github.com/straventa/latih");
});

for (const theme of ["light", "dark"]) {
  test(`the chosen segment and code blocks can be told apart, ${theme}`, async ({ page }) => {
    await page.addInitScript((t) => localStorage.setItem("theme", t), theme);
    await page.goto(SITE);
    const colours = await page.evaluate(() => {
      const of = (selector: string) => getComputedStyle(document.querySelector(selector)!);
      const chosen = of('.segmented [aria-checked="true"]');
      return {
        fill: chosen.backgroundColor,
        edge: chosen.borderTopColor,
        track: of(".segmented").backgroundColor,
        code: of("pre").backgroundColor,
        under: of("body").backgroundColor,
        card: of(".card").backgroundColor,
        signal: of("a").color,
      };
    });
    expect(colours.fill).not.toBe(colours.track);
    expect(colours.edge).toBe(colours.signal);
    expect(colours.code).not.toBe(colours.card);
  });
}

for (const [name, url] of [["checker", `${SITE}#/check`], ["home", SITE], ["practise", `${SITE}#/practise`]]) {
  test(`${name}: a module that fails to load is said, with a retry that works`, async ({ page }) => {
    page.removeAllListeners("console");
    await page.route("**/*.wasm", (route) => route.abort());
    await page.goto(url);
    const retry = page.getByRole("button", { name: "Try again" });
    await expect(page.locator(".alert")).toContainText("Could not");
    await page.unroute("**/*.wasm");
    await retry.click();
    const ready = { checker: '[data-k="check"]', home: ".phone", practise: '[data-k="create"]' }[name]!;
    await expect(page.locator(ready)).toBeVisible();
    await expect(page.locator(".alert")).toHaveCount(0);
  });
}

for (const [language, name, width, height] of [["en", "Pay", 390, 844], ["en", "Pay", 375, 667], ["en", "Pay", 360, 740], ["id", "Bayar", 360, 740]] as const) {
  test(`Pay is on the first screen of a phone: ${language}, ${width}x${height}`, async ({ page }) => {
    await page.setViewportSize({ width, height });
    await page.goto(SITE);
    await page.locator(`[data-k="language-${language}"]`).click();
    const pay = page.getByRole("button", { name, exact: true });
    await expect(pay).toBeVisible();
    const box = (await pay.boundingBox())!;
    expect(box.y + box.height).toBeLessThanOrEqual(height);
  });
}

for (const width of [360, 1280]) {
  for (const [language, link] of [["en", "How to use the library"], ["id", "Cara memakai library"]]) {
    test(`a link pressed while the home demo loads still works: ${language}, ${width}`, async ({ page }) => {
      await page.setViewportSize({ width, height: 900 });
      let load = () => {};
      const loading = new Promise<void>((done) => (load = done));
      await page.route("**/*.wasm", async (route) => {
        await loading;
        await route.continue();
      });
      await page.goto(SITE);
      await page.locator(`[data-k="language-${language}"]`).click();
      await page.locator(".hero").getByRole("link", { name: link }).hover();
      await page.mouse.down();
      load();
      await expect(page.locator(".phone")).toBeVisible();
      await page.mouse.up();
      await expect(page).toHaveURL(`${SITE}#/library`);
    });
  }
}

test("the home demo says what happened and offers a forged callback", async ({ page }) => {
  await page.goto(SITE);
  await press(page, "Pay");
  const sentence = "The demo shop received a signed callback and credited the order once.";
  await expect(page.locator(".outcome")).toContainText(sentence);
  await expect(said(page)).toContainText(sentence);
  await press(page, "Try a forged callback");
  await expect(page.locator(".outcome")).toContainText("The demo shop refused a forged callback");
  await expect(page.locator(".outcome")).toContainText("Times credited: 0");
});

test("what the app sees includes how the callback ended", async ({ page }) => {
  await open(page);
  await press(page, "Create payment");
  await page.getByLabel("Next callback").selectOption({ label: "Never sent" });
  await press(page, "Pay");
  await expect(page.locator(".seen")).toContainText("dropped on purpose");
});

test("on one column the results come before the test controls, and on two beside", async ({ page }) => {
  await page.setViewportSize({ width: 390, height: 844 });
  await open(page);
  await press(page, "Create payment");
  // Both are measured in one step, because a redraw replaces the elements.
  const above = (first: string, second: string) =>
    page.evaluate(([a, b]) => {
      const [one, two] = [document.querySelector(a), document.querySelector(b)];
      return !!one && !!two && one.getBoundingClientRect().top < two.getBoundingClientRect().top;
    }, [first, second] as const);
  await expect.poll(() => above(".seen", ".test-controls")).toBe(true);
  await expect.poll(() => above(".shop", ".test-controls")).toBe(true);
  await page.setViewportSize({ width: 1440, height: 900 });
  await expect.poll(() => above(".seen", ".test-controls")).toBe(true);
});

test("an answer that comes after leaving a screen does not draw over the next one", async ({ page }) => {
  let answer = () => {};
  const held = new Promise<void>((resolve) => (answer = resolve));
  await page.route("**/_latih/target", async (route) => {
    await held;
    await route.fulfill({ json: { url: null } });
  });
  await page.goto(`${LOCAL}#/connect`);
  await page.getByLabel("Where your app takes callbacks").fill("http://late.example");
  await press(page, "Save address");
  await page.getByRole("link", { name: "Practise" }).click();
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Practise");
  // `save` reads the keys again and then draws.
  const read = page.waitForResponse("**/_latih/keys");
  answer();
  await (await read).finished();
  await page.waitForTimeout(200);
  await expect(page.getByRole("heading", { level: 1 })).toHaveText("Practise");
  await expect(page.getByRole("radio", { name: "HMAC" })).toBeVisible();
});

test("the pay page shows one heading, then the outcome, and keeps the focus", async ({ page }) => {
  await open(page);
  await page.getByRole("radio", { name: "E-wallet" }).click();
  await press(page, "Create payment");
  await page.getByRole("link", { name: "Open the pay page" }).click();
  await expect(page.getByRole("heading", { name: "Approve this payment" })).toHaveCount(1);
  await page.locator('[data-k="act-approve"]').focus();
  await page.keyboard.press("Enter");
  await expect(page.locator("main h1")).toHaveText("Payment approved");
  await expect(page.getByText("Your app was notified.")).toBeVisible();
  await expect(said(page)).toContainText("Success");
  await expect.poll(async () => (await focused(page)).tag).toBe("H1");
});

test("a payment's status and credits are said, and focus stays near", async ({ page }) => {
  await open(page);
  await press(page, "Create payment");
  await page.locator('[data-k="act-pay"]').focus();
  await page.keyboard.press("Enter");
  await expect(said(page)).toContainText("Success.");
  await expect(said(page)).toContainText("Times credited: 1");
  await expect.poll(async () => (await focused(page)).tag).toBe("H3");
  await page.waitForTimeout(1500);
  expect((await focused(page)).tag).toBe("H3");
});

test("one alert for two reasons, said once and not as a role that repeats", async ({ page }) => {
  await open(page);
  await page.getByLabel("Turn on the shop's bug").check();
  await press(page, "Create payment");
  await page.getByLabel("Next callback").selectOption({ label: "Signed with the wrong key" });
  await press(page, "Pay");
  await page.getByLabel("Next callback").selectOption({ label: "Sent twice, same ID" });
  await press(page, "Send callback again");
  const alert = page.locator(".shop .alert");
  await expect(alert).toContainText("Credited more than once");
  await expect(alert).toContainText("should have been refused");
  await expect(alert).toHaveCount(1);
  await expect(page.locator('[role="alert"]')).toHaveCount(0);
});

test("a refused amount is said and focused", async ({ page }) => {
  await open(page);
  await page.getByLabel("Amount").fill("abc");
  await press(page, "Create payment");
  await expect(said(page)).toContainText("Enter a whole number");
  await expect(page.getByLabel("Amount")).toBeFocused();
});

test("the callback address: refusal, success and check are said", async ({ page }) => {
  page.removeAllListeners("console");
  await page.goto(`${HOSTED}#/connect`);
  const address = page.getByLabel("Where your app takes callbacks");
  await address.fill("ftp://shop.example");
  await press(page, "Save address");
  await expect(said(page)).toContainText("plain https URL");
  await expect(address).toBeFocused();
  await address.fill("https://said.example");
  await press(page, "Save address");
  await expect(said(page)).toContainText("Callbacks go to https://said.example");
  await press(page, "Check now");
  await expect(said(page)).toContainText("Not confirmed");
});

test("a wrong token is refused aloud", async ({ page }) => {
  page.removeAllListeners("console");
  await page.route("**/_latih/**", (route) => route.fulfill({ status: 401, json: { error: "the token is missing or wrong" } }));
  for (const url of [LOCAL, `${LOCAL}#/connect`]) {
    await page.goto(url);
    const token = page.getByLabel("Latih token");
    await token.fill("the-wrong-token-0001");
    await press(page, "Use token");
    await expect(page.locator(".error")).toHaveText("That token was not accepted.");
    await expect(token).toHaveAttribute("aria-invalid", "true");
    await expect(token).toBeFocused();
    await expect(said(page)).toContainText("That token was not accepted.");
    await page.goto("about:blank");
  }
});

test("Connect names its boxes and copy buttons", async ({ page }) => {
  await page.goto(`${LOCAL}#/connect`);
  await expect(page.getByRole("group", { name: "Client ID" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Copy: Client secret" })).toBeVisible();
  await expect(page.locator("pre:not([role])")).toHaveCount(0);
});

test("the empty toast stays in the tree", async ({ page }) => {
  await page.goto(SITE);
  await expect(page.locator("#toast")).not.toHaveCSS("display", "none");
});

test("a scrolled log box keeps its place and focus through a redraw", async ({ page }) => {
  await open(page);
  await press(page, "Create payment");
  await press(page, "Pay");
  await page.locator(".log summary").last().click();
  // Small boxes, so that they have something to scroll. The rule outlives a redraw.
  await page.evaluate(() => document.styleSheets[0].insertRule(".log pre { max-height: 40px !important }"));
  const box = page.locator(".log details[open] pre").first();
  await box.focus();
  await box.evaluate((pre) => (pre.scrollTop = 30));
  const key = await box.getAttribute("data-k");
  const clock = await page.locator("#clock").textContent();
  // Pressed without taking the focus; it redraws the screen.
  await page.locator('[data-k="plusHour"]').evaluate((button: HTMLButtonElement) => button.click());
  await expect(page.locator("#clock")).not.toHaveText(clock!);
  await page.waitForTimeout(300);
  expect((await focused(page)).key).toBe(key);
  expect(await box.evaluate((pre) => pre.scrollTop)).toBe(30);
});

test("a failed start leaves the focus on the button", async ({ page }) => {
  page.removeAllListeners("console");
  await page.route("**/api/sessions", (route) => route.fulfill({ status: 429 }));
  await page.goto(new URL("/", HOSTED).href);
  await page.locator('[data-k="start"]').focus();
  await page.keyboard.press("Enter");
  await expect(said(page)).toContainText("Too many new sandboxes");
  await expect(page.locator('[data-k="start"]')).toBeFocused();
});
