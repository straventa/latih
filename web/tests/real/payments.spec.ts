/**
 * One payment of each kind, every wrong callback and payments pressed twice, on
 * the real page, with examples/node-receiver as the app. Needs `target/debug/latih` built after
 * scripts/build-web.sh, and `npm ci` in worker/.
 */
import type { Page } from "@playwright/test";
import { spawn, execFileSync, type ChildProcess } from "node:child_process";
import { once } from "node:events";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { connect } from "node:net";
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

test.afterEach(async ({ page }) => {
  // It still asks the servers for news, and a cut-off answer is a console error.
  await page.close();
  for (const child of running.splice(0)) {
    const ended = new Promise((done) => child.once("exit", done));
    // The whole group: wrangler starts processes of its own.
    if (child.exitCode === null && child.signalCode === null) {
      process.kill(-child.pid!, "SIGTERM");
      await ended;
    }
  }
  rmSync(dir, { recursive: true, force: true });
});

let next = 28_300 + 100 * Number(process.env.TEST_PARALLEL_INDEX ?? 0);

/** A port nothing listens on, below the ones a system gives to other programs. */
async function freePort(): Promise<number> {
  for (;;) {
    const port = next++;
    const socket = connect(port, "127.0.0.1");
    const taken = await once(socket, "connect").then(() => true, () => false);
    socket.destroy();
    if (!taken) return port;
  }
}

/** Starts a server and waits until it answers. */
async function start(command: string, args: string[], cwd: string, env: Record<string, string>, url: string): Promise<ChildProcess> {
  const child = spawn(command, args, { cwd, env: { ...process.env, ...env }, stdio: "ignore", detached: true });
  running.push(child);
  await expect
    .poll(() => fetch(url).then(() => true, () => false), { message: `${command} ${args.join(" ")}`, timeout: 90_000 })
    .toBe(true);
  return child;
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

type Servers = { base: string; app: string; receiver: ChildProcess };

/** `latih up` with the example app. */
async function local(env: Record<string, string> = {}): Promise<Servers> {
  const [port, appPort] = [await freePort(), await freePort()];
  const app = `http://127.0.0.1:${appPort}`;
  const base = `http://127.0.0.1:${port}/`;
  execFileSync(latih, ["init"], { cwd: dir, stdio: "ignore", timeout: 60_000 });
  const settings = join(dir, "latih.toml");
  const before = readFileSync(settings, "utf8");
  const after = before.replace(/^app_url = .*$/m, `app_url = "${app}"`);
  expect(after).not.toBe(before);
  writeFileSync(settings, after);

  const child = await receiver(appPort, base.slice(0, -1), env);
  await start(latih, ["up", "--port", String(port)], dir, {}, base);
  return { base, app, receiver: child };
}

async function worker(): Promise<string> {
  const [port, inspector] = [await freePort(), await freePort()];
  const url = `http://127.0.0.1:${port}`;
  const args = [
    "dev", "-c", "wrangler.local.jsonc", "--ip", "127.0.0.1", "--port", String(port),
    "--inspector-port", String(inspector), "--persist-to", join(dir, "state"),
  ];
  const wrangler = join(repo, "worker/node_modules/.bin/wrangler");
  await start(wrangler, args, join(repo, "worker"), { WRANGLER_SEND_METRICS: "false" }, `${url}/`);
  return url;
}

/** A session of the hosted sandbox with the example app. */
async function hosted(url: string, env: Record<string, string> = {}): Promise<Servers> {
  const appPort = await freePort();
  const app = `http://127.0.0.1:${appPort}`;
  const session = await json<{ base_url: string }>(`${url}/api/sessions`, {});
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
  const child = await receiver(appPort, session.base_url, { LATIH_CHALLENGE: keys.challenge_code, ...env });
  await json(`${session.base_url}/_latih/target`, { url: app });
  return { base: `${session.base_url}/`, app, receiver: child };
}

type Sent = { reference_no: string; fault: string | null; outcome: string; status: number | null };
type Made = { partnerReferenceNo: string; referenceNo: string };

const callbacks = async (base: string, made: Made) =>
  (await json<{ callbacks: Sent[] }>(`${base}_latih/view`)).callbacks.filter((c) => c.reference_no === made.referenceNo);
const credits = async (app: string, made: Made) => (await json<{ credits: number }>(`${app}/latih/probe`, made)).credits;
const order = (app: string) => json<Made>(`${app}/latih/create`, { product: "qris" });

/** Each wrong callback: how often the app credits, and each status it answers. */
const FAULTS: [fault: string, credits: number, statuses: (number | null)[]][] = [
  ["bad_signature", 0, [401]],
  ["missing_signature", 0, [400]],
  ["empty_signature", 0, [400]],
  ["tampered_body", 0, [401]],
  ["wrong_path", 0, [401]],
  ["wrong_amount", 0, [404]],
  ["not_paid", 0, [200]],
  ["duplicate_same_id", 1, [200, 200]],
  ["duplicate_new_id", 1, [200, 200]],
  ["concurrent", 1, [200, 200, 200, 200, 200]],
  ["reordered", 1, [200, 200]],
  ["dropped", 0, [null]],
];

/** Pays an order of the app with a wrong callback chosen on the page. */
async function payWrongly(page: Page, app: string, fault: string): Promise<Made> {
  const made = await order(app);
  await page.locator('[data-k="fault"]').selectOption(fault);
  await page.locator('[data-k="act-pay"]').click();
  await expect(page.locator(".phone")).toContainText("Success");
  return made;
}

async function refuseEach(page: Page, { base, app }: Servers): Promise<void> {
  await page.goto(`${base}#/practise`);
  await page.locator('[data-k="product-qris"]').click();
  for (const [fault, credited, statuses] of FAULTS) {
    await test.step(fault, async () => {
      const made = await payWrongly(page, app, fault);
      await expect.poll(async () => (await callbacks(base, made)).map((c) => c.status), { message: fault }).toEqual(statuses);
      expect(await credits(app, made), fault).toBe(credited);
    });
  }
  await test.step("late", async () => {
    const made = await payWrongly(page, app, "late");
    expect(await credits(app, made)).toBe(0);
    await page.locator('[data-k="plusMinute"]').click();
    await expect.poll(() => credits(app, made)).toBe(1);
  });
}

/** A callback with a token that the app never gave out. */
async function refuseToken(page: Page, { base, app }: Servers): Promise<void> {
  await page.goto(`${base}#/practise`);
  await page.locator('[data-k="signing-hmac"]').click();
  await expect(page.locator('[data-k="signing-hmac"]')).toHaveAttribute("aria-checked", "true");
  await page.locator('[data-k="product-qris"]').click();
  const forged = await payWrongly(page, app, "forged_token");
  await expect.poll(async () => (await callbacks(base, forged)).map((c) => c.status)).toEqual([401]);
  expect(await credits(app, forged)).toBe(0);
  const normal = await payWrongly(page, app, "");
  await expect.poll(() => credits(app, normal)).toBe(1);
}

/** Two tabs that both show Pay, pressed together: one payment, one credit. */
async function payTwice(page: Page, { base, app }: Servers): Promise<void> {
  // The browser logs the refusal of the second.
  page.removeAllListeners("console");
  const other = await page.context().newPage();
  const tabs = [page, other];
  for (const tab of tabs) {
    await tab.goto(`${base}#/practise`);
    await tab.locator('[data-k="product-qris"]').click();
  }
  const made = await order(app);
  const pays = tabs.map((tab) => tab.locator('[data-k="act-pay"]'));
  for (const pay of pays) await expect(pay).toBeVisible();
  await Promise.all(pays.map((pay) => pay.dblclick({ noWaitAfter: true })));
  for (const tab of tabs) await expect(tab.locator(".phone")).toContainText("Success");
  await expect.poll(async () => (await callbacks(base, made)).map((c) => c.status)).toEqual([200]);
  expect(await credits(app, made)).toBe(1);
}

/** The app is down: the page says so, and nothing is credited. */
async function appDown(page: Page, { base, app, receiver: child }: Servers): Promise<void> {
  await page.goto(`${base}#/practise`);
  await page.locator('[data-k="product-qris"]').click();
  const made = await order(app);
  await expect(page.locator('[data-k="act-pay"]')).toBeVisible();
  const ended = new Promise((done) => child.once("exit", done));
  process.kill(-child.pid!, "SIGTERM");
  await ended;
  await page.locator('[data-k="act-pay"]').click();
  await expect(page.locator(".phone")).toContainText("Success");
  await expect.poll(async () => (await callbacks(base, made)).map((c) => c.outcome)).toEqual(["failed"]);
  await expect(page.locator(".log summary", { hasText: "Latih to your app" }).last()).toContainText("Failed");
}

test("latih up", async ({ page }) => {
  const { base, app } = await local();
  await payEach(page, base, app);
});

test("latih up: wrong callbacks", async ({ page }) => refuseEach(page, await local()));
test("latih up: a token never given", async ({ page }) => refuseToken(page, await local({ LATIH_SIGNING: "hmac" })));
test("latih up: paid from two tabs", async ({ page }) => payTwice(page, await local()));
test("latih up: the app is down", async ({ page }) => appDown(page, await local()));

test("the hosted sandbox under wrangler dev", async ({ page }) => {
  const url = await worker();
  // The way in: a wrong session leads to the start page, and its button to one.
  await page.goto(`${url}/s/${"0".repeat(32)}/`);
  await expect(page.getByRole("heading", { name: "This sandbox is not here" })).toBeVisible();
  await page.getByRole("button", { name: "Start a sandbox" }).click();
  await expect(page).toHaveURL(/\/s\/[0-9a-f]{32}\/$/);
  await expect(page.locator('[data-k="create"]')).toBeVisible();

  const { base, app } = await hosted(url);
  await payEach(page, base, app);
});

test("the hosted sandbox: wrong callbacks", async ({ page }) => refuseEach(page, await hosted(await worker())));
test("the hosted sandbox: a token never given", async ({ page }) =>
  refuseToken(page, await hosted(await worker(), { LATIH_SIGNING: "hmac" })));
test("the hosted sandbox: paid from two tabs", async ({ page }) => payTwice(page, await hosted(await worker())));
test("the hosted sandbox: the app is down", async ({ page }) => appDown(page, await hosted(await worker())));
