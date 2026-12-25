import init from "./wasm/latih_wasm.js";

let loaded: Promise<unknown> | undefined;

/** The module is loaded once. It holds the signature library and the simulator. */
export function loadWasm(): Promise<unknown> {
  loaded ??= init().catch((error: unknown) => {
    loaded = undefined;
    throw error;
  });
  return loaded;
}
