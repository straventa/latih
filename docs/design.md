# Design

How the parts of Latih fit together. The product and its order are in [plan.md](plan.md).

## One simulator, three places to run it

```
crates/latih-core/      signatures, callback verifier, explain
crates/latih-sandbox/   the simulated provider, as a plain state machine
crates/latih/           the command: init, check, explain, up
crates/latih-wasm/      the core and the simulator for JavaScript
web/                    the screens, built once for all three places
worker/                 the hosted sandbox (Cloudflare Worker)
spec/vectors.json       signature test cases for every language
```

| Place | Runs the simulator in | Reaches the developer's app |
|---|---|---|
| Public demo (GitHub Pages) | the browser | no; offers the callback as a `curl` command |
| `latih up` | the command, on 127.0.0.1:8520 | yes, on this computer |
| Hosted sandbox | a Durable Object for each session | yes, at a public address the developer has proved is theirs |

## The simulator has no input or output

`latih-sandbox` opens no socket, reads no clock and makes no random numbers. The program around it passes these in. The three places therefore behave the same, and a test can replay hours of retries at once.

```rust
impl Sandbox {
    pub fn new(config: Config) -> Result<Sandbox, ConfigError>;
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
- `Config` holds the keys, a 32-byte seed, the callback address and the limits. Tokens and references come from HMAC(seed, counter): repeatable in a test, impossible to guess from outside.
- The simulated clock is `now` plus an offset. `Command::AdvanceClock` changes the offset.
- Every list has a maximum length and drops its oldest entry.

Each product is one module with its own routes, states and commands. Token handling, signature checks, `X-EXTERNAL-ID` rules, the request log and callback retries are written once and shared.

## Products

1. Dynamic QRIS
2. Virtual accounts, including the bank asking the app about a bill
3. E-wallet and direct debit, with a simulated approval page
4. Transfers and account checks

The exact routes, fields and codes, with their public sources, are in [contracts.md](contracts.md). Where those sources disagree, the choice is in [assumptions.md](assumptions.md).

## The control API

The screens and the command line use the same routes, under `/_latih`:

| Route | Does |
|---|---|
| `GET /_latih/view` | returns `View` as JSON |
| `POST /_latih/command` | runs one `Command`, given as JSON |
| `GET /_latih/keys` | returns the values the app needs, on request |

The web code calls one `Transport` interface with two forms: the wasm module in the page, or these routes. No screen knows which one it has.

## Rules for the local simulator

- It listens on 127.0.0.1. Any other address needs a token.
- Every route checks `Host`, which stops DNS rebinding.
- A request with an `Origin` other than its own page is refused, and no CORS header is ever sent.
- Commands need `Content-Type: application/json`, so another website's form cannot send one.
- Callbacks go to loopback addresses unless `--allow-target` names another host.

## Rules for the hosted sandbox

The hosted sandbox sends requests to addresses that strangers type in. It is built so that it cannot be used against anyone else.

- **Session:** an unguessable ID, no account, deleted after 24 hours. Its API address is `/s/<id>`. The signed path does not include that prefix.
- **Proof of ownership:** before the first callback, Latih reads `/.well-known/latih-challenge` on the target and expects the session's code. It is checked again each hour.
- **Targets:** HTTPS on port 443, a public host name, no IP address, no redirect, and never the sandbox itself.
- **Limits:** on sessions for each visitor, requests and callbacks for each session, body size, waiting time and stored entries.
- **Answers from the app:** only the status and the first 2 KB of a JSON body are kept.
- **Off switch:** one setting stops all callbacks.

## Every page says it is a test

QR content starts with `LATIH-TEST-` and is not a valid payment QR. Every screen, report and callback log says that no money moves. No page asks for a real key: the simulator makes its own, and the signature checker works without any network call.
