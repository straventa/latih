import type { Host } from "./host";
import type { Session } from "./session";

export interface Env {
  SESSIONS: DurableObjectNamespace<Session>;
  HOSTS: DurableObjectNamespace<Host>;
  ASSETS: Fetcher;
  NEW_SESSIONS: RateLimit;
  CALLBACKS_ENABLED: string;
}
