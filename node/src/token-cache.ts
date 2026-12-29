import { LatihError } from "./error.js";

/** How long before the end a token is replaced, at most half of its life. */
const EARLY_SECONDS = 60;

export interface TokenResponse {
  accessToken: string;
  /** Seconds, as a SNAP response writes it: "900". */
  expiresIn: string | number;
}

/** Keeps one access token, and makes one request however many callers wait. */
export class TokenCache {
  #fetchToken: () => Promise<TokenResponse>;
  #token?: { value: string; refreshAt: number; expiresAt: number };
  #pending?: Promise<string>;

  /** Give the request in `fetchToken` a time limit: every caller waits for it. */
  constructor(fetchToken: () => Promise<TokenResponse>) {
    this.#fetchToken = fetchToken;
  }

  /** If an early renewal fails, the old token is given while it lasts. */
  get(): Promise<string> {
    if (this.#token && Date.now() < this.#token.refreshAt) {
      return Promise.resolve(this.#token.value);
    }
    this.#pending ??= this.#refresh()
      .catch((error: unknown) => {
        if (this.#token && Date.now() < this.#token.expiresAt) return this.#token.value;
        throw error;
      })
      .finally(() => (this.#pending = undefined));
    return this.#pending;
  }

  /** Call when the provider refuses a token. A newer one is kept. */
  forget(token: string): void {
    if (this.#token?.value === token) this.#token = undefined;
  }

  async #refresh(): Promise<string> {
    const asked = Date.now();
    const reply = await this.#fetchToken();
    const life = Number(reply?.expiresIn);
    const value = reply?.accessToken;
    if (typeof value !== "string" || !value.trim() || !(life > 0 && Number.isFinite(life))) {
      throw new LatihError("bad-token-response");
    }
    const early = Math.min(EARLY_SECONDS, life / 2);
    this.#token = { value, refreshAt: asked + (life - early) * 1000, expiresAt: asked + life * 1000 };
    return value;
  }
}
