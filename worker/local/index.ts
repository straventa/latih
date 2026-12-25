// The hosted sandbox for tests on this computer. Never deploy this file.

import worker from "../src/index";
import { Session as HostedSession } from "../src/session";
import { localTarget } from "./target";

export class Session extends HostedSession {
  protected override allowed(address: string, ownHost: string): URL | string {
    return localTarget(address, ownHost) ?? super.allowed(address, ownHost);
  }
}

export { Host } from "../src/host";
export default worker;
