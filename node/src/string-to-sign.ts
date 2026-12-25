import { createHash } from "node:crypto";
import { LatihError } from "./error.js";

export type Body = Uint8Array | string;

/**
 * Removes JSON white space outside strings and changes nothing else. Parsing and
 * writing the JSON again could change the bytes, and so the signature.
 */
export function minify(body: Body): Buffer {
  const bytes = Buffer.from(body);
  const out = Buffer.alloc(bytes.length);
  let length = 0;
  let inString = false;
  let escaped = false;
  for (const byte of bytes) {
    if (inString) {
      if (escaped) escaped = false;
      else if (byte === 0x5c) escaped = true;
      else if (byte === 0x22) inString = false;
    } else {
      if (byte === 0x20 || byte === 0x09 || byte === 0x0d || byte === 0x0a) continue;
      inString = byte === 0x22;
    }
    out[length++] = byte;
  }
  if (inString) throw new LatihError("malformed-body");
  return out.subarray(0, length);
}

export const sha256 = (bytes: Uint8Array) => createHash("sha256").update(bytes).digest("hex");

/** What a signature covers: a token request, or a transaction with or without an access token. */
export type Signed =
  | { clientId: string; timestamp: string }
  | { method: string; path: string; body: Body; accessToken?: string; timestamp: string };

export function join(
  method: string,
  path: string,
  accessToken: string | undefined,
  hash: string,
  timestamp: string,
): string {
  const token = accessToken === undefined ? "" : `${accessToken}:`;
  return `${method}:${path}:${token}${hash}:${timestamp}`;
}

export function stringToSign(signed: Signed): string {
  if ("clientId" in signed) return `${signed.clientId}|${signed.timestamp}`;
  const { method, path, body, accessToken, timestamp } = signed;
  return join(method, path, accessToken, sha256(minify(body)), timestamp);
}

/** The time in Jakarta, as SNAP writes it. */
export function jakarta(now = Date.now()): string {
  return `${new Date(now + 7 * 3_600_000).toISOString().slice(0, 19)}+07:00`;
}

/** Seconds since 1970 for `YYYY-MM-DDTHH:MM:SS`, a fraction, then `Z` or an offset; else null. */
export function unixSeconds(timestamp: string): number | null {
  const found =
    /^(\d{4})-(\d\d)-(\d\d)T(\d\d):(\d\d):(\d\d)(?:\.\d+)?(?:Z|([+-])(\d\d):(\d\d))$/.exec(
      timestamp,
    );
  if (!found) return null;
  const [, year, month, day, hour, minute, second, sign, zoneHour = 0, zoneMinute = 0] = found;
  if (+hour > 23 || +minute > 59 || +second > 59 || +zoneHour > 23 || +zoneMinute > 59) return null;
  const date = new Date(0);
  date.setUTCFullYear(+year, +month - 1, +day);
  // A date that does not exist rolls over to another one.
  if (date.getUTCMonth() !== +month - 1 || date.getUTCDate() !== +day) return null;
  const offset = (+zoneHour * 3600 + +zoneMinute * 60) * (sign === "-" ? -1 : 1);
  return date.getTime() / 1000 + +hour * 3600 + +minute * 60 + +second - offset;
}
