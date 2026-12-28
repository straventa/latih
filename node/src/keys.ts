import { createPrivateKey, createPublicKey, type KeyObject, X509Certificate } from "node:crypto";
import { LatihError } from "./error.js";

function rsa(pem: string, type: "public" | "private"): KeyObject {
  const failed = new LatihError(`bad-${type}-key`);
  // Node would also take a public key out of a private one, so check the label.
  const label = `-----BEGIN ${type.toUpperCase()} KEY-----`;
  if (typeof pem !== "string" || !pem.trimStart().startsWith(label)) throw failed;
  let key: KeyObject;
  try {
    key = type === "public" ? createPublicKey(pem) : createPrivateKey(pem);
  } catch {
    throw failed;
  }
  if (key.asymmetricKeyType !== "rsa") throw failed;
  if ((key.asymmetricKeyDetails?.modulusLength ?? 0) < 2048) throw new LatihError("key-too-short");
  return key;
}

export const publicKey = (pem: string) => rsa(pem, "public");
export const privateKey = (pem: string) => rsa(pem, "private");

/** The bytes of exact base64, or null. `Buffer.from` alone skips what it cannot read. */
export function fromBase64(text: string): Buffer | null {
  const bytes = Buffer.from(text, "base64");
  return bytes.toString("base64") === text ? bytes : null;
}

/** Whether the text is a key pasted without its PEM lines, padded or not. */
function isBareKey(text: string): boolean {
  const unpadded = (base64: string) => base64.replace(/=+$/, "");
  const der = Buffer.from(text, "base64");
  if (!der.length || unpadded(der.toString("base64")) !== unpadded(text)) return false;
  return [
    () => createPublicKey({ key: der, format: "der", type: "spki" }),
    () => createPrivateKey({ key: der, format: "der", type: "pkcs8" }),
    // The older RSA forms and a certificate give the public key away too.
    () => createPublicKey({ key: der, format: "der", type: "pkcs1" }),
    () => createPrivateKey({ key: der, format: "der", type: "pkcs1" }),
    () => new X509Certificate(der),
  ].some((parse) => {
    try {
      parse();
      return true;
    } catch {
      return false;
    }
  });
}

/** A provider's public key is known to everyone, so it must never be the secret. */
export function secret(text: string): string {
  // White space, quotes and a byte order mark.
  const bare = typeof text === "string" ? text.replace(/[\s"'\ufeff]/g, "") : "";
  if (!bare) throw new LatihError("blank-secret");
  if (text.includes("-----BEGIN") || isBareKey(bare)) throw new LatihError("secret-is-pem");
  return text;
}
