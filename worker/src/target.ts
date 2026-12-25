// Every request this Worker sends goes through this file. Strangers type the
// addresses in, so see "Rules for the hosted sandbox" in docs/design.md.

import { readStart } from "./bytes";

const TIMEOUT_MS = 10_000;
/** Bytes of an answer that are read: all the simulator accepts (`max_body`). The log keeps 2 KB. */
const ANSWER_BYTES = 64 * 1024;
/** Names that do not lead to a public server, and other Workers. */
const REFUSED_NAMES = ["localhost", "local", "internal", "arpa", "workers.dev"];

/** One call to the app, as the simulator gives it. */
export interface Delivery {
  id: number;
  method: string;
  url: string;
  headers: [string, string][];
  body: string;
  timeout_ms: number;
}

export type Result = { status: number; body: Uint8Array } | { failed: string };

const within = (host: string, name: string) => host === name || host.endsWith(`.${name}`);

/** The parsed address if Latih may call it, else why it may not. */
export function checkTarget(address: string, ownHost: string): URL | string {
  // The URL parser forgives much; only plain text is given to it.
  if (address.length > 2048 || !/^https:\/\/[!-~]+$/i.test(address) || /[\\#]/.test(address)) {
    return "the address must be a plain https URL";
  }
  if (!URL.canParse(address)) return "the address must be a plain https URL";
  const url = new URL(address);
  if (url.username || url.password) return "the address must hold no user name";
  if (url.port) return "only port 443 is allowed";
  // The parser writes every notation of an IPv4 address in digits, and IPv6 in
  // brackets, so a name of this form is not an IP address.
  const host = url.hostname;
  const labels = host.split(".");
  const named = labels.length > 1 && labels.every((label) => /^[a-z0-9-]{1,63}$/.test(label));
  if (host.length > 253 || !named || !/^[a-z]/.test(labels[labels.length - 1])) {
    return "the host must be a public DNS name, not an IP address or a single word";
  }
  if (REFUSED_NAMES.some((name) => within(host, name))) return "this host name is not allowed";
  if (within(host, ownHost)) return "the sandbox cannot call itself";
  return url;
}

/** Sends one request. A redirect is a failure and is not followed. */
async function call(url: URL, init: RequestInit, limit: number, keep: (response: Response) => number): Promise<Result> {
  const signal = AbortSignal.timeout(Math.min(limit, TIMEOUT_MS));
  try {
    const response = await fetch(url.href, { ...init, redirect: "manual", signal });
    if (response.status >= 300 && response.status < 400) {
      await response.body?.cancel();
      return { failed: "the address answered with a redirect, which is not followed" };
    }
    return { status: response.status, body: await readStart(response.body, keep(response)) };
  } catch {
    // The error text is not kept: it may quote the request.
    return { failed: signal.aborted ? "no answer in time" : "the request failed" };
  }
}

/** Whether the host shows the session's code, which only its owner can put there. */
export async function showsCode(origin: string, code: string): Promise<boolean> {
  const url = new URL("/.well-known/latih-challenge", origin);
  const result = await call(url, {}, TIMEOUT_MS, () => 128);
  return "status" in result && result.status === 200 && new TextDecoder().decode(result.body).trim() === code;
}

/** Sends a callback. Only the status and a JSON answer come back. */
export function send(url: URL, delivery: Delivery): Promise<Result> {
  const init = { method: delivery.method, headers: delivery.headers, body: delivery.body };
  const keep = (response: Response) =>
    /json/i.test(response.headers.get("Content-Type") ?? "") ? ANSWER_BYTES : 0;
  return call(url, init, delivery.timeout_ms, keep);
}
