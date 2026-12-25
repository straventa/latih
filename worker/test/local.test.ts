// The test-only target of `wrangler dev`, and that production has none.

import { describe, expect, it } from "vitest";
import { localTarget } from "../local/target";
import { checkTarget } from "../src/target";
import production from "../wrangler.jsonc?raw";

const APP = "http://127.0.0.1:3000/snap";

describe("the local test target", () => {
  it("is an app on this computer, for a sandbox on this computer", () => {
    expect(localTarget(APP, "127.0.0.1")?.href).toBe(APP);
  });

  it("is nothing for a sandbox with a public name", () => {
    expect(localTarget(APP, "latih.example")).toBeNull();
  });

  it("is no other address", () => {
    for (const address of ["http://10.0.0.1:80/", "http://127.0.0.1.example:80/", "http://a@127.0.0.1:80/", "http://127.0.0.1/"]) {
      expect(localTarget(address, "127.0.0.1"), address).toBeNull();
    }
  });

  it("is not part of what is deployed", () => {
    expect(production).toContain('"main": "src/index.ts"');
    expect(checkTarget(APP, "127.0.0.1")).toBeTypeOf("string");
  });
});
