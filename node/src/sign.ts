import { createHmac, randomInt, sign } from "node:crypto";
import { LatihError } from "./error.js";
import { privateKey, secret } from "./keys.js";
import { jakarta, stringToSign, type Body } from "./string-to-sign.js";

/** HMAC with the client secret and an access token, or RSA with a private key and no token. */
export type SigningKey =
  | { clientSecret: string; accessToken: string; privateKey?: never }
  | { privateKey: string; clientSecret?: never; accessToken?: never };

const rsaSign = (pem: string, text: string) =>
  sign("sha256", Buffer.from(text), privateKey(pem)).toString("base64");

/** The headers of an access token request (service 73). */
export function signTokenRequest(options: {
  clientId: string;
  privateKey: string;
  timestamp?: string;
}) {
  const { clientId, timestamp = jakarta() } = options;
  return {
    "Content-Type": "application/json",
    "X-TIMESTAMP": timestamp,
    "X-CLIENT-KEY": clientId,
    "X-SIGNATURE": rsaSign(options.privateKey, stringToSign({ clientId, timestamp })),
  };
}

/**
 * The signed headers of a transaction. Send `body` as given here, and add
 * X-PARTNER-ID, X-EXTERNAL-ID and CHANNEL-ID, which no signature covers.
 */
export function signTransaction(
  options: { method: string; path: string; body: Body; timestamp?: string } & SigningKey,
): Record<string, string> {
  const { method, path, body, timestamp = jakarta(), accessToken } = options;
  const string = stringToSign({ method, path, body, accessToken, timestamp });
  const headers: Record<string, string> = {
    "Content-Type": "application/json",
    "X-TIMESTAMP": timestamp,
  };
  if (options.clientSecret === undefined) {
    headers["X-SIGNATURE"] = rsaSign(options.privateKey as string, string);
  } else {
    // Without a token this would not be the symmetric form.
    if (!accessToken?.trim()) throw new LatihError("no-access-token");
    const mac = createHmac("sha512", secret(options.clientSecret)).update(string);
    headers["X-SIGNATURE"] = mac.digest("base64");
    headers["Authorization"] = `Bearer ${accessToken}`;
  }
  return headers;
}

/** For tests: a callback as a provider sends it, ready for `Verifier.verify`. */
export function signedCallback(
  options: { path: string; body: Body | object; method?: string; timestamp?: string } & SigningKey,
) {
  const { method = "POST", path } = options;
  const raw = options.body;
  const body = Buffer.from(
    typeof raw === "string" || raw instanceof Uint8Array ? raw : JSON.stringify(raw),
  );
  const signed = signTransaction({ ...options, method, body });
  const headers: Record<string, string> = {
    "x-partner-id": "latih-test",
    "x-external-id": String(randomInt(1e14)),
    "channel-id": "95221",
  };
  // Lowercase, as `request.headers` has them in Node.
  for (const [name, value] of Object.entries(signed)) headers[name.toLowerCase()] = value;
  return { method, path, headers, body };
}
