# Latih hosted sandbox

The simulator as a Cloudflare Worker. Each session is one Durable Object with its own keys and is deleted after 24 hours. It is for testing only: no money moves. The rules it follows are in [docs/design.md](../docs/design.md).

## Use

| Request | Does |
|---|---|
| `POST /api/sessions` | makes a session and returns `base_url` |
| `<base_url>/v1.0/...` | the SNAP routes. The signed path does not include `/s/<id>` |
| `GET <base_url>/_latih/keys` | the values your app needs |
| `GET <base_url>/_latih/view` | payments, requests and callbacks |
| `POST <base_url>/_latih/command` | one command, as JSON |
| `POST <base_url>/_latih/demo` | one action of the demo app, as JSON |
| `POST <base_url>/_latih/signing` | `{"signing":"rsa"}` or `"hmac"`: how callbacks are signed |
| `POST <base_url>/_latih/target` | `{"url":"https://your.app/path"}` sets the callback address, `{"url":null}` removes it |
| `POST <base_url>/_latih/check` | asks your host for the challenge now and returns `{"owned", "reason"}` |

In a browser, `/` has a page with a button that makes a session. The session's Connect screen has a form for the callback address.

The address of a session is its only protection. Keep it to yourself.

To get callbacks, your app must answer `GET https://<its host>/.well-known/latih-challenge` with the session's `challenge_code` and nothing else. This is checked before the first callback and again each hour. After a failed check the host is not asked again for one minute.

A callback address must be `https` on port 443 with a public DNS name. IP addresses, local names, `workers.dev` and the sandbox itself are refused, redirects are not followed, the app has 5 seconds to answer, and only the status and a JSON answer of up to 64 KB are read; the log keeps 2 KB of it. A Worker cannot look up a name before calling it; Cloudflare [blocks names that resolve to private addresses](https://developers.cloudflare.com/workers/runtime-apis/fetch/#outbound-fetch-ip-protections).

## Limits

| What | Limit |
|---|---|
| New sessions for each visitor address (IPv6: each /64) | 5 a minute. Cloudflare counts [approximately, in each location](https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/) |
| Requests to one session | 300 a minute, of which 120 SNAP requests and 120 commands |
| Callbacks of one session | 60 a minute, and 500 in its day, token requests included |
| Ownership checks of one host, by all sessions together | 20 a minute |
| Ownership checks of one registrable domain (public suffix list), by all sessions together | 20 a minute |
| Ownership checks by one session, for "Check now" and callbacks | 3 a minute, 50 in its day |
| Request body | 64 KB |
| Stored entries | `Limits::hosted()` of the simulator |

There is no other limit for each day.

## Run it on your computer

Needs Node and the Rust toolchain.

```sh
npm ci
sh ../scripts/build-web.sh  # builds src/wasm and public/
npm run typecheck
npm test
npm run dev       # http://127.0.0.1:8787
```

An app on your computer cannot receive callbacks from that, as from a deployed Worker. To test with one, run `npx wrangler dev -c wrangler.local.jsonc --ip 127.0.0.1` and set the callback address to `http://127.0.0.1:<port>`. Never deploy with that file.

## Deploy

You need your own Cloudflare account.

```sh
npm ci
sh ../scripts/build-web.sh
npx wrangler login
npx wrangler deploy
```

`namespace_id` in `wrangler.jsonc` must not be used by another rate limit of your account. Turn on [Always Use HTTPS](https://developers.cloudflare.com/ssl/edge-certificates/additional-options/always-use-https/) if you use your own domain, so that a session address is never sent in clear text.

Logs are off in `wrangler.jsonc` because a logged address holds the session ID. The Worker itself writes no ID, key, body or visitor address to any log. `wrangler tail` and `wrangler dev` show request addresses on your screen; do not share that output.

## Cost

It runs on the Workers Free plan until a daily limit is reached; then requests fail until the next day and nothing is charged. The Workers Paid plan costs at least 5 US dollars a month and charges for use above what is included, so set a spending limit. Requests (static files too, as the Worker runs first), alarms, rows written and stored data are what count. Current prices: [Workers](https://developers.cloudflare.com/workers/platform/pricing/) and [Durable Objects](https://developers.cloudflare.com/durable-objects/platform/pricing/).

## Switch callbacks off

Set `"CALLBACKS_ENABLED": "false"` under `vars` in `wrangler.jsonc` and run `npx wrangler deploy`. Nothing is sent to any app after that, ownership checks too. Any value but `"true"` means off. The same variable can be changed in the Cloudflare dashboard, but the next deploy puts the file's value back.

## Delete everything

```sh
npx wrangler delete
```

This [deletes the Worker and the resources that belong to it](https://developers.cloudflare.com/workers/wrangler/commands/workers/#delete), with the data of all sessions. A single session deletes itself after 24 hours.
