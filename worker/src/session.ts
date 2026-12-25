// One session: a simulator, its keys and its alarm.
//
// Storage is read and written without `await`, and the simulator is one object
// in memory that is never copied. Requests that run while a callback is waiting
// therefore change the same state, and no change is lost.

import { DurableObject } from "cloudflare:workers";
import { getDomain } from "tldts";
import { randomHex } from "./bytes";
import type { Env } from "./env";
import { rsaKeyPair } from "./keys";
import { checkTarget, send, showsCode, type Delivery, type Result } from "./target";
import { DemoApp, hostedLimits, initSync, Sandbox } from "./wasm/latih_wasm.js";
// Wrangler imports this as a compiled module, not as the exports its types list.
import wasm from "./wasm/latih_wasm_bg.wasm";

initSync({ module: wasm as unknown as WebAssembly.Module });

const LIFE_MS = 24 * 60 * 60 * 1000;
/** How long one ownership check counts. */
const PROOF_MS = 60 * 60 * 1000;
/** How long a failed check is not repeated, so that a host is not asked over and over. */
const RECHECK_MS = 60 * 1000;
const REQUESTS_PER_MINUTE = 300;
/** A session lives one day, so this is its limit for the day. */
export const CALLBACKS_PER_DAY = 500;
/** Ownership checks of one session, so that naming many hosts floods none. */
export const CHECKS_PER_SESSION_MINUTE = 3;
export const CHECKS_PER_DAY = 50;

const NO_PROOF = "the host does not show the session's code at /.well-known/latih-challenge";
const OFF = "callbacks are switched off";

interface Stored {
  /** The host of the sandbox itself. */
  host: string;
  baseUrl: string;
  expiresAt: number;
  clientId: string;
  clientSecret: string;
  appPrivateKey: string;
  providerPublicKey: string;
  /** What the target must show to prove that it is the developer's. */
  code: string;
  target: string | null;
  signing: "rsa" | "hmac";
  /** Callbacks sent so far. */
  sent: number;
  proof: { host: string; owned: boolean; at: number } | null;
  /** Ownership checks made. `minute` is the one `inMinute` counts. */
  checks?: { minute: number; inMinute: number; total: number };
}

interface Live {
  stored: Stored;
  sandbox: Sandbox;
  demo: DemoApp | null;
}

export interface Call {
  method: string;
  /** Without the `/s/<id>` prefix, with the query. */
  path: string;
  headers: [string, string][];
  body: Uint8Array;
}

export interface Reply {
  status: number;
  /** Pairs of name and value. */
  headers: string[][];
  body: string;
  /** How long to wait before the reply is sent. */
  delayMs: number;
}

function json(status: number, body: string): Reply {
  return { status, headers: [["Content-Type", "application/json"]], body, delayMs: 0 };
}

export const errorReply = (status: number, error: string) => json(status, JSON.stringify({ error }));

export class Session extends DurableObject<Env> {
  private live: Live | null = null;
  private minute = 0;
  private requests = 0;

  async create(id: string, origin: string) {
    const [app, provider, other] = await Promise.all([rsaKeyPair(), rsaKeyPair(), rsaKeyPair()]);
    const stored: Stored = {
      host: new URL(origin).hostname,
      baseUrl: `${origin}/s/${id}`,
      expiresAt: Date.now() + LIFE_MS,
      clientId: `latih-${randomHex(8)}`,
      clientSecret: randomHex(32),
      appPrivateKey: app.privateKey,
      providerPublicKey: provider.publicKey,
      code: randomHex(16),
      target: null,
      signing: "rsa",
      sent: 0,
      proof: null,
    };
    const sandbox = new Sandbox(
      JSON.stringify({
        client_id: stored.clientId,
        client_secret: stored.clientSecret,
        app_public_key: app.publicKey,
        provider_private_key: provider.privateKey,
        other_private_key: other.privateKey,
        seed: Array.from(crypto.getRandomValues(new Uint8Array(32))),
        public_url: stored.baseUrl,
        allowed_callback_hosts: [],
        limits: JSON.parse(hostedLimits()),
      }),
    );
    this.live = { stored, sandbox, demo: null };
    this.save(this.live);
    await this.schedule(this.live);
    return {
      id,
      base_url: stored.baseUrl,
      page_url: `${stored.baseUrl}/`,
      expires_at: new Date(stored.expiresAt).toISOString(),
      challenge_code: stored.code,
    };
  }

  /** `null` if there is no such session, `"page"` if a static file answers. */
  async handle(call: Call): Promise<Reply | "page" | null> {
    const live = await this.open();
    if (!live) return null;
    if (!this.count()) return errorReply(429, "too many requests in one minute");
    const path = call.path.split("?")[0];
    if (path.startsWith("/v1.0/")) return this.snap(live, call);
    if (path === "/_latih" || path.startsWith("/_latih/")) return this.control(live, call, path);
    return call.method === "GET" || call.method === "HEAD" ? "page" : errorReply(404, "not found");
  }

  async alarm(): Promise<void> {
    const live = await this.open();
    if (!live) return;
    const due = JSON.parse(live.sandbox.takeDue(Date.now())) as Delivery[];
    this.save(live);
    const checks = new Map<string, Promise<string | null>>();
    await Promise.all(
      due.map(async (delivery) => {
        const result = await this.deliver(live, delivery, checks);
        // The session may have ended while the app was answering.
        if (this.live !== live) return;
        if ("failed" in result) live.sandbox.failed(delivery.id, result.failed, Date.now());
        else live.sandbox.delivered(delivery.id, result.status, result.body, Date.now());
        this.save(live);
      }),
    );
    if (this.live === live) await this.schedule(live);
  }

  /** The session, unless there is none or it has ended. */
  private async open(): Promise<Live | null> {
    if (!this.live) {
      const stored = this.ctx.storage.kv.get<Stored>("session");
      const saved = this.ctx.storage.kv.get<string>("sandbox");
      if (!stored || !saved) return null;
      this.live = { stored, sandbox: Sandbox.load(saved), demo: null };
    }
    if (Date.now() < this.live.stored.expiresAt) return this.live;
    this.live = null;
    await this.ctx.storage.deleteAll();
    return null;
  }

  private save(live: Live): void {
    this.ctx.storage.kv.put("session", live.stored);
    this.ctx.storage.kv.put("sandbox", live.sandbox.save());
  }

  /** Wakes up for the next callback, or to delete the session. */
  private async schedule(live: Live): Promise<void> {
    const next = live.sandbox.nextDue() ?? live.stored.expiresAt;
    await this.ctx.storage.setAlarm(Math.min(next, live.stored.expiresAt));
  }

  private count(): boolean {
    const minute = Math.floor(Date.now() / 60_000);
    if (minute !== this.minute) {
      this.minute = minute;
      this.requests = 0;
    }
    this.requests += 1;
    return this.requests <= REQUESTS_PER_MINUTE;
  }

  private async snap(live: Live, call: Call): Promise<Reply> {
    const headers = JSON.stringify(call.headers);
    const answer = JSON.parse(live.sandbox.handle(call.method, call.path, headers, call.body, Date.now())) as {
      status: number;
      headers: [string, string][];
      body: string;
      delay_ms: number;
    };
    this.save(live);
    await this.schedule(live);
    return { status: answer.status, headers: answer.headers, body: answer.body, delayMs: answer.delay_ms };
  }

  private async control(live: Live, call: Call, path: string): Promise<Reply> {
    const header = (name: string) => call.headers.find(([n]) => n === name)?.[1];
    const origin = header("origin");
    if (origin !== undefined && origin !== new URL(live.stored.baseUrl).origin) {
      return errorReply(403, "requests from another website are refused");
    }
    const route = `${call.method} ${path}`;
    if (route === "GET /_latih/view") return json(200, live.sandbox.view(Date.now()));
    if (route === "GET /_latih/keys") return this.keys(live);
    const actions = {
      "POST /_latih/command": (body: string) => this.command(live, body),
      "POST /_latih/demo": (body: string) => this.demo(live, body),
      "POST /_latih/signing": (body: string) => this.signing(live, body),
      "POST /_latih/target": (body: string) => this.target(live, body),
      "POST /_latih/check": () => this.check(live),
    };
    if (!Object.hasOwn(actions, route)) return errorReply(404, "not found");
    if (!/^application\/json\s*(;|$)/i.test(header("content-type") ?? "")) {
      return errorReply(415, "Content-Type must be application/json");
    }
    let reply: Reply;
    try {
      reply = await actions[route as keyof typeof actions](new TextDecoder().decode(call.body));
    } catch (error) {
      // The simulator's messages never quote the input.
      return errorReply(400, error instanceof Error ? error.message : "the request was refused");
    }
    // The session may have ended while a host was being asked.
    if (this.live !== live) return errorReply(404, "not found");
    this.save(live);
    await this.schedule(live);
    return reply;
  }

  private keys({ stored }: Live): Reply {
    return json(
      200,
      JSON.stringify({
        base_url: stored.baseUrl,
        client_id: stored.clientId,
        client_secret: stored.clientSecret,
        private_key: stored.appPrivateKey,
        provider_public_key: stored.providerPublicKey,
        callback_url: stored.target,
        callback_signing: stored.signing,
        challenge_code: stored.code,
        session_ends_at: new Date(stored.expiresAt).toISOString(),
      }),
    );
  }

  private command(live: Live, body: string): Reply {
    return json(200, live.sandbox.command(body, Date.now()));
  }

  private demo(live: Live, body: string): Reply {
    const { stored } = live;
    live.demo ??= new DemoApp(
      JSON.stringify({
        client_id: stored.clientId,
        client_secret: stored.clientSecret,
        private_key: stored.appPrivateKey,
        provider_public_key: stored.providerPublicKey,
        callback_signing: stored.signing,
      }),
    );
    return json(200, live.demo.perform(live.sandbox, body, Date.now()));
  }

  /** Changes how callbacks are signed, for the simulator and the demo app. */
  private signing(live: Live, body: string): Reply {
    let signing: unknown;
    try {
      signing = (JSON.parse(body) as { signing?: unknown } | null)?.signing;
    } catch {
      return errorReply(400, "the body is not JSON");
    }
    if (signing !== "rsa" && signing !== "hmac") return errorReply(400, '"signing" must be "rsa" or "hmac"');
    live.sandbox.setConfig(JSON.stringify({ callback_signing: signing }));
    live.demo?.setSigning(signing);
    live.stored.signing = signing;
    return json(200, JSON.stringify({ callback_signing: signing }));
  }

  /** Asks the target for the challenge now, whatever an earlier check found. */
  private async check(live: Live): Promise<Reply> {
    const answer = (reason: string | null) => json(200, JSON.stringify({ owned: reason === null, reason }));
    if (this.env.CALLBACKS_ENABLED !== "true") return answer(OFF);
    if (!live.stored.target) return answer("no callback address is set");
    const url = this.allowed(live.stored.target, live.stored.host);
    if (typeof url === "string") return answer(url);
    return answer(await this.owns(live, url, true));
  }

  /** Sets or, with `null`, removes the callback address. */
  private target(live: Live, body: string): Reply {
    let address: unknown;
    try {
      address = (JSON.parse(body) as { url?: unknown } | null)?.url;
    } catch {
      return errorReply(400, "the body is not JSON");
    }
    let url: URL | null = null;
    if (address !== null) {
      if (typeof address !== "string") return errorReply(400, '"url" must be a text or null');
      const checked = this.allowed(address, live.stored.host);
      if (typeof checked === "string") return errorReply(400, checked);
      if (address.includes("?")) return errorReply(400, "the callback address must have no query");
      url = checked;
    }
    const target = url?.href ?? null;
    live.sandbox.setConfig(
      JSON.stringify({ callback_base_url: target, allowed_callback_hosts: url ? [url.hostname] : [] }),
    );
    // Only after the simulator accepted it.
    live.stored.target = target;
    return json(
      200,
      JSON.stringify({
        url: live.stored.target,
        challenge_url: url && `${url.origin}/.well-known/latih-challenge`,
        challenge_code: live.stored.code,
      }),
    );
  }

  /** Which addresses may be called. Only `worker/local/` changes this, on a developer's computer. */
  protected allowed(address: string, ownHost: string): URL | string {
    return checkTarget(address, ownHost);
  }

  /** Checks everything again for each send. */
  private async deliver(live: Live, delivery: Delivery, checks: Map<string, Promise<string | null>>): Promise<Result> {
    if (this.env.CALLBACKS_ENABLED !== "true") return { failed: OFF };
    const url = this.allowed(delivery.url, live.stored.host);
    if (typeof url === "string") return { failed: url };
    let check = checks.get(url.hostname);
    if (!check) {
      check = this.owns(live, url);
      checks.set(url.hostname, check);
    }
    const refused = await check;
    if (refused !== null) return { failed: refused };
    // Counted without an `await` in between, so that sends at once cannot pass.
    if (live.stored.sent >= CALLBACKS_PER_DAY) {
      return { failed: "this session has sent all the callbacks it may send in a day" };
    }
    live.stored.sent += 1;
    return send(url, delivery);
  }

  /** Counts one ownership check of this session, or says why there is none. */
  private countCheck(stored: Stored, now: number): string | null {
    const minute = Math.floor(now / 60_000);
    const checks = stored.checks ?? { minute, inMinute: 0, total: 0 };
    const inMinute = checks.minute === minute ? checks.inMinute : 0;
    if (checks.total >= CHECKS_PER_DAY) return "this session has made all the ownership checks it may make in a day";
    if (inMinute >= CHECKS_PER_SESSION_MINUTE) {
      return "this session has made too many ownership checks; try again in a minute";
    }
    // Counted without an `await` in between, so that checks at once cannot pass.
    stored.checks = { minute, inMinute: inMinute + 1, total: checks.total + 1 };
    return null;
  }

  /** `null` if the host is the developer's, else why nothing may be sent to it. */
  private async owns(live: Live, url: URL, fresh = false): Promise<string | null> {
    const { proof, code } = live.stored;
    const host = url.hostname;
    const now = Date.now();
    if (!fresh && proof?.host === host && now - proof.at < (proof.owned ? PROOF_MS : RECHECK_MS)) {
      return proof.owned ? null : NO_PROOF;
    }
    const limited = this.countCheck(live.stored, now);
    if (limited) return limited;
    // The host, then everything under its registrable domain, as one owner can
    // make any number of names there.
    const domain = getDomain(host, { allowPrivateDomains: true }) ?? host;
    for (const name of [host, `domain:${domain}`]) {
      if (!(await this.env.HOSTS.get(this.env.HOSTS.idFromName(name)).take())) {
        return "this host has had too many ownership checks; try again in a minute";
      }
    }
    const owned = await showsCode(url.origin, code);
    live.stored.proof = { host, owned, at: now };
    return owned ? null : NO_PROOF;
  }
}
