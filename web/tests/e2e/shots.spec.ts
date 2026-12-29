/** Pictures of every screen, only when `SHOTS` names a folder. */
import { HOSTED, LOCAL, SITE } from "../../playwright.config.ts";
import { expect, test } from "./fixtures.ts";

const folder = process.env.SHOTS;
test.skip(!folder, "set SHOTS to a folder");

const SCREENS: [name: string, url: string, steps: string[]][] = [
  ["home", SITE, []],
  ["home-paid", SITE, ["act-pay"]],
  ["practise", `${SITE}#/practise`, ["create", "act-pay"]],
  ["practise-va", `${SITE}#/practise`, ["product-va", "create"]],
  ["practise-debit", `${SITE}#/practise`, ["product-debit", "create"]],
  ["practise-transfer", `${SITE}#/practise`, ["product-transfer", "create"]],
  ["local-transfer", LOCAL, ["product-transfer", "create"]],
  ["pay", `${SITE}#/practise`, ["product-debit", "create", "pay-page"]],
  ["checker", `${SITE}#/check`, ["example", "check"]],
  ["library", `${SITE}#/library`, []],
  ["library-php", `${SITE}#/library/php`, []],
  ["local-empty", LOCAL, ["product-transfer"]],
  ["local-connect", `${LOCAL}#/connect`, []],
  ["hosted-connect", `${HOSTED}#/connect`, []],
  ["hosted-checked", `${HOSTED}#/connect`, ["save", "check-now"]],
  ["hosted-refused", `${HOSTED}#/connect`, ["save"]],
  ["local-refused", `${LOCAL}#/connect`, ["save"]],
  ["hosted-practise", HOSTED, ["create"]],
  ["hosted-start", new URL("/", HOSTED).href, []],
  ["hosted-ended", new URL("/?ended", HOSTED).href, []],
];

for (const width of [1440, 390]) {
  for (const [theme, language] of [["light", "en"], ["dark", "en"], ["light", "id"], ["dark", "id"]]) {
    for (const [name, url, steps] of SCREENS) {
      test(`${name} ${width} ${theme} ${language}`, async ({ page }) => {
        await page.setViewportSize({ width, height: 900 });
        await page.addInitScript(([theme, language]) => {
          localStorage.setItem("theme", theme);
          localStorage.setItem("language", language);
        }, [theme, language]);
        // The browser logs each refusal.
        if (name.endsWith("-refused")) page.removeAllListeners("console");
        // Other pictures leave payments behind in the shared stand-in.
        if (name === "local-empty") await page.request.post(`${LOCAL}_latih/command`, { data: { type: "reset" } });
        await page.goto(url);
        for (const step of steps) {
          const control = page.locator(`[data-k="${step}"]`);
          await expect(control).toBeVisible();
          if (step === "check") await expect(page.locator('[data-k="request"]')).not.toBeEmpty();
          if (name === "hosted-checked" && step === "save") await page.locator('[data-k="address"]').fill("https://shop.example");
          if (name.endsWith("-refused")) await page.locator('[data-k="address"]').fill("ftp://shop.example");
          await control.click();
        }
        await page.waitForTimeout(1200);
        // So that the sticky banner is pictured in its own place.
        await page.evaluate(() => scrollTo(0, 0));
        await page.screenshot({ path: `${folder}/${name}-${width}-${theme}-${language}.png`, fullPage: true });
      });
    }
  }
}
