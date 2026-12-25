import type { Command, Outcome, View } from "./types.ts";

/** How the screens reach the simulator: in the page, or over HTTP. */
export interface Transport {
  view(): Promise<View>;
  command(command: Command): Promise<Outcome>;
  keys(): Promise<Record<string, unknown>>;
}

/** The control API under `<root>_latih/`, as in docs/design.md. */
export function httpTransport(root: string): Transport {
  async function call<T>(path: string, init?: RequestInit): Promise<T> {
    const response = await fetch(`${root}_latih/${path}`, { ...init, cache: "no-store", redirect: "error" });
    const text = await response.text();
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
