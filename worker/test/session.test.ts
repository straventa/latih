import { runDurableObjectAlarm, runInDurableObject, SELF } from "cloudflare:test";
import { afterEach, describe, expect, it, vi } from "vitest";
import { visitor } from "../src/index";
import { APP, bindings, Client, newAddress, ORIGIN, post, stubOf, withApp } from "./helpers";

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
});

const WRONG = `${ORIGIN}/s/${"0".repeat(32)}`;

async function reply(url: string, init?: RequestInit) {
  const response = await SELF.fetch(url, { redirect: "manual", ...init });
  return { status: response.status, body: await response.text(), headers: [...response.headers] };
}

describe("a session", () => {
  it("has a long random ID and serves its page", async () => {
    const client = await Client.start();
    expect(client.session.id).toMatch(/^[0-9a-f]{32}$/);
    expect(client.session.base_url).toBe(`${ORIGIN}/s/${client.session.id}`);
    for (const path of ["/", "/pay/abc123"]) {
      const page = await reply(`${client.session.base_url}${path}`);
      expect(page.status).toBe(200);
      expect(page.body).toContain("No money moves");
    }
    const bare = await reply(client.session.base_url);
    expect(bare.status).toBe(308);
    expect((await reply(`${client.session.base_url}/nothing.js`)).status).toBe(404);
    expect((await reply(`${ORIGIN}/`)).body).toContain("No money moves");
  });

  it("puts the security headers on every reply and never allows another website", async () => {
    const client = await Client.start();
    const base = client.session.base_url;
    const cross = { Origin: "https://evil.example" };
    const replies = await Promise.all([
      reply(`${ORIGIN}/`),
      reply(`${base}/`),
      reply(base),
      reply(`${base}/_latih/view`),
      reply(`${base}/_latih/keys`, { headers: cross }),
      reply(`${base}/_latih/command`, { method: "OPTIONS", headers: cross }),
      reply(`${base}/v1.0/qr/qr-mpm-query`, { method: "POST" }),
      reply(`${ORIGIN}/api/sessions`, { method: "OPTIONS", headers: cross }),
      reply(WRONG),
    ]);
    for (const each of replies) {
      const headers = new Headers(each.headers);
      expect(headers.get("Referrer-Policy")).toBe("no-referrer");
      expect(headers.get("Content-Security-Policy")).toContain("default-src 'self'");
      expect(headers.get("X-Content-Type-Options")).toBe("nosniff");
      expect(headers.get("Cache-Control")).toBe("no-store");
      expect(headers.get("Strict-Transport-Security")).toBeTruthy();
      expect(each.headers.filter(([name]) => name.startsWith("access-control-"))).toEqual([]);
    }
  });

  it("refuses another website on the control routes, and forms", async () => {
    const client = await Client.start();
    const base = client.session.base_url;
    const evil = { Origin: "https://evil.example" };
    expect((await reply(`${base}/_latih/keys`, { headers: evil })).status).toBe(403);
    expect((await post(`${base}/_latih/command`, { type: "reset" }, evil)).status).toBe(403);
    expect((await post(`${base}/_latih/target`, { url: APP }, { Origin: "null" })).status).toBe(403);
    expect((await post(`${ORIGIN}/api/sessions`, "", { ...evil, "CF-Connecting-IP": newAddress() })).status).toBe(403);
    expect((await post(`${base}/_latih/command`, { type: "reset" }, { Origin: ORIGIN })).status).toBe(200);
    for (const route of ["command", "demo", "target"]) {
      const form = { "Content-Type": "application/x-www-form-urlencoded" };
      expect((await post(`${base}/_latih/${route}`, "a=1", form)).status).toBe(415);
    }
    // A browser cannot use the SNAP routes either.
    const snap = await post(`${base}/v1.0/access-token/b2b`, {}, evil);
    expect(snap.status).toBe(401);
  });

  it("keeps no address of the visitor and quotes no input in errors", async () => {
    const client = await Client.start();
    const address = "203.0.113.77";
    await post(`${client.session.base_url}/v1.0/qr/qr-mpm-query`, {}, { "CF-Connecting-IP": address, "X-Real-IP": address });
    expect(JSON.stringify(await client.view())).not.toContain(address);
    const refused = await client.command({ type: client.keys.client_secret });
    expect(refused.status).toBe(400);
    expect(await refused.text()).not.toContain(client.keys.client_secret);
  });

  it("logs nothing", async () => {
    const lines = ["log", "info", "warn", "error", "debug"] as const;
    const spies = lines.map((name) => vi.spyOn(console, name));
    const { client } = await withApp();
    await client.pay(await client.createQr());
    await client.settled();
    for (const spy of spies) expect(spy).not.toHaveBeenCalled();
  });

  it("answers a wrong ID and an ended session in the same way", async () => {
    const client = await Client.start();
    const base = client.session.base_url;
    const paths = ["", "/", "/_latih/view", "/_latih/keys", "/pay/x", "/v1.0/access-token/b2b"];
    const wrong = await Promise.all(paths.map((path) => reply(WRONG + path)));
    expect(wrong[0].status).toBe(404);
    expect((await reply(`${ORIGIN}/s/short/_latih/view`)).body).toBe(wrong[0].body);

    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(Date.now() + 24 * 60 * 60 * 1000);
    const ended = await Promise.all(paths.map((path) => reply(base + path)));
    expect(ended).toEqual(wrong);
  });

  it("is deleted by its alarm after 24 hours", async () => {
    const client = await Client.start();
    await client.createQr();
    const stub = stubOf(client.session.id);
    await runInDurableObject(stub, async (_, state) => {
      const alarm = await state.storage.getAlarm();
      expect(alarm).toBeLessThanOrEqual(Date.now() + 24 * 60 * 60 * 1000);
      expect(alarm).toBeGreaterThan(Date.now() + 23 * 60 * 60 * 1000);
    });
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(Date.now() + 24 * 60 * 60 * 1000);
    expect(await runDurableObjectAlarm(stub)).toBe(true);
    await runInDurableObject(stub, async (_, state) => {
      expect([...(await state.storage.list())]).toEqual([]);
      expect(state.storage.kv.get("sandbox")).toBeUndefined();
      expect(await state.storage.getAlarm()).toBeNull();
    });
  });

  it("is not made by asking for an unknown ID", async () => {
    await reply(`${WRONG}/_latih/view`);
    await runInDurableObject(stubOf("0".repeat(32)), async (_, state) => {
      expect([...(await state.storage.list())]).toEqual([]);
    });
  });
});

describe("limits", () => {
  /** Holds the clock at the start of this minute, so that one window is counted. */
  function oneMinute() {
    const start = Math.floor(Date.now() / 60_000) * 60_000;
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(start);
  }

  // The limiter runs outside this file and counts by the minute of the real clock.
  it("on new sessions for each visitor", { timeout: 30_000 }, async () => {
    const left = 60_000 - (Date.now() % 60_000);
    if (left < 10_000) await new Promise((done) => setTimeout(done, left + 100));
    const create = (address: string) => post(`${ORIGIN}/api/sessions`, "", { "CF-Connecting-IP": address });
    const statuses = [];
    for (let i = 0; i < 6; i++) statuses.push((await create("192.0.2.1")).status);
    expect(statuses).toEqual([201, 201, 201, 201, 201, 429]);
    expect((await create("192.0.2.2")).status).toBe(201);
  });

  it("count an IPv6 /64 as one visitor", () => {
    expect(visitor("2001:db8:1:2:3:4:5:6")).toBe("2001:db8:1:2");
    expect(visitor("2001:db8:1:2::9")).toBe("2001:db8:1:2");
    expect(visitor("2001:db8::9")).toBe("2001:db8:0:0");
    expect(visitor("192.0.2.1")).toBe("192.0.2.1");
  });

  it("on the size of a body", async () => {
    const client = await Client.start();
    const large = "a".repeat(64 * 1024 + 1);
    for (const path of ["/_latih/command", "/v1.0/qr/qr-mpm-generate"]) {
      expect((await post(client.session.base_url + path, large)).status).toBe(413);
    }
  });

  it("on the requests of one session, without touching another", async () => {
    const busy = await Client.start();
    const quiet = await Client.start();
    oneMinute();
    let last = 0;
    for (let i = 0; i < 301; i++) last = (await SELF.fetch(`${busy.session.base_url}/_latih/view`)).status;
    expect(last).toBe(429);
    expect((await SELF.fetch(`${quiet.session.base_url}/_latih/view`)).status).toBe(200);
  });

  it("on the callbacks of one session", async () => {
    const { app, client } = await withApp();
    const reference = await client.createQr();
    oneMinute();
    await client.pay(reference);
    for (let i = 0; i < 70; i++) {
      const notify = await client.command({ type: "qris", action: "notify", reference_no: reference });
      expect(notify.status).toBe(200);
    }
    await vi.waitFor(() => expect(app.callbacks().length).toBe(60), { timeout: 15_000 });
    await new Promise((done) => setTimeout(done, 500));
    expect(app.callbacks()).toHaveLength(60);
  });

  it("are the hosted limits of the simulator", async () => {
    const client = await Client.start();
    for (let i = 0; i < 27; i++) await client.createQr();
    expect((await client.view()).payments).toHaveLength(25);
    expect(bindings.CALLBACKS_ENABLED).toBe("true");
  });
});

describe("a person who opens a session that is not there", () => {
  const browser = { headers: { Accept: "text/html,*/*" } };

  it("is sent to the start page, for a wrong ID and an ended one alike", async () => {
    const client = await Client.start();
    const wrong = await reply(`${WRONG}/`, browser);
    expect(wrong.status).toBe(303);
    expect(new Headers(wrong.headers).get("Location")).toBe("/?ended");
    expect(await reply(`${ORIGIN}/s/short/`, browser)).toEqual(wrong);
    expect((await reply(`${client.session.base_url}/`, browser)).status).toBe(200);

    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(Date.now() + 24 * 60 * 60 * 1000);
    expect(await reply(`${client.session.base_url}/`, browser)).toEqual(wrong);
  });
});
