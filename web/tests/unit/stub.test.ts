import assert from "node:assert/strict";
import { fileURLToPath } from "node:url";
import { after, test } from "node:test";
import { httpTransport } from "../../src/transport.ts";
import { explain, stringToSign } from "../../src/wasm/latih_wasm.js";
import { stub } from "../stub.ts";

// Port 0: any free port. The simulator is made for the port given, so ask first.
const { createServer } = await import("node:net");
const port = await new Promise<number>((done) => {
  const probe = createServer().listen(0, "127.0.0.1", () => {
    const { port } = probe.address() as { port: number };
    probe.close(() => done(port));
  });
});
const server = stub(fileURLToPath(new URL("..", import.meta.url)), port, "/s/abc/", "hosted");
after(() => server.close());
const transport = httpTransport(`http://127.0.0.1:${port}/s/abc/`);

test("the control routes of docs/design.md", async () => {
  assert.deepEqual((await transport.view()).payments, []);
  const made = await transport.command({ type: "sample", product: "qris" });
  const view = await transport.view();
  assert.equal(view.payments[0].reference_no, made.reference_no);
  await transport.command(view.payments[0].actions[0]);
  // The stand-in app did not make the sample order, so it says there is none.
  assert.equal((await transport.view()).callbacks[0].status, 404);
  assert.equal((await transport.keys()).client_id, "latih-client");
  await assert.rejects(transport.command({ type: "qris", action: "pay", reference_no: "none" }), /no such payment/);
});

test("a sample payment of every product", async () => {
  await transport.command({ type: "reset" });
  for (const product of ["qris", "va", "debit", "transfer"]) await transport.command({ type: "sample", product });
  assert.deepEqual((await transport.view()).payments.map((p) => p.product), ["qris", "va", "debit", "transfer"]);
});

test("a command needs JSON and no other origin", async () => {
  const url = `http://127.0.0.1:${port}/s/abc/_latih/command`;
  assert.equal((await fetch(url, { method: "POST", body: '{"type":"reset"}' })).status, 415);
  const headers = { "Content-Type": "application/json", Origin: "https://elsewhere.example" };
  assert.equal((await fetch(url, { method: "POST", headers, body: '{"type":"reset"}' })).status, 403);
});

test("the checker is told the string that was signed by mistake", async () => {
  const body = new TextEncoder().encode("{}");
  const parts = { type: "symmetric", method: "POST", path: "/a", access_token: "t", timestamp: "2026-12-25T10:00:00+07:00" };
  const wrong = stringToSign(JSON.stringify(parts), body);
  const bytes = new TextEncoder();
  const key = await crypto.subtle.importKey("raw", bytes.encode("secret-1"), { name: "HMAC", hash: "SHA-512" }, false, ["sign"]);
  const signature = btoa(String.fromCharCode(...new Uint8Array(await crypto.subtle.sign("HMAC", key, bytes.encode(wrong)))));
  const found = JSON.parse(explain(JSON.stringify({ ...parts, path: "/a?x=1", signature, key: "secret-1", base_url: null }), body));
  assert.equal(found.valid, false);
  assert.equal(found.signed, wrong);
});
