# Design

How the parts of Latih fit together. The product and its order are in [plan.md](plan.md).

## One simulator, three places to run it

```
crates/latih-core/      signatures, callback verifier, explain
crates/latih-snap/      the library for Rust apps: signing, replies, token reuse
crates/latih-sandbox/   the simulated provider, as a plain state machine
crates/latih/           the command: init, check, explain, up
crates/latih-wasm/      the core and the simulator for JavaScript
web/                    the screens, built once for all three places
node/ go/ java/ php/    the libraries, each with an example app
examples/node-receiver/ the app of the walkthrough in the README
worker/                 the hosted sandbox (Cloudflare Worker)
interop/                a second mock provider and the providers' SDKs, as tests
spec/vectors.json       signature test cases for every language
spec/replies.json       the answer that refuses a callback, for the libraries that send one
```

| Place | Runs the simulator in | Reaches the developer's app |
|---|---|---|
| Public demo, on GitHub Pages | the browser | no; offers the callback as a `curl` command |
| `latih up` | the command, on 127.0.0.1:8520 | yes, on this computer |
| Hosted sandbox (not deployed yet) | a Durable Object for each session | yes, at a public address the developer has proved is theirs |

## The simulator has no input or output

`latih-sandbox` opens no socket, reads no clock and makes no random numbers. The program around it passes these in. The three places therefore behave the same, and a test can replay hours of retries at once.

```rust
impl Sandbox {
    pub fn new(config: Config) -> Result<Sandbox, ConfigError>;
    /// The settings in use.
    pub fn config(&self) -> &Config;
    /// Changes the settings and keeps the state.
    pub fn set_config(&mut self, config: Config) -> Result<(), ConfigError>;
    /// A request from the developer's app to the provider.
    pub fn handle(&mut self, request: &Request, now: Millis) -> Response;
    /// An action from the screen, the command line or a test.
    pub fn command(&mut self, command: Command, now: Millis) -> Result<Outcome, CommandError>;
    /// Requests that must be sent to the app now.
    pub fn take_due(&mut self, now: Millis) -> Vec<Delivery>;
    /// What the app answered.
    pub fn delivered(&mut self, id: DeliveryId, result: DeliveryResult, now: Millis);
    /// When to call `take_due` next.
    pub fn next_due(&self) -> Option<Millis>;
    /// What a screen shows. Contains no key, secret or access token.
    pub fn view(&self, now: Millis) -> View;
}
```

- `Sandbox` can be saved and loaded with serde. The hosted sandbox stores it that way.
- `set_config` is not a `Command`, so a screen cannot set keys by accident. It drops the app's access token.
- `Command::Sample { product }` makes a payment of 25,000 rupiah without an app calling Latih. The screens of `latih up` and the hosted sandbox use it.
- `Config` holds the keys, a 32-byte seed, the callback address, the hosts an app may name as a callback address, the status of an accepted transfer and the limits. Tokens and references come from HMAC(seed, counter): repeatable in a test, impossible to guess from outside. The command and the pages make a new seed at each start, so that an app which keeps its orders never gets a reference twice.
- The simulated clock is `now` plus an offset. `Command::AdvanceClock` changes the offset, up to 10 years.
- The real clock, not the simulated one, is used for what involves a real party: the timestamp of the token request to the app, the 60 seconds a call may stay unanswered, and the limits for each minute.
- Every list has a maximum length and drops its oldest entry. Calls in flight also have a maximum: the rest wait.
- Requests, commands and calls to the app are each limited for each minute. A forced delay is at most 60 seconds.
- A product is told how every attempt at its notices ended, also when the notice was dropped, had no address or got no access token.
- A request body is not kept, only its SHA-256 and the few fields that are sent back. A log entry keeps 2 KB of each text and 8 KB of headers, counted as JSON, and hides the value of every header it does not know.
- `Limits::hosted()` keeps a full saved state under 2 MB, the most a Durable Object holds in one value. The default limits are for one computer and have no such bound. A test checks the hosted bound, and a new product must stay inside it.

Each product is one module with its own routes, states and commands. The rules that products with payments share (duplicate references, lookup by original ID, expiry, cancel and refunds) are in one module. Token handling, signature checks, `X-EXTERNAL-ID` rules, the request log and callback retries are written once and shared.

## The demo app

`DemoApp`, in `latih-sandbox`, is a small and correct merchant app: the other side of the simulator, also without input or output.

```rust
impl DemoApp {
    pub fn new(config: DemoConfig) -> Result<DemoApp, ConfigError>;
    /// Creates or queries something at the provider, as an app would.
    pub fn perform(&mut self, sandbox: &mut Sandbox, action: &DemoAction, now: Millis) -> Response;
    /// Answers a call from the provider: checks it, then credits the order.
    pub fn answer(&mut self, delivery: &Delivery, now: Millis) -> DeliveryResult;
    pub fn orders(&self) -> &VecDeque<DemoOrder>;
    pub fn set_signing(&mut self, signing: Signing);
    /// Skips the signature check and credits every notice, on purpose.
    pub fn set_buggy(&mut self, buggy: bool);
}
```

`DemoConfig` holds `client_id`, `client_secret`, the app's `private_key`, `provider_public_key` and `callback_signing`. The public site uses it as its shop. `latih up` uses it to answer callbacks when no app address is set, and for the orders it made.

## Products

1. Dynamic QRIS
2. Virtual accounts, including the bank asking the app about a bill
3. E-wallet and direct debit, with a simulated approval page
4. Transfers and account checks

The exact routes, fields and codes, with their public sources, are in [contracts.md](contracts.md). Where those sources disagree, the choice is in [assumptions.md](assumptions.md).

## The control API

The screens and the command line use the same routes, under `/_latih`. The hosted sandbox has them under `/s/<id>/_latih`.

| Route | Body | Answer | In |
|---|---|---|---|
| `GET /_latih/view` | | `View` | both |
| `POST /_latih/command` | one `Command`, such as `{"type":"sample","product":"qris"}` | `{"reference_no", "data"}` | both |
| `POST /_latih/demo` | one `DemoAction`, such as `{"type":"create_qris","amount":"10000.00"}` | `{"status", "body"}` of the provider's reply; `body` is text | both |
| `GET /_latih/keys` | | the values below | both |
| `POST /_latih/signing` | `{"signing":"rsa"}` or `"hmac"` | `{"callback_signing"}` | both |
| `POST /_latih/target` | `{"url":"..."}`, or `{"url":null}` to remove it | `{"url"}`; the hosted sandbox adds `challenge_url` and `challenge_code` | both |
| `POST /_latih/check` | `{}` | `{"owned", "reason"}`; `reason` is `null` when owned | hosted |

`View` holds `now`, `offset_seconds`, `next_reply`, `payments`, `requests`, `callbacks`, `waiting_callbacks` and `callback_signing`.

The keys are `client_id`, `client_secret`, `private_key` (the app's), `provider_public_key`, `callback_url`, `callback_signing` and `base_url`. `callback_url` is empty in `latih up` and `null` in the hosted sandbox when no address is set. The hosted sandbox adds `challenge_code` and `session_ends_at`. `latih up` leaves `private_key` out when the app uses its own key, and then `demo` answers 409.

A refusal has a status of 400 or more and `{"error": "..."}`.

The signing route changes the simulator and the demo app together, so RSA or HMAC is chosen in the same way on the local and hosted builds. The public site does the same inside the page.

The web code calls one `Transport` interface with two forms: the wasm module in the page, or these routes. The Connect screen, which only the last two have, also calls `target` and `check`.

## Rules for the local simulator

- It listens on 127.0.0.1. Any other address, or a `--public-url` whose host is not this computer, needs a token.
- Every route checks `Host`, which stops DNS rebinding.
- A request with an `Origin` other than its own page is refused, and no CORS header is ever sent.
- Commands need `Content-Type: application/json`, so another website's form cannot send one.
- Callbacks go to loopback addresses unless `--allow-target` names another host. The same list of hosts decides which address an app may give for one payment, and which one `POST /_latih/target` accepts. That address must be `http` without a user name or query, and never a metadata or link-local address.

## Rules for the hosted sandbox

The hosted sandbox sends requests to addresses that strangers type in. It is built so that it cannot be used against anyone else.

- **Start page:** `/` says what a session is, its life and its limits, and has one button that makes one (`POST /api/sessions`). A browser that opens a wrong or ended session is sent there, and is not told which of the two it was.
- **Session:** an unguessable ID, no account, deleted after 24 hours. Its API address is `/s/<id>`. The signed path does not include that prefix.
- **Proof of ownership:** before the first callback, Latih reads `/.well-known/latih-challenge` on the target and expects the session's code. It is checked again each hour, and when the developer presses "Check now".
- **Targets:** HTTPS on port 443, a public host name, no IP address, no redirect, and never the sandbox itself.
- **Limits:** on sessions for each visitor, requests and callbacks for each session, body size, waiting time and stored entries. A session sends 500 callbacks at most in its day.
- **One host, many sessions:** all sessions together ask one host for its challenge 20 times a minute at most. A Durable Object for each host name counts this and forgets it after the minute. All names under one registrable domain (public suffix list) share a second limit of the same size. Callbacks go only to a host that showed the session's code.
- **One session, many hosts:** a session makes 3 ownership checks a minute and 50 in its day at most, for "Check now" and for callbacks.
- **Answers from the app:** only the status and a JSON body are read, up to 64 KB. The log keeps 2 KB.
- **Off switch:** one setting stops all callbacks.

## Every page says it is a test

QR content starts with `LATIH-TEST-` and is not a valid payment QR. Every screen, report and callback log says that no money moves. No page asks for a real key: the simulator makes its own, and the signature checker works without any network call.
