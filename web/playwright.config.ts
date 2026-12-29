import { defineConfig, devices } from "@playwright/test";

// Three servers, one for each build. Change the ports if others use them. They are
// below the ports a system gives to other programs (from 32768 on Linux).
const port = Number(process.env.PORT ?? 30821);
export const SITE = `http://127.0.0.1:${port}/latih/`;
export const LOCAL = `http://127.0.0.1:${port + 1}/`;
export const HOSTED = `http://127.0.0.1:${port + 2}/s/abc/`;
/** The first port for a test that starts its own server, one for each worker. */
export const OWN = port + 3;

const PAYMENTS = /(site|negative|library)\.spec\.ts/;

export default defineConfig({
  testDir: "tests/e2e",
  outputDir: "test-results",
  timeout: 60_000,
  expect: { timeout: 10_000 },
  workers: 3,
  reporter: [["list"]],
  use: { locale: "en-US", trace: "retain-on-failure" },
  // The payments and their failures in each engine; the rest in Chromium.
  projects: [
    { name: "chromium", use: { ...devices["Desktop Chrome"] } },
    { name: "firefox", use: { ...devices["Desktop Firefox"] }, testMatch: PAYMENTS },
    { name: "webkit", use: { ...devices["Desktop Safari"] }, testMatch: PAYMENTS },
  ],
  webServer: (
    [
      ["dist-site", port, "/latih/", SITE],
      ["dist-local", port + 1, "/", LOCAL],
      ["dist-hosted", port + 2, "/s/abc/", HOSTED],
    ] as const
  ).map(([dist, at, prefix, url]) => ({
    command: `node tests/stub.ts ${dist} ${at} ${prefix}`,
    url,
    reuseExistingServer: false,
  })),
});
