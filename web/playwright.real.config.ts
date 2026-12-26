import { defineConfig, devices } from "@playwright/test";

// Whole payments against the real `latih up` and the real Worker. Each test
// starts its own servers on free ports and stops them.
export default defineConfig({
  testDir: "tests/real",
  outputDir: "test-results",
  timeout: 180_000,
  expect: { timeout: 30_000 },
  fullyParallel: true,
  workers: 3,
  reporter: [["list"]],
  use: { ...devices["Desktop Chrome"], locale: "en-US", trace: "retain-on-failure" },
});
