/** Pictures of every screen, only when `SHOTS` names a folder. */
import { HOSTED, LOCAL, SITE } from "../../playwright.config.ts";
import { expect, test } from "./fixtures.ts";

const folder = process.env.SHOTS;
test.skip(!folder, "set SHOTS to a folder");

const SCREENS: [name: string, url: string, steps: string[]][] = [
  ["home", SITE, []],
  ["practise", `${SITE}#/practise`, ["create", "act-pay"]],
  ["practise-va", `${SITE}#/practise`, ["product-va", "create"]],
  ["practise-debit", `${SITE}#/practise`, ["product-debit", "create"]],
  ["practise-transfer", `${SITE}#/practise`, ["product-transfer", "create"]],
  ["local-transfer", LOCAL, ["product-transfer", "create"]],
  ["pay", `${SITE}#/practise`, ["product-debit", "create", "pay-page"]],
  ["checker", `${SITE}#/check`, ["example", "check"]],
  ["local-empty", LOCAL, ["product-transfer"]],
  ["local-connect", `${LOCAL}#/connect`, []],
  ["hosted-connect", `${HOSTED}#/connect`, []],
];

for (const width of [1440, 390]) {
  for (const theme of ["light", "dark"]) {
    for (const [name, url, steps] of SCREENS) {
      test(`${name} ${width} ${theme}`, async ({ page }) => {
        await page.setViewportSize({ width, height: 900 });
        await page.addInitScript((t) => localStorage.setItem("theme", t), theme);
        await page.goto(url);
        for (const step of steps) {
          const control = page.locator(`[data-k="${step}"]`);
          await expect(control).toBeVisible();
          if (step === "check") await expect(page.locator('[data-k="request"]')).not.toBeEmpty();
          await control.click();
        }
        await page.waitForTimeout(1200);
        await page.screenshot({ path: `${folder}/${name}-${width}-${theme}.png`, fullPage: true });
      });
    }
  }
}
