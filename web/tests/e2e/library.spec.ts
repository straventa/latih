/** Latih as a library: its screen, its language tabs and its code. */
import type { Page } from "@playwright/test";
import { readFileSync } from "node:fs";
import { SITE } from "../../playwright.config.ts";
import { accessible, expect, noSidewaysScroll, test } from "./fixtures.ts";

const LANGUAGES = ["Node", "Go", "Java", "PHP", "Rust"];
const INSTALL: Record<string, string> = {
  Node: "npm install latih-snap",
  Go: "go get github.com/straventa/latih/go",
  Java: "<artifactId>latih-snap</artifactId>",
  PHP: "composer require straventa/latih-snap",
  Rust: "cargo add latih-snap --git https://github.com/straventa/latih",
};
const guide = readFileSync(new URL("../../../docs/guides/library.md", import.meta.url), "utf8");

/** The code of the guide's numbered steps for one language, as a reader meets it. */
function expected(language: string): string[] {
  return guide
    .split(/^(?=## )/m)
    .filter((step) => /^## \d/.test(step))
    .flatMap((step) => step.split(/^(?=### )/m).filter((part) => !part.startsWith("### ") || part.startsWith(`### ${language}\n`)))
    .flatMap((part) => [...part.matchAll(/^```\w*\n([\s\S]*?)\n```$/gm)].map((match) => match[1]));
}

const tab = (page: Page, name: string) => page.getByRole("tab", { name, exact: true });
const samples = (page: Page) => page.getByRole("tabpanel").locator("pre");

async function open(page: Page, address = "#/library"): Promise<void> {
  await page.goto(`${SITE}${address}`);
  await expect(page.getByRole("heading", { level: 1, name: "Integrate SNAP with the library" })).toBeVisible();
}

async function selected(page: Page, name: string): Promise<void> {
  await expect(tab(page, name)).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("tab", { selected: true })).toHaveCount(1);
  await expect(page.getByRole("tabpanel", { name })).toBeVisible();
  await expect(samples(page).first()).toBeVisible();
}

test("the first screen, the libraries section and the menu lead to the library", async ({ page }) => {
  await page.goto(SITE);
  await expect(page.locator(".hero")).toContainText("Latih is also a library to integrate SNAP in your app.");
  for (const link of [page.locator(".hero"), page.locator(".band"), page.getByRole("navigation")]) {
    await page.goto(SITE);
    await link.getByRole("link", { name: /^(How to use the library|Library)$/ }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Integrate SNAP with the library" })).toBeVisible();
    await expect(page.getByRole("navigation").getByRole("link", { name: "Library" })).toHaveAttribute("aria-current", "page");
  }
  await expect(page.getByRole("link", { name: "Read the full guide" })).toHaveAttribute(
    "href", "https://github.com/straventa/latih/blob/main/docs/guides/library.md");
});

test("each tab shows the code of the guide for its language", async ({ page }) => {
  await open(page);
  await selected(page, "Node");
  for (const language of [...LANGUAGES].reverse()) {
    await tab(page, language).click();
    await selected(page, language);
    await expect(page).toHaveURL(`${SITE}#/library/${language.toLowerCase()}`);
    const code = await samples(page).allTextContents();
    expect(code).toEqual(expected(language));
    expect(code.join("\n")).toContain(INSTALL[language]);
    const readme = language === "Rust" ? "crates/latih-core" : language.toLowerCase();
    await expect(page.getByRole("link", { name: `Package README: ${language}` })).toHaveAttribute(
      "href", `https://github.com/straventa/latih/blob/main/${readme}/README.md`);
  }
});

test("the tabs work by keyboard, as one tab stop", async ({ page }) => {
  await open(page);
  await tab(page, "Node").focus();
  for (const [key, name] of [["ArrowRight", "Go"], ["End", "Rust"], ["ArrowRight", "Node"], ["ArrowLeft", "Rust"], ["Home", "Node"]]) {
    await page.keyboard.press(key);
    await expect(tab(page, name)).toBeFocused();
    await selected(page, name);
  }
  // Only the selected tab is a tab stop: Tab goes on into the panel.
  await expect(page.locator('[role="tab"][tabindex="0"]')).toHaveText(["Node"]);
  await page.keyboard.press("Tab");
  await expect(page.getByRole("tabpanel").locator(":focus")).toHaveCount(1);
});

test("a code box is copied as it is", async ({ page }) => {
  await page.addInitScript(() => {
    navigator.clipboard.writeText = async (text) => void ((window as unknown as { copied: string }).copied = text);
  });
  await open(page, "#/library/go");
  await page.getByRole("button", { name: "Copy: go/snap.go" }).click();
  await expect(page.locator("#toast")).toHaveText("Copied");
  const copied = await page.evaluate(() => (window as unknown as { copied: string }).copied);
  expect(copied).toBe(expected("Go").find((code) => code.includes("latihsnap.NewTokenCache")));
});

test("the screen is in Indonesian too, and keeps the language tab", async ({ page }) => {
  await open(page, "#/library/php");
  await page.getByRole("radio", { name: "ID" }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Integrasikan SNAP dengan library" })).toBeVisible();
  await selected(page, "PHP");
  const indonesian = readFileSync(new URL("../../../docs/guides/id/library.md", import.meta.url), "utf8");
  const titles = [...indonesian.matchAll(/^## (\d\. .*)$/gm)].map((match) => match[1]);
  await expect(page.getByRole("tabpanel").getByRole("heading", { level: 2 })).toHaveText(titles);
  expect(await samples(page).allTextContents()).toEqual(expected("PHP"));
  await expect(page.getByRole("link", { name: "Baca panduan lengkap" })).toHaveAttribute(
    "href", "https://github.com/straventa/latih/blob/main/docs/guides/id/library.md");
});

test("the address chooses the tab, and an unknown one gives the first", async ({ page }) => {
  await open(page, "#/library/rust");
  await selected(page, "Rust");
  await page.reload();
  await selected(page, "Rust");
  await open(page, "#/library/cobol");
  await selected(page, "Node");
});

test("on a narrow screen every language fits and the tabs are large enough", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 800 });
  await open(page);
  for (const language of LANGUAGES) {
    const box = (await tab(page, language).boundingBox())!;
    expect(Math.min(box.width, box.height)).toBeGreaterThanOrEqual(44);
    await tab(page, language).click();
    await selected(page, language);
    await noSidewaysScroll(page);
  }
  await accessible(page);
});
