import { LatihError } from "./error.js";
import { jakarta } from "./string-to-sign.js";
import type { VerifyReason } from "./verify.js";

/** Why a request is refused: by a verifier, or by your own checks. */
export type RejectReason =
  | VerifyReason
  | "bad-request"
  | "invalid-token"
  | "not-found"
  | "invalid-amount"
  | "internal";

export interface Reply {
  status: number;
  headers: Record<string, string>;
  body: string;
}

/** HTTP status, case code and message. */
const REFUSALS: Record<RejectReason, [number, string, string]> = {
  "bad-request": [400, "00", "Bad request"],
  "malformed-body": [400, "00", "Bad request"],
  "malformed-request": [400, "00", "Bad request"],
  "malformed-timestamp": [400, "01", "Invalid field format"],
  "repeated-header": [400, "01", "Invalid field format"],
  "missing-signature": [400, "02", "Invalid mandatory field"],
  "missing-timestamp": [400, "02", "Invalid mandatory field"],
  "bad-signature": [401, "00", "Unauthorized"],
  "wrong-client-id": [401, "00", "Unauthorized"],
  "stale-timestamp": [401, "00", "Unauthorized"],
  "missing-token": [401, "01", "Invalid token"],
  "invalid-token": [401, "01", "Invalid token"],
  "not-found": [404, "01", "Transaction not found"],
  "invalid-amount": [404, "13", "Invalid amount"],
  internal: [500, "00", "General error"],
};

function reply(
  status: number,
  service: string,
  caseCode: string,
  message: string,
  fields?: object,
): Reply {
  if (!/^\d\d$/.test(service)) throw new LatihError("bad-service-code");
  const responseCode = `${status}${service}${caseCode}`;
  return {
    status,
    headers: { "Content-Type": "application/json", "X-TIMESTAMP": jakarta() },
    // Last, so that no field can replace them.
    body: JSON.stringify({ ...fields, responseCode, responseMessage: message }),
  };
}

/** Success. `service` is the callback's own code: 52 QRIS, 25 virtual account, 56 e-wallet. */
export function ack(service: string, fields?: object): Reply {
  return reply(200, service, "00", "Successful", fields);
}

export function reject(reason: RejectReason, service: string): Reply {
  let [status, caseCode, message] = REFUSALS[reason] ?? REFUSALS.internal;
  // Virtual account services name the bill instead.
  if (reason === "not-found" && (service === "24" || service === "25")) {
    [caseCode, message] = ["12", "Invalid bill or virtual account"];
  }
  return reply(status, service, caseCode, message);
}
