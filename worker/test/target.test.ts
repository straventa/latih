import { runInDurableObject } from "cloudflare:test";
import { afterEach, describe, expect, it, vi } from "vitest";
import { CHECKS_PER_MINUTE } from "../src/host";
import { CALLBACKS_PER_DAY } from "../src/session";
import { checkTarget } from "../src/target";
import { APP, bindings, Client, ORIGIN, post, receivingApp, stubOf, withApp } from "./helpers";

afterEach(() => {
  vi.restoreAllMocks();
  vi.useRealTimers();
  bindings.CALLBACKS_ENABLED = "true";
});

const HOSTILE: Record<string, string[]> = {
  "not https": ["http://shop.example/", "ftp://shop.example/", "//shop.example/", "https:shop.example", "https:/\\shop.example"],
  "another port": ["https://shop.example:8443/", "https://shop.example:80/", "https://shop.example:0/"],
  "a user name": ["https://user@shop.example/", "https://user:pass@shop.example/", "https://shop.example@127.0.0.1/"],
  "IPv4 in any notation": [
    "https://127.0.0.1/",
    "https://10.0.0.1/",
    "https://169.254.169.254/latest/meta-data",
    "https://8.8.8.8/",
    "https://2130706433/",
    "https://0x7f000001/",
    "https://0x7f.0.0.1/",
    "https://0177.0.0.1/",
    "https://127.1/",
    "https://%31%32%37.0.0.1/",
    "https://127.0.0.1./",
    "https://１２７.０.０.１/",
    "https://127。0。0。1/",
  ],
  IPv6: ["https://[::1]/", "https://[::ffff:127.0.0.1]/", "https://[fd00::1]/", "https://[2606:4700::1111]/"],
  "a name that is not public": [
    "https://localhost/",
    "https://LOCALHOST/",
    "https://intranet/",
    "https://localhost./",
    "https://printer.local/",
    "https://db.internal/",
    "https://app.localhost/",
    "https://1.0.0.127.in-addr.arpa/",
    "https://metadata.google.internal/",
    "https://shop.example./",
    "https://shop..example/",
    "https://sh_op.example/",
  ],
  "the sandbox or a Worker": [
    "https://latih.example/s/abc",
    "https://LATIH.EXAMPLE/",
    "https://api.latih.example/",
    "https://latih-sandbox.someone.workers.dev/",
    "https://workers.dev/",
  ],
  "hidden text": ["https://shop.example/#x", "https://shop.example\\@127.0.0.1/", "https://shop.example/\n", " https://shop.example/"],
};

describe("the target rules", () => {
  it.each(Object.entries(HOSTILE))("refuse %s", (_, addresses) => {
    for (const address of addresses) {
      expect(checkTarget(address, "latih.example"), address).toBeTypeOf("string");
    }
  });

  it("allow a public https address", () => {
    for (const address of [APP, `${APP}:443/a/b?c=d`, "https://a-1.xn--p1ai/", "https://latih.example.org/"]) {
      expect(checkTarget(address, "latih.example"), address).toBeInstanceOf(URL);
    }
  });

  it("are applied when the address is set", async () => {
    const client = await Client.start();
    const url = `${client.session.base_url}/_latih/target`;
    for (const address of [...Object.values(HOSTILE).flat(), `${APP}/?a=1`, `${ORIGIN}/`, 7]) {
      expect((await post(url, { url: address })).status, String(address)).toBe(400);
    }
    expect((await post(url, "{")).status).toBe(400);
  });

  it("are applied again on every send", async () => {
    const { app, client } = await withApp();
    const reference = await client.createQr();
    // An address that got past the control route.
    await runInDurableObject(stubOf(client.session.id), (instance) => {
      const session = instance as unknown as { live: { sandbox: { setConfig(json: string): void } } };
      session.live.sandbox.setConfig(JSON.stringify({ callback_base_url: "https://127.0.0.1" }));
    });
    await client.pay(reference);
    const view = await client.settled();
    expect(view.callbacks[0]).toMatchObject({ outcome: "failed", status: null });
    expect(view.callbacks[0].answer).toContain("IP address");
    expect(app.calls).toEqual([]);
  });

  it("follow no redirect", async () => {
    const { app, client } = await withApp();
    app.answer = () => new Response(null, { status: 302, headers: { Location: "https://127.0.0.1/" } });
    await client.pay(await client.createQr());
    const view = await client.settled();
    expect(view.callbacks[0]).toMatchObject({ outcome: "failed" });
    expect(view.callbacks[0].answer).toContain("redirect");
    expect(app.callbacks()).toHaveLength(1);
  });

  it("stop waiting for a slow app", async () => {
    const { app, client } = await withApp();
    app.answer = ({ init }) =>
      new Promise((_, reject) => init.signal?.addEventListener("abort", () => reject(new Error("aborted"))));
    await client.pay(await client.createQr());
    const view = await client.settled();
    expect(view.callbacks[0]).toMatchObject({ outcome: "failed", answer: "no answer in time" });
  });

  it("keep at most 2 KB of a JSON answer, and nothing of another kind", async () => {
    const { app, client } = await withApp();
    app.answer = () => Response.json({ responseCode: "2005200", more: "a".repeat(100_000) });
    await client.pay(await client.createQr());
    const long = (await client.settled()).callbacks[0];
    expect(long.answer.length).toBeGreaterThan(1900);
    expect(long.answer.length).toBeLessThanOrEqual(2048);

    app.answer = () => new Response("<html>secret page</html>", { headers: { "Content-Type": "text/html" } });
    await client.pay(await client.createQr());
    expect((await client.settled(2)).callbacks[1]).toMatchObject({ status: 200, answer: "" });
  });
});

describe("proof of ownership", () => {
  async function paid(code: (right: string) => string | null) {
    const app = receivingApp();
    const client = await Client.start();
    app.code = code(client.session.challenge_code);
    await client.setTarget(APP);
    await client.pay(await client.createQr());
    return { app, client, view: await client.settled() };
  }

  it.each([
    ["missing", () => null],
    ["wrong", () => "0".repeat(32)],
    ["the right code with more text", (right: string) => `${right} and more`],
  ])("sends nothing when the challenge is %s", async (_, code) => {
    const { app, client, view } = await paid(code);
    expect(view.callbacks[0]).toMatchObject({ outcome: "failed" });
    expect(view.callbacks[0].answer).toContain("latih-challenge");
    expect(app.callbacks()).toEqual([]);
    // A host that failed is not asked again at once.
    await client.pay(await client.createQr());
    await client.settled(2);
    expect(app.challenges()).toHaveLength(1);
    expect(app.challenges()[0].init.redirect).toBe("manual");
  });

  it("is checked again each hour, and a withdrawn code stops the callbacks", async () => {
    const { app, client } = await paid((right) => right);
    await client.pay(await client.createQr());
    await client.settled(2);
    expect(app.challenges()).toHaveLength(1);

    app.code = null;
    await client.pay(await client.createQr());
    await client.settled(3);
    expect(app.callbacks()).toHaveLength(3);

    await runInDurableObject(stubOf(client.session.id), (instance) => {
      const session = instance as unknown as { live: { stored: { proof: { at: number } } } };
      session.live.stored.proof.at -= 60 * 60 * 1000;
    });
    await client.pay(await client.createQr());
    const view = await client.settled(4);
    expect(app.challenges()).toHaveLength(2);
    expect(app.callbacks()).toHaveLength(3);
    expect(view.callbacks[3]).toMatchObject({ outcome: "failed" });
  });
});

describe("the off switch", () => {
  it("stops the callbacks and the ownership checks", async () => {
    const { app, client } = await withApp();
    bindings.CALLBACKS_ENABLED = "false";
    await client.pay(await client.createQr());
    const view = await client.settled();
    expect(view.callbacks[0]).toMatchObject({ outcome: "failed", answer: "callbacks are switched off" });
    expect(app.calls).toEqual([]);
  });
});

describe("limits against flooding", () => {
  function oneMinute() {
    vi.useFakeTimers({ toFake: ["Date"] });
    vi.setSystemTime(Math.floor(Date.now() / 60_000) * 60_000);
  }

  it("on the callbacks of a session in its day", async () => {
    const { app, client } = await withApp();
    const reference = await client.createQr();
    await runInDurableObject(stubOf(client.session.id), (instance) => {
      (instance as unknown as { live: { stored: { sent: number } } }).live.stored.sent = CALLBACKS_PER_DAY - 1;
    });
    await client.pay(reference);
    await client.settled();
    await client.command({ type: "qris", action: "notify", reference_no: reference });
    const view = await client.settled(2);
    expect(app.callbacks()).toHaveLength(1);
    expect(view.callbacks[1]).toMatchObject({ outcome: "failed" });
    expect(view.callbacks[1].answer).toContain("in a day");
  });

  it("on the ownership checks of one host, across sessions", async () => {
    const app = receivingApp();
    const host = "https://flooded.example";
    const clients = [await Client.start(), await Client.start(), await Client.start()];
    for (const client of clients) await client.setTarget(host);
    oneMinute();
    const check = async (client: Client) =>
      (await post(`${client.session.base_url}/_latih/check`, {})).json<{ owned: boolean; reason: string }>();
    for (let i = 0; i < CHECKS_PER_MINUTE; i++) await check(clients[i % 2]);
    expect(app.challenges()).toHaveLength(CHECKS_PER_MINUTE);
    // A third session is refused too, for a check and for a callback.
    expect((await check(clients[2])).reason).toContain("too many ownership checks");
    await clients[2].pay(await clients[2].createQr());
    expect((await clients[2].settled()).callbacks[0].answer).toContain("too many ownership checks");
    expect(app.calls).toHaveLength(CHECKS_PER_MINUTE);
    vi.setSystemTime(Date.now() + 60_000);
    expect((await check(clients[2])).reason).toContain("latih-challenge");
  });
});

describe("check now and the signing", () => {
  it("says whether the code is there, whatever an earlier check found", async () => {
    const app = receivingApp();
    const client = await Client.start();
    const check = async () => (await post(`${client.session.base_url}/_latih/check`, {})).json();
    expect(await check()).toEqual({ owned: false, reason: "no callback address is set" });
    await client.setTarget("https://check.example");
    expect(await check()).toMatchObject({ owned: false });
    app.code = client.session.challenge_code;
    expect(await check()).toEqual({ owned: true, reason: null });
    bindings.CALLBACKS_ENABLED = "false";
    expect(await check()).toEqual({ owned: false, reason: "callbacks are switched off" });
  });

  it("signs callbacks with HMAC when asked", async () => {
    const { app, client } = await withApp();
    const url = `${client.session.base_url}/_latih/signing`;
    expect((await post(url, { signing: "md5" })).status).toBe(400);
    expect((await post(url, { signing: "hmac" })).status).toBe(200);
    app.answer = ({ url }) =>
      url.pathname.endsWith("/access-token/b2b")
        ? Response.json({ responseCode: "2007300", accessToken: "app-token", tokenType: "Bearer", expiresIn: "900" })
        : Response.json({ responseCode: "2005200" });
    await client.pay(await client.createQr());
    await client.settled(2);
    const sent = app.callbacks().at(-1)!;
    expect(new Headers(sent.init.headers).get("Authorization")).toBe("Bearer app-token");
  });
});
