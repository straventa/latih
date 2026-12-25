// Lets `wrangler dev` call an app on this computer. Only wrangler.local.jsonc
// loads this folder, and the sandbox must itself be served on 127.0.0.1, which a
// deployed Worker never is.

const HERE = "127.0.0.1";
const APP = /^http:\/\/127\.0\.0\.1:\d{1,5}(\/[!-~]*)?$/;

/** The address, if both it and the sandbox are on this computer. */
export function localTarget(address: string, ownHost: string): URL | null {
  if (ownHost !== HERE || !APP.test(address) || /[\\#]/.test(address) || !URL.canParse(address)) return null;
  return new URL(address);
}
