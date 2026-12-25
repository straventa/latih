import type { Command, Outcome, View } from "./types.ts";

/** How the screens reach the simulator: in the page, or over HTTP. */
export interface Transport {
  view(): Promise<View>;
  command(command: Command): Promise<Outcome>;
  keys(): Promise<Record<string, unknown>>;
}

/** The control routes want the token of `latih up`, or got a wrong one. */
export class Locked extends Error {}

const TOKEN = "latih-token";

/** Kept until the tab closes. */
export const saveToken = (token: string): void => sessionStorage.setItem(TOKEN, token);

/** The control API under `<root>_latih/`, as in docs/design.md. */
export function httpTransport(root: string): Transport {
  async function call<T>(path: string, init?: RequestInit): Promise<T> {
    const headers = new Headers(init?.headers);
    // The unit tests run this outside a browser, where there is no storage.
    const token = globalThis.sessionStorage?.getItem(TOKEN);
    if (token) headers.set("Authorization", `Bearer ${token}`);
    const response = await fetch(`${root}_latih/${path}`, { ...init, headers, cache: "no-store", redirect: "error" });
    const text = await response.text();
    if (response.status === 401) throw new Locked(errorText(text));
    if (!response.ok) throw new Error(errorText(text) || `HTTP ${response.status}`);
    return JSON.parse(text) as T;
  }
  return {
    view: () => call("view"),
    command: (command) =>
      call("command", { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(command) }),
    keys: () => call("keys"),
  };
}

/** The message of a refusal: plain text, or JSON with `error` or `message`. */
export function errorText(body: string): string {
  try {
    const parsed = JSON.parse(body) as { error?: unknown; message?: unknown };
    const found = parsed.error ?? parsed.message;
    return typeof found === "string" ? found : "";
  } catch {
    return body.slice(0, 200);
  }
}
