import type { Session } from "./session";

export interface Env {
  SESSIONS: DurableObjectNamespace<Session>;
  ASSETS: Fetcher;
  NEW_SESSIONS: RateLimit;
  CALLBACKS_ENABLED: string;
}
