import { createHmac, timingSafeEqual, verify, type KeyObject } from "node:crypto";
import { LatihError } from "./error.js";
import { fromBase64, publicKey, secret } from "./keys.js";
import { join, minify, sha256, unixSeconds } from "./string-to-sign.js";

/** As Node's `request.headers`, a plain object, or a Fetch `Headers`. */
export type RequestHeaders =
  | Record<string, string | string[] | undefined>
  | { get(name: string): string | null };

export interface CallbackRequest {
  method: string;
  /** Relative URL with its query, exactly as received. */
  path: string;
  headers: RequestHeaders;
  /** The raw bytes received, never a parsed object. */
  body: Uint8Array;
}

/** Which key matched. `next` means the sender has already changed keys. */
export type KeySlot = "current" | "next";

export type VerifyReason =
  | "missing-signature"
  | "missing-timestamp"
  | "missing-token"
  | "wrong-client-id"
  | "malformed-timestamp"
  | "stale-timestamp"
  | "malformed-body"
  | "malformed-request"
  | "repeated-header"
  | "bad-signature";

export interface Callback {
  /** The exact bytes the signature covers. Parse these, not the received ones. */
  body: Buffer;
  key: KeySlot;
  /** No signature covers these. Never find duplicates by them. */
  unsigned: { externalId?: string; partnerId?: string; channelId?: string };
  /** HMAC only: look it up in the tokens you issued. Hidden from logs. */
  accessToken?: string;
}

type Refused = { ok: false; reason: VerifyReason };

export type VerifyResult = { ok: true; callback: Callback } | Refused;
export type TokenResult = { ok: true; key: KeySlot } | Refused;

/** Too far from now, either way, for a token request. */
const TOKEN_MAX_AGE_SECONDS = 300;

/** Every value of a header, whatever the case of its name. */
function values(headers: RequestHeaders, name: string): unknown[] {
  if (typeof headers !== "object" || headers === null) throw new LatihError("malformed-request");
  if (typeof headers.get === "function") {
    const value = headers.get(name);
    return value === null || value === undefined ? [] : [value];
  }
  return Object.entries(headers)
    .filter(([key]) => key.toLowerCase() === name)
    .flatMap(([, value]) => value)
    .filter((value) => value !== undefined);
}

/** A header that may be there once. Blank counts as missing. */
function single(headers: RequestHeaders, name: string): string | undefined {
  const found = values(headers, name);
  if (found.length > 1) throw new LatihError("repeated-header");
  const [value] = found;
  if (value === undefined) return undefined;
  if (typeof value !== "string") throw new LatihError("malformed-request");
  return value.trim() ? value : undefined;
}

function signatureOf(headers: RequestHeaders): string | undefined {
  const signature = single(headers, "x-signature");
  // Node and Fetch join a repeated header with ", ". Base64 has no comma.
  if (signature?.includes(",")) throw new LatihError("repeated-header");
  return signature;
}

function reasonOf(error: unknown): Refused {
  if (error instanceof LatihError) return { ok: false, reason: error.code as VerifyReason };
  throw error;
}

const refuse = (reason: VerifyReason): Refused => ({ ok: false, reason });

/** Whether the decoded signature is right for the string. */
type Check = (text: string, signature: Buffer) => boolean;

const rsaCheck = (key: KeyObject): Check => (text, signature) =>
  verify("sha256", Buffer.from(text), key, signature);

const hmacCheck = (clientSecret: string): Check => (text, signature) => {
  const right = createHmac("sha512", clientSecret).update(text).digest();
  return right.length === signature.length && timingSafeEqual(right, signature);
};

function matching(checks: Check[], text: string, signature: Buffer): KeySlot | null {
  const at = checks.findIndex((check) => check(text, signature));
  return at < 0 ? null : at === 0 ? "current" : "next";
}

function checksFor(make: (key: string) => Check, current: string, next?: string): Check[] {
  return next === undefined ? [make(current)] : [make(current), make(next)];
}

/**
 * Verifies transaction callbacks. You choose RSA or HMAC; it is never guessed
 * from the request. A callback has no age limit, because a provider may resend
 * the same one for hours, but its X-TIMESTAMP must have the SNAP form.
 */
export class Verifier {
  #checks: Check[];
  #symmetric: boolean;

  /** `key` is the provider's public key in PEM for `rsa`, the client secret for `hmac`. */
  constructor(options: { mode: "rsa" | "hmac"; key: string; nextKey?: string }) {
    const { mode, key, nextKey } = options;
    if (mode !== "rsa" && mode !== "hmac") throw new TypeError('mode is "rsa" or "hmac"');
    this.#symmetric = mode === "hmac";
    const make = this.#symmetric
      ? (text: string) => hmacCheck(secret(text))
      : (text: string) => rsaCheck(publicKey(text));
    this.#checks = checksFor(make, key, nextKey);
  }

  /**
   * Tries the received bytes, then the minified body. With HMAC, this says
   * nothing about whether the access token was ever issued: check that after.
   */
  verify(request: CallbackRequest): VerifyResult {
    try {
      return this.#verify(request);
    } catch (error) {
      return reasonOf(error);
    }
  }

  #verify(request: CallbackRequest): VerifyResult {
    const { method, path, headers, body } = request ?? {};
    if (typeof method !== "string" || typeof path !== "string" || !(body instanceof Uint8Array)) {
      return refuse("malformed-request");
    }
    const signature = signatureOf(headers);
    if (!signature) return refuse("missing-signature");
    const timestamp = single(headers, "x-timestamp");
    if (!timestamp) return refuse("missing-timestamp");
    // The signed string joins with ":", so a free-form time could fit two requests.
    if (unixSeconds(timestamp) === null) return refuse("malformed-timestamp");
    let accessToken: string | undefined;
    if (this.#symmetric) {
      const authorization = single(headers, "authorization") ?? "";
      accessToken = /^bearer (.+)$/is.exec(authorization)?.[1].trim();
      // With ":" in it, part of the signed path could pass for the token.
      if (!accessToken || accessToken.includes(":")) return refuse("missing-token");
    }
    const decoded = fromBase64(signature);
    if (!decoded) return refuse("bad-signature");

    const match = (bytes: Buffer): VerifyResult | null => {
      const text = join(method, path, accessToken, sha256(bytes), timestamp);
      const key = matching(this.#checks, text, decoded);
      if (!key) return null;
      const unsigned = (name: string) => values(headers, name).find((v) => typeof v === "string");
      const callback: Callback = {
        body: bytes,
        key,
        unsigned: {
          externalId: unsigned("x-external-id") as string | undefined,
          partnerId: unsigned("x-partner-id") as string | undefined,
          channelId: unsigned("channel-id") as string | undefined,
        },
      };
      Object.defineProperty(callback, "accessToken", { value: accessToken });
      return { ok: true, callback };
    };
    // A copy, so that a later change to the request cannot change what was checked.
    const received = Buffer.from(body);
    return match(received) ?? match(minify(received)) ?? refuse("bad-signature");
  }
}

/** Verifies access token requests, which are always signed with RSA. */
export class TokenVerifier {
  #clientId: string;
  #checks: Check[];

  /**
   * Takes the one client to accept and its public keys in PEM. A signature alone
   * does not say whom a request was meant for.
   */
  constructor(options: { clientId: string; key: string; nextKey?: string }) {
    if (!options.clientId) throw new LatihError("no-client-id");
    this.#clientId = options.clientId;
    this.#checks = checksFor((pem) => rsaCheck(publicKey(pem)), options.key, options.nextKey);
  }

  verifyTokenRequest(request: { headers: RequestHeaders }, now = new Date()): TokenResult {
    try {
      const headers = request?.headers;
      const signature = signatureOf(headers);
      if (!signature) return refuse("missing-signature");
      const timestamp = single(headers, "x-timestamp");
      if (!timestamp) return refuse("missing-timestamp");
      if (single(headers, "x-client-key") !== this.#clientId) return refuse("wrong-client-id");
      const sent = unixSeconds(timestamp);
      if (sent === null) return refuse("malformed-timestamp");
      const age = Math.abs(Math.floor(now.getTime() / 1000) - sent);
      // Written so that an invalid `now` refuses.
      if (!(age <= TOKEN_MAX_AGE_SECONDS)) return refuse("stale-timestamp");
      const decoded = fromBase64(signature);
      const text = `${this.#clientId}|${timestamp}`;
      const key = decoded && matching(this.#checks, text, decoded);
      return key ? { ok: true, key } : refuse("bad-signature");
    } catch (error) {
      return reasonOf(error);
    }
  }
}
