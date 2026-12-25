const MESSAGES = {
  "bad-public-key": "not an RSA public key in PEM (BEGIN PUBLIC KEY)",
  "bad-private-key": "not an RSA private key in PKCS#8 PEM (BEGIN PRIVATE KEY)",
  "key-too-short": "the RSA key is shorter than 2048 bits",
  "blank-secret": "the client secret is blank",
  "secret-is-pem": "the client secret is a PEM key, not a shared secret",
  "no-client-id": "the client ID is blank",
  "no-access-token": "HMAC signing needs an access token",
  "malformed-body": "the body ends inside a JSON string",
  "malformed-request": "the request is not made of a method, a path, headers and raw body bytes",
  "repeated-header": "a signed header is there more than once",
  "bad-token-response": "the token response has no accessToken or no expiresIn above zero",
  "bad-service-code": "the service code is not two digits",
} as const;

export type ErrorCode = keyof typeof MESSAGES;

/** Never quotes a key, a secret, a token or a body. */
export class LatihError extends Error {
  readonly code: ErrorCode;

  constructor(code: ErrorCode) {
    super(MESSAGES[code]);
    this.name = "LatihError";
    this.code = code;
  }
}
