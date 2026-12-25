// One object for each target host, shared by every session, so that many
// sessions together cannot flood a host with ownership checks.

import { DurableObject } from "cloudflare:workers";
import type { Env } from "./env";

export const CHECKS_PER_MINUTE = 20;

interface Window {
  start: number;
  count: number;
}

export class Host extends DurableObject<Env> {
  /** Counts one check, or `false` if this minute has no more. */
  async take(): Promise<boolean> {
    const now = Date.now();
    let window = this.ctx.storage.kv.get<Window>("checks");
    const fresh = !window || now - window.start >= 60_000;
    if (!window || fresh) window = { start: now, count: 0 };
    if (window.count >= CHECKS_PER_MINUTE) return false;
    // Written before any `await`, so that checks at once are all counted.
    this.ctx.storage.kv.put("checks", { start: window.start, count: window.count + 1 });
    if (fresh) await this.ctx.storage.setAlarm(window.start + 60_000);
    return true;
  }

  /** Nothing about a host is kept after its minute. */
  async alarm(): Promise<void> {
    await this.ctx.storage.deleteAll();
  }
}
