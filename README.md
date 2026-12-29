# Latih

[Bahasa Indonesia](README.id.md)

Latih is two things:

- **Test your app** with the `latih` command: it plays the provider and sends your app right and wrong callbacks.
- **Integrate SNAP** with the library, in Node, Go, Java, PHP or Rust: it signs requests, reuses access tokens, and verifies and answers callbacks. [Integrate SNAP with the library](docs/guides/library.md).

Practise Indonesian payments before going live: dynamic QRIS, virtual accounts, e-wallet and transfers, including the callbacks that go wrong. It needs no bank account.

It runs on your computer and calls your app on `localhost`, so you need no tunnel. It covers SNAP callbacks only, not a provider's own older format, such as Midtrans's `signature_key` or Xendit's callback token.

Try it in your browser: **https://straventa.github.io/latih/**

**TEST - NOT A PAYMENT. No money moves. Unofficial, not related to ASPI or any bank.** Early work.

| Command | Does |
|---|---|
| `latih init` | makes test keys, a secret and `latih.toml` |
| `latih check` | sends your app right and wrong callbacks and reports pass or fail |
| `latih explain` | says why a signature is wrong |
| `latih up` | acts as the provider on your computer |

## Install

For a Mac with Apple silicon, or Linux on x86_64 or 64-bit ARM with glibc 2.34 or newer, such as Ubuntu 22.04 or Debian 12 (not Alpine). Download and unpack it:

```sh
case "$(uname -sm)" in
  "Darwin arm64") name=macos-arm64 ;;
  "Linux x86_64") name=linux-x86_64 ;;
  "Linux aarch64") name=linux-arm64 ;;
esac
curl -fLO "https://github.com/straventa/latih/releases/download/v0.2.0/latih-v0.2.0-$name.tar.gz"
tar -xzf "latih-v0.2.0-$name.tar.gz" latih
```

To see that this file was built by this repository, with the [GitHub CLI](https://cli.github.com):

```sh
gh attestation verify "latih-v0.2.0-$name.tar.gz" --repo straventa/latih
```

Then move the command to a folder on your `PATH`:

<!-- doc: as ./latih --version && ./latih check --help >help.txt && rm latih help.txt -->
```sh
sudo mkdir -p /usr/local/bin && sudo mv latih /usr/local/bin/
latih --version
```

Every file and its checksum are on the [release page](https://github.com/straventa/latih/releases/tag/v0.2.0). A file downloaded with a browser may be blocked by macOS, as it has no Apple signature; one from `curl` is not.

### With Rust

For any other computer; not tested on Windows. You need Rust 1.88 or newer. It builds Latih with its web page, which takes a few minutes:

<!-- doc: skip it installs the last release, not this code; the source install below is run -->
```sh
cargo install latih --locked
```

### From source

To change Latih, or to have what is newer than the last release. You need Rust (`rust-toolchain.toml` picks the version). In a clone of this repository:

<!-- doc: as (cd "$CLONE" && cargo install --debug --locked --path crates/latih --root "$LATIH_DOCS/installed" --no-track) && export PATH="$LATIH_DOCS/installed/bin:$PATH" -->
```sh
cargo install --locked --path crates/latih
```

For the web page of `latih up`, run `scripts/build-web.sh` before `cargo install`; it needs Node 22.12 or newer. Without it, `latih up` shows a plain page and everything else works. The screens are described in [web/README.md](web/README.md) and the hosted sandbox in [worker/README.md](worker/README.md).

## Five minutes

This uses the example app in [`examples/node-receiver`](examples/node-receiver), which needs Node 20 or newer. If you installed a release file, get the code first: `git clone --branch v0.2.0 https://github.com/straventa/latih`. Set `LATIH` to the folder of your clone, in every terminal you use:

```sh
export LATIH=/path/to/your/clone
```

### 1. Make the keys

```sh
mkdir demo && cd demo
latih init
```

It writes `latih.toml` and `.latih/`, and prints where the values your app needs are. Then open `latih.toml` and remove the `#` before `reconcile_path`.

<!-- doc: also sed -i.bak 's/^# reconcile_path/reconcile_path/' latih.toml -->

### 2. Start an app with a bug in it

<!-- doc: background http://127.0.0.1:3000 -->
```sh
BREAK=dedupe-external-id node $LATIH/examples/node-receiver/server.mjs
```

### 3. Check it

In a second terminal, in the same folder:

<!-- doc: exit 1 -->
```console
$ latih check
  pass         paid               2005200, 1 credit
  pass         raw-body           2005200, 1 credit
  pass         bad-signature      4015200, 0 credits
  pass         missing-signature  4005202, 0 credits
  pass         tampered-body      4015200, 0 credits
  pass         wrong-path         4015200, 0 credits
  pass         wrong-amount       4045213, 0 credits
  pass         not-paid           2005200, 0 credits
  pass         duplicate-same-id  2005200, 1 credit
  FAIL         duplicate-new-id   expected 1 credit, got 2
               Make originalReferenceNo unique, not X-EXTERNAL-ID.
  pass         concurrent         2005200, 1 credit
  pass         reordered          2005200, 1 credit
  skipped      forged-token       only for HMAC callbacks
  FAIL         late               expected 1 credit, got 2
               Credit once, whether the query or the callback tells you first.
  pass         dropped            1 credit

2 failed, 0 not checked. Unofficial test, not an ASPI or bank result.
TEST - NOT A PAYMENT
```

Stop the app, start it again without `BREAK`, and no scenario fails. To try HMAC callbacks, set `signing = "hmac"` in `latih.toml` and start the app with `LATIH_SIGNING=hmac`.

<!-- doc: stop -->
<!-- doc: also
node "$LATIH/examples/node-receiver/server.mjs" >app.log & app=$!
trap 'kill $app' EXIT
curl -s -o /dev/null --retry 30 --retry-delay 1 --retry-connrefused http://127.0.0.1:3000
for product in qris va ewallet transfer; do latih check --product $product; done
latih check --format json >/dev/null
kill $app; wait $app || true
sed -i.bak 's/^#* *signing = .*/signing = "hmac"/' latih.toml
LATIH_SIGNING=hmac node "$LATIH/examples/node-receiver/server.mjs" >app.log & app=$!
curl -s -o /dev/null --retry 30 --retry-delay 1 --retry-connrefused http://127.0.0.1:3000
latih check
-->

`--product va`, `ewallet` or `transfer` tests the other callbacks. `--format json` or `junit` is for CI. Exit code 0: all passed or skipped on purpose. 1: a check failed. 2: Latih could not run, or something was not checked.

### 4. Add Latih to your own app

To use the library in your app, follow [Integrate SNAP with the library](docs/guides/library.md). To test an app, the guides go through it step by step: [Express](docs/guides/express.md) or [Laravel](docs/guides/laravel.md). Then [run it in GitHub Actions](docs/guides/github-actions.md) and [fix a failed check](docs/guides/fix-failed-checks.md).

`latih check` needs two routes that must **never** be in a production build: one makes an unpaid order, one says how often it was credited. A third, optional one asks your app to query the status. `latih check --help` gives their exact JSON, and the example app shows them. Then set `app_url` and the paths in `latih.toml`. If your callbacks are on other paths, name them under `[callback_urls]`.

### 5. Act as the provider

<!-- doc: background http://127.0.0.1:8520 -->
```console
$ latih up
Latih listens on http://127.0.0.1:8520
TEST - NOT A PAYMENT. No money moves. Press Ctrl-C to stop.
```

Your app uses `http://127.0.0.1:8520` as the provider's address. Without an app, the built-in demo app can make a QR:

```console
$ curl -s http://127.0.0.1:8520/_latih/demo -H 'Content-Type: application/json' \
    -d '{"type":"create_qris","amount":"10000.00"}'
{"body":"{\"partnerReferenceNo\":\"demo-1798200399555000001\",\"qrContent\":\"LATIH-TEST-sPjIL0J7iB2flzOOYdO2\",\"referenceNo\":\"sPjIL0J7iB2flzOOYdO2\",\"responseCode\":\"2004700\",\"responseMessage\":\"Successful\"}","status":200}
```

Pay it with the reference you got. Latih then sends the callback:

```console
$ curl -s http://127.0.0.1:8520/_latih/command -H 'Content-Type: application/json' \
    -d '{"type":"qris","action":"pay","reference_no":"sPjIL0J7iB2flzOOYdO2"}'
{"data":null,"reference_no":"sPjIL0J7iB2flzOOYdO2"}
```

`GET /_latih/view` shows the payments, the requests and every callback with its answer. Each payment lists the actions allowed on it, ready to post. Account numbers that choose a result are in [docs/test-accounts.md](docs/test-accounts.md).

### Why is my signature wrong?

Put the request in a file as it was sent: the request line, such as `POST /v1.0/qr/qr-mpm-query`, the headers, an empty line and the body. For HMAC the headers include `Authorization: Bearer <token>`. Put the secret in an environment variable or a file:

<!-- doc: stop -->
<!-- doc: also
export SECRET=test-only-secret
node -e '
  const { createHash, createHmac } = require("node:crypto");
  const body = "{ \"originalReferenceNo\": \"1\" }";
  const hash = createHash("sha256").update(body).digest("hex");
  const text = `POST:/v1.0/qr/qr-mpm-query:test-token:${hash}:2026-01-15T10:00:00+07:00`;
  const signature = createHmac("sha512", process.env.SECRET).update(text).digest("base64");
  process.stdout.write(`POST /v1.0/qr/qr-mpm-query
Authorization: Bearer test-token
X-TIMESTAMP: 2026-01-15T10:00:00+07:00
X-SIGNATURE: ${signature}

${body}`);' >request.txt
-->
<!-- doc: exit 1 -->
```console
$ latih explain --request request.txt --secret-env SECRET
the body was hashed with its whitespace; minify it before hashing
Expected string to sign: POST:/v1.0/qr/qr-mpm-query:[hidden]:9afeb0f2b203f254312ec8ded441d0318b7c34c57f8695ede42d2215a30c0960:2026-01-15T10:00:00+07:00
TEST - NOT A PAYMENT
```

The exit code is 0 when the signature is right, 1 when it is wrong and 2 when it could not be checked. `latih explain --help` lists the other ways to give the request and the key.

<!-- doc: part docker -->
## In a container

Build the image in your clone. Run the other commands in an empty folder for your settings:

```sh
docker build -t latih /path/to/your/clone
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD":/data latih init
export LATIH_TOKEN="$(openssl rand -hex 16)"
```

<!-- doc: background http://127.0.0.1:8520 -->
```sh
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD":/data -e LATIH_TOKEN \
    -p 127.0.0.1:8520:8520 latih
```

The `/_latih` routes then need `Authorization: Bearer $LATIH_TOKEN`; the page asks for the token.

<!-- doc: also curl -sf -o /dev/null -H "Authorization: Bearer $LATIH_TOKEN" http://127.0.0.1:8520/_latih/view -->
<!-- doc: stop -->
Run `scripts/build-web.sh` before `docker build` to have the page in the image. To call an app on your computer, set `app_url = "http://host.docker.internal:3000"` in `latih.toml` and add `up --bind 0.0.0.0 --allow-target host.docker.internal` after the image name. On Linux, also add `--add-host host.docker.internal:host-gateway` to that command, and let your app listen on an address the container can reach.

<!-- doc: part -->
## Libraries

To verify callbacks, sign requests and reuse tokens in your own app. [Integrate SNAP with the library](docs/guides/library.md) shows every step in all five languages. It has no HTTP client and no provider addresses, and it covers SNAP only.

| Language | Install | Example app |
|---|---|---|
| Rust 1.88 or newer | `cargo add latih-snap --git https://github.com/straventa/latih`, not in release 0.2.0 ([README](crates/latih-snap/README.md)) | QRIS and e-wallet |
| Node 20 or newer | `npm install latih-snap` ([README](node/README.md)) | QRIS and virtual account |
| Go 1.26 or newer | `go get github.com/straventa/latih/go` ([README](go/README.md)) | QRIS and e-wallet |
| Java 11 or newer | `io.github.straventa:latih-snap:0.2.0` on Maven Central ([README](java/README.md)) | QRIS and e-wallet (Java 17) |
| PHP 8.2 or newer | `composer require straventa/latih-snap` ([README](php/README.md)) | QRIS and virtual account |

## Security checks

[![security](https://github.com/straventa/latih/actions/workflows/security.yml/badge.svg)](https://github.com/straventa/latih/actions/workflows/security.yml)

These open source scanners run on every push to `main`, on pull requests and once a week. Scanners find known problems only, and no outside person has reviewed the code.

| Scanned | Tool |
|---|---|
| Code and workflows | CodeQL (Rust, Go, Java, JavaScript and TypeScript, workflows; not PHP), Semgrep, zizmor |
| Dependencies with known flaws | cargo-deny, Trivy, OSV-Scanner, govulncheck, `npm audit`, `composer audit` |
| Licences and sources of dependencies | cargo-deny, Trivy |
| Secrets | gitleaks (whole history), Trivy |
| Dockerfile | Trivy, hadolint |

The settings, with the level at which each one fails the build and what it leaves out, are in [security.yml](.github/workflows/security.yml) and [checks.yml](.github/workflows/checks.yml).

## Limits

- Latih follows public SNAP documents. No provider or bank has checked it, and no real callback has been compared. Where the documents are silent or disagree, the choice is in [docs/assumptions.md](docs/assumptions.md). Passing is not a certification.
- No TLS. Latih calls `http` addresses only, and only this computer unless you name a host with `--allow-target`.
- `latih check` expects your app to credit an order before it answers the callback.
- `late` and `dropped` need an order that your create route made through Latih.
- The virtual account check tests the payment call, not the bill inquiry.
- `latih up` keeps everything in memory.
- QR content starts with `LATIH-TEST-`. No wallet can pay it.

## More

Callbacks shaped after a provider's public documents, unofficially: [docs/providers.md](docs/providers.md). Tests against a second mock provider and the providers' own SDKs: [docs/interop.md](docs/interop.md).

[docs/plan.md](docs/plan.md), [docs/design.md](docs/design.md), [docs/contracts.md](docs/contracts.md), [SECURITY.md](SECURITY.md), [CONTRIBUTING.md](CONTRIBUTING.md).

Licence: Apache 2.0.
