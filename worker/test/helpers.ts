import { env, SELF } from "cloudflare:test";
import { expect, vi } from "vitest";
import type { Env } from "../src/env";

export const bindings = env as unknown as Env;
export const ORIGIN = "https://latih.example";
export const APP = "https://shop.example";
const CHALLENGE = "/.well-known/latih-challenge";

export interface Made {
  id: string;
  base_url: string;
  challenge_code: string;
}

export interface Keys {
  client_id: string;
  client_secret: string;
  private_key: string;
  provider_public_key: string;
  callback_url: string | null;
  challenge_code: string;
}

export interface Callback {
  outcome: string;
  status: number | null;
  answer: string;
  url: string;
}

export interface View {
  payments: { reference_no: string; status: string }[];
  requests: { headers: [string, string][]; status: number }[];
  callbacks: Callback[];
  waiting_callbacks: number;
}

let visitors = 0;
/** An address no other test in this file uses. */
export const newAddress = () => `198.51.100.${++visitors}`;

export function post(url: string, body: unknown, headers: Record<string, string> = {}) {
  return SELF.fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json", ...headers },
    body: typeof body === "string" ? body : JSON.stringify(body),
  });
}

export const stubOf = (id: string) => bindings.SESSIONS.get(bindings.SESSIONS.idFromName(id));

const base64 = (bytes: ArrayBuffer) => btoa(String.fromCharCode(...new Uint8Array(bytes)));
const unbase64 = (text: string) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
const derOf = (pem: string) => unbase64(pem.replace(/-----[^-]+-----|\s/g, ""));
const encode = (text: string) => new TextEncoder().encode(text);
const RSA = { name: "RSASSA-PKCS1-v1_5", hash: "SHA-256" };

async function sha256(body: string): Promise<string> {
  const hash = await crypto.subtle.digest("SHA-256", encode(body));
  return Array.from(new Uint8Array(hash), (b) => b.toString(16).padStart(2, "0")).join("");
}

export const timestamp = () => `${new Date(Date.now()).toISOString().slice(0, 19)}Z`;

/** A developer's app that calls the session, written without Latih's code. */
export class Client {
  private token = "";
  private sent = 0;

  private constructor(
    readonly session: Made,
    readonly keys: Keys,
  ) {}

  static async start(): Promise<Client> {
    const made = await post(`${ORIGIN}/api/sessions`, "", { "CF-Connecting-IP": newAddress() });
    expect(made.status).toBe(201);
    const session = await made.json<Made>();
    const keys = await (await SELF.fetch(`${session.base_url}/_latih/keys`)).json<Keys>();
    return new Client(session, keys);
  }

  private async getToken(): Promise<string> {
    const at = timestamp();
    const key = await crypto.subtle.importKey("pkcs8", derOf(this.keys.private_key), RSA, false, ["sign"]);
    const signature = await crypto.subtle.sign(RSA.name, key, encode(`${this.keys.client_id}|${at}`));
    const response = await post(
      `${this.session.base_url}/v1.0/access-token/b2b`,
      { grantType: "client_credentials" },
      { "X-TIMESTAMP": at, "X-CLIENT-KEY": this.keys.client_id, "X-SIGNATURE": base64(signature) },
    );
    expect(response.status).toBe(200);
    return (await response.json<{ accessToken: string }>()).accessToken;
  }

  /** A SNAP call signed with HMAC. The signed path has no `/s/<id>`. */
  async call(path: string, data: unknown, headers: Record<string, string> = {}): Promise<Response> {
    this.token ||= await this.getToken();
    const body = JSON.stringify(data);
    const at = timestamp();
    const secret = { name: "HMAC", hash: "SHA-512" };
    const key = await crypto.subtle.importKey("raw", encode(this.keys.client_secret), secret, false, ["sign"]);
    const signed = `POST:${path}:${this.token}:${await sha256(body)}:${at}`;
    return post(`${this.session.base_url}${path}`, body, {
      Authorization: `Bearer ${this.token}`,
      "X-TIMESTAMP": at,
      "X-SIGNATURE": base64(await crypto.subtle.sign("HMAC", key, encode(signed))),
      "X-PARTNER-ID": this.keys.client_id,
      "X-EXTERNAL-ID": `${Date.now()}${++this.sent}`,
      "CHANNEL-ID": "95221",
      ...headers,
    });
  }

  async createQr(partner = `order-${crypto.randomUUID()}`): Promise<string> {
    const response = await this.call("/v1.0/qr/qr-mpm-generate", {
      partnerReferenceNo: partner,
      amount: { value: "10000.00", currency: "IDR" },
      merchantId: "shop",
    });
    expect(response.status).toBe(200);
    return (await response.json<{ referenceNo: string }>()).referenceNo;
  }

  command(command: unknown) {
    return post(`${this.session.base_url}/_latih/command`, command);
  }

  async pay(reference: string): Promise<void> {
    const response = await this.command({ type: "qris", action: "pay", reference_no: reference });
    expect(response.status).toBe(200);
  }

  async setTarget(url: string | null): Promise<void> {
    expect((await post(`${this.session.base_url}/_latih/target`, { url })).status).toBe(200);
  }

  async view(): Promise<View> {
    return (await SELF.fetch(`${this.session.base_url}/_latih/view`)).json<View>();
  }

  /** The view, once `count` callbacks have an outcome. */
  settled(count = 1): Promise<View> {
    return vi.waitFor(
      async () => {
        const view = await this.view();
        expect(view.callbacks.filter((c) => c.outcome !== "waiting").length).toBeGreaterThanOrEqual(count);
        return view;
      },
      { timeout: 15_000, interval: 50 },
    );
  }
}

export interface Sent {
  url: URL;
  init: RequestInit;
}

/**
 * Stands in for every server the sandbox calls. `answer` replies to callbacks;
 * the challenge shows `code`.
 */
export function receivingApp() {
  const app = {
    code: null as string | null,
    calls: [] as Sent[],
    answer: (_sent: Sent): Response | Promise<Response> => Response.json({ responseCode: "2005200" }),
    callbacks: () => app.calls.filter((c) => c.url.pathname !== CHALLENGE),
    challenges: () => app.calls.filter((c) => c.url.pathname === CHALLENGE),
  };
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const sent = { url: new URL(input instanceof Request ? input.url : input), init: (init ?? {}) as RequestInit };
    app.calls.push(sent);
    if (sent.url.pathname !== CHALLENGE) return app.answer(sent);
    return app.code === null ? new Response("not found", { status: 404 }) : new Response(`${app.code}\n`);
  });
  return app;
}

/** Whether the provider signed this callback: `POST:path:hash:timestamp`. */
export async function signedByProvider(sent: Sent, publicKey: string): Promise<boolean> {
  const headers = new Headers(sent.init.headers);
  const key = await crypto.subtle.importKey("spki", derOf(publicKey), RSA, false, ["verify"]);
  const signed = `POST:${sent.url.pathname}:${await sha256(String(sent.init.body))}:${headers.get("X-TIMESTAMP")}`;
  return crypto.subtle.verify(RSA.name, key, unbase64(headers.get("X-SIGNATURE") ?? ""), encode(signed));
}

/** A session whose callbacks go to the receiving app. */
export async function withApp() {
  const app = receivingApp();
  const client = await Client.start();
  app.code = client.session.challenge_code;
  await client.setTarget(`${APP}/snap`);
  return { app, client };
}
