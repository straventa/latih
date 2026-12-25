/** The public site: the simulator and a demo shop, both in this page. */
import { snapAmount } from "./format.ts";
import type { Transport } from "./transport.ts";
import type { Command, Order, Outcome, Product, View } from "./types.ts";
import { loadWasm } from "./wasm.ts";
import { DemoApp, Sandbox } from "./wasm/latih_wasm.js";

export type Signing = "rsa" | "hmac";

export interface Demo extends Transport {
  create(product: Product, amount: string): Promise<string | null>;
  orders(): Order[];
  setBuggy(buggy: boolean): void;
  setSigning(signing: Signing): void;
  readonly buggy: boolean;
  readonly signing: Signing;
}

/** The demo shop is in this page; this is where curl copies would be sent. */
const SHOP = "http://127.0.0.1:3000";

function pem(label: string, der: ArrayBuffer): string {
  const base64 = btoa(String.fromCharCode(...new Uint8Array(der)));
  return `-----BEGIN ${label}-----\n${base64.match(/.{1,64}/g)!.join("\n")}\n-----END ${label}-----\n`;
}

/** A test key pair that lives as long as the page. */
async function keyPair(): Promise<{ private: string; public: string }> {
  const algorithm = { name: "RSASSA-PKCS1-v1_5", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" };
  const pair = await crypto.subtle.generateKey(algorithm, true, ["sign", "verify"]);
  return {
    private: pem("PRIVATE KEY", await crypto.subtle.exportKey("pkcs8", pair.privateKey)),
    public: pem("PUBLIC KEY", await crypto.subtle.exportKey("spki", pair.publicKey)),
  };
}

export async function demo(publicUrl: string): Promise<Demo> {
  const [app, provider, other] = await Promise.all([keyPair(), keyPair(), keyPair(), loadWasm()]);
  const random = (length: number) => [...crypto.getRandomValues(new Uint8Array(length))];
  const clientSecret = random(24).map((b) => b.toString(16).padStart(2, "0")).join("");
  const sandbox = new Sandbox(
    JSON.stringify({
      client_id: "latih-demo-client",
      client_secret: clientSecret,
      app_public_key: app!.public,
      provider_private_key: provider!.private,
      other_private_key: other!.private,
      seed: random(32),
      callback_base_url: SHOP,
      public_url: publicUrl,
    }),
  );
  const shop = new DemoApp(
    JSON.stringify({
      client_id: "latih-demo-client",
      client_secret: clientSecret,
      private_key: app!.private,
      provider_public_key: provider!.public,
      callback_signing: "rsa",
    }),
  );
  let buggy = false;
  let signing: Signing = "rsa";

  /** Sends what is due to the shop and gives its answers back. */
  function deliver(): void {
    for (let round = 0; round < 10; round++) {
      const due = JSON.parse(sandbox.takeDue(Date.now())) as { id: number }[];
      if (!due.length) return;
      for (const delivery of due) {
        const answer = JSON.parse(shop.answer(JSON.stringify(delivery), Date.now())) as { status: number; body: string };
        sandbox.delivered(delivery.id, answer.status, new TextEncoder().encode(answer.body), Date.now());
      }
    }
  }

  return {
    async view() {
      deliver();
      return JSON.parse(sandbox.view(Date.now())) as View;
    },
    async command(command: Command) {
      const outcome = JSON.parse(sandbox.command(JSON.stringify(command), Date.now())) as Outcome;
      deliver();
      return outcome;
    },
    async keys() {
      return {};
    },
    async create(product, amount) {
      const value = snapAmount(amount) ?? "25000.00";
      const type = { qris: "create_qris", va: "create_va", debit: "create_debit", transfer: "create_transfer" }[product];
      const reply = JSON.parse(shop.perform(sandbox, JSON.stringify({ type, amount: value }), Date.now())) as { status: number; body: string };
      deliver();
      const body = JSON.parse(reply.body) as { responseMessage?: string; referenceNo?: string; virtualAccountData?: { virtualAccountNo?: string } };
      // 4xx and 5xx: the product refused, or a forced reply was set.
      if (reply.status >= 400) throw new Error(body.responseMessage ?? `HTTP ${reply.status}`);
      return body.referenceNo ?? body.virtualAccountData?.virtualAccountNo ?? null;
    },
    orders: () => JSON.parse(shop.orders()) as Order[],
    setBuggy(next) {
      buggy = next;
      shop.setBuggy(next);
    },
    setSigning(next) {
      signing = next;
      sandbox.setConfig(JSON.stringify({ callback_signing: next }));
      shop.setSigning(next);
    },
    get buggy() {
      return buggy;
    },
    get signing() {
      return signing;
    },
  };
}
