import type { Demo } from "./demo.ts";
import type { Transport } from "./transport.ts";

/** What a screen is given. */
export type App = {
  /** The address the app is served at, ending in `/`. */
  root: string;
  /** The demo shop, on the public site only. */
  demo(): Promise<Demo> | null;
  transport(): Promise<Transport>;
};

/** A screen draws into `main` and returns what stops it. */
export type Screen = (main: HTMLElement, app: App) => () => void;

/** The root of the app: the address without the page or `pay/<reference>`. */
export function rootOf(pathname: string): string {
  const root = pathname.replace(/pay(\/[^/]*)?$/, "").replace(/[^/]*\.html$/, "");
  return root.endsWith("/") ? root : `${root}/`;
}

/** The reference of a pay page address. */
export function payReference(pathname: string): string | null {
  const found = /\/pay\/([^/]+)$/.exec(pathname);
  return found ? decodeURIComponent(found[1]) : null;
}
