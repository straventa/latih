/**
 * One payment of each kind, pressed on the real page, with
 * examples/node-receiver as the app. Needs `target/debug/latih` built after
 * scripts/build-web.sh, and `npm ci` in worker/.
 */
import type { Page } from "@playwright/test";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { expect, test } from "../e2e/fixtures.ts";

const repo = fileURLToPath(new URL("../../../", import.meta.url));
const latih = join(process.env.CARGO_TARGET_DIR ?? join(repo, "target"), "debug/latih");

const running: ChildProcess[] = [];
let dir = "";

test.beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "latih-real-"));
});

test.afterEach(async () => {
  for (const child of running.splice(0)) {
    const ended = new Promise((done) => child.once("exit", done));
    // The whole group: wrangler starts processes of its own.
    if (child.exitCode === null) {
      process.kill(-child.pid!, "SIGTERM");
      await ended;
    }
  }
  rmSync(dir, { recursive: true, force: true });
});

function freePort(): Promise<number> {
  return new Promise((done) => {
    const server = createServer().listen(0, "127.0.0.1", () => {
      const { port } = server.address() as AddressInfo;
      server.close(() => done(port));
    });
  });
}

/** Starts a server and waits until it answers. */
async function start(command: string, args: string[], cwd: string, env: Record<string, string>, url: string) {
  const child = spawn(command, args, { cwd, env: { ...process.env, ...env }, stdio: "ignore", detached: true });
  running.push(child);
  await expect
    .poll(() => fetch(url).then(() => true, () => false), { message: `${command} ${args.join(" ")}`, timeout: 90_000 })
    .toBe(true);
}

async function json<T>(url: string, body?: unknown): Promise<T> {
  const init = body === undefined ? {} : { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) };
  const response = await fetch(url, { ...init, signal: AbortSignal.timeout(30_000) });
  expect(response.ok, `${url}: ${response.status}`).toBe(true);
  return (await response.json()) as T;
}

/** The example app, with the keys in `dir/.latih`. */
function receiver(port: number, latihUrl: string, env: Record<string, string> = {}) {
  const all = { PORT: String(port), LATIH_DIR: join(dir, ".latih"), LATIH_URL: latihUrl, ...env };
  return start(process.execPath, [join(repo, "examples/node-receiver/server.mjs")], dir, all, `http://127.0.0.1:${port}/`);
}

const PAYMENTS = [
  ["qris", "qris", "act-pay"],
  ["va", "va", "act-pay"],
  ["ewallet", "debit", "act-approve"],
  ["transfer", "transfer", "act-complete"],
] as const;

/** The app makes each order, the page settles it, and the app credits it once. */
async function payEach(page: Page, base: string, app: string): Promise<void> {
  for (const [product, tab, action] of PAYMENTS) {
    const made = await json<{ partnerReferenceNo: string }>(`${app}/latih/create`, { product });
    await page.goto(`${base}#/practise`);
    await page.locator(`[data-k="product-${tab}"]`).click();
    if (product === "ewallet") await page.locator('[data-k="pay-page"]').click();
    await page.locator(`[data-k="${action}"]`).click();
    await expect(page.locator(".phone")).toContainText("Success");
    await expect
      .poll(async () => (await json<{ credits: number }>(`${app}/latih/probe`, made)).credits, { message: product })
      .toBe(1);
  }
  const view = await json<{ callbacks: { outcome: string }[] }>(`${base}_latih/view`);
  expect(view.callbacks.map((c) => c.outcome)).toEqual(PAYMENTS.map(() => "succeeded"));
  await page.goto(`${base}#/connect`);
  await expect(page.locator('[data-k="copy-client_id"]')).toBeVisible();
}

test("latih up", async ({ page }) => {
  const [port, appPort] = [await freePort(), await freePort()];
  const app = `http://127.0.0.1:${appPort}`;
  const base = `http://127.0.0.1:${port}/`;
  execFileSync(latih, ["init"], { cwd: dir, stdio: "ignore", timeout: 60_000 });
  const settings = join(dir, "latih.toml");
  const before = readFileSync(settings, "utf8");
  const after = before.replace(/^app_url = .*$/m, `app_url = "${app}"`);
  expect(after).not.toBe(before);
  writeFileSync(settings, after);

  await receiver(appPort, base.slice(0, -1));
  await start(latih, ["up", "--port", String(port)], dir, {}, base);
  await payEach(page, base, app);
});

test("the hosted sandbox under wrangler dev", async ({ page }) => {
  const [port, appPort, inspector] = [await freePort(), await freePort(), await freePort()];
  const app = `http://127.0.0.1:${appPort}`;
  const worker = `http://127.0.0.1:${port}`;
  const args = [
    "dev", "-c", "wrangler.local.jsonc", "--ip", "127.0.0.1", "--port", String(port),
    "--inspector-port", String(inspector), "--persist-to", join(dir, "state"),
  ];
  const wrangler = join(repo, "worker/node_modules/.bin/wrangler");
  await start(wrangler, args, join(repo, "worker"), { WRANGLER_SEND_METRICS: "false" }, `${worker}/`);

  // The way in: a wrong session leads to the start page, and its button to one.
  await page.goto(`${worker}/s/${"0".repeat(32)}/`);
  await expect(page.getByRole("heading", { name: "This sandbox is not here" })).toBeVisible();
  await page.getByRole("button", { name: "Start a sandbox" }).click();
  await expect(page).toHaveURL(/\/s\/[0-9a-f]{32}\/$/);
  await expect(page.locator('[data-k="create"]')).toBeVisible();

  const session = await json<{ base_url: string }>(`${worker}/api/sessions`, {});
  const keys = await json<Record<string, string>>(`${session.base_url}/_latih/keys`);
  mkdirSync(join(dir, ".latih"));
  for (const [file, name] of [
    ["client_id", "client_id"],
    ["client_secret", "client_secret"],
    ["app_private.pem", "private_key"],
    ["provider_public.pem", "provider_public_key"],
  ]) {
    writeFileSync(join(dir, ".latih", file), keys[name], { mode: 0o600 });
  }
  await receiver(appPort, session.base_url, { LATIH_CHALLENGE: keys.challenge_code });
  await json(`${session.base_url}/_latih/target`, { url: app });
  await payEach(page, `${session.base_url}/`, app);
});
