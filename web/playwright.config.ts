import { defineConfig, devices } from "@playwright/test";

// Three servers, one for each build. Change the ports if others use them.
const port = Number(process.env.PORT ?? 47821);
export const SITE = `http://127.0.0.1:${port}/latih/`;
export const LOCAL = `http://127.0.0.1:${port + 1}/`;
export const HOSTED = `http://127.0.0.1:${port + 2}/s/abc/`;

export default defineConfig({
  testDir: "tests/e2e",
  outputDir: "test-results",
  timeout: 60_000,
  expect: { timeout: 10_000 },
  workers: 3,
  reporter: [["list"]],
  use: { ...devices["Desktop Chrome"], locale: "en-US", trace: "retain-on-failure" },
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
