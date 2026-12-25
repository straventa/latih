# Latih

Practise Indonesian payments before going live: dynamic QRIS, virtual accounts, e-wallet and transfers, including the callbacks that go wrong. It needs no bank account.

**TEST - NOT A PAYMENT. No money moves. Unofficial, not related to ASPI or any bank.** Early work.

| Command | Does |
|---|---|
| `latih init` | makes test keys, a secret and `latih.toml` |
| `latih check` | sends your app right and wrong callbacks and reports pass or fail |
| `latih explain` | says why a signature is wrong |
| `latih up` | acts as the provider on your computer |

## Install from source

You need Rust (`rust-toolchain.toml` picks the version). In a clone of this repository:

```sh
cargo install --locked --path crates/latih
```

The web page of `latih up` is built into the command when you run `scripts/build-web.sh` first, which needs Node. Without it, `latih up` shows a plain page and everything else works. The screens are described in [web/README.md](web/README.md) and the hosted sandbox in [worker/README.md](worker/README.md).

## Five minutes

This uses the example app in [`examples/node-receiver`](examples/node-receiver), which needs Node 20 or newer. Set `LATIH` to the folder of your clone.

### 1. Make the keys

```sh
mkdir demo && cd demo
latih init
```

It writes `latih.toml` and `.latih/`, and prints where the values your app needs are. Then open `latih.toml` and remove the `#` before `reconcile_path`.

### 2. Start an app with a bug in it

```sh
BREAK=dedupe-external-id node $LATIH/examples/node-receiver/server.mjs
```

### 3. Check it

In a second terminal, in the same folder:

```console
$ latih check
  pass         paid               2005200, 1 credit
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

Stop the app, start it again without `BREAK`, and every scenario passes.

`--product va`, `ewallet` or `transfer` tests the other callbacks. `--format json` or `junit` is for CI. Exit code 0: all passed or skipped on purpose. 1: a check failed. 2: Latih could not run, or something was not checked.

### 4. Add the test routes to your own app

`latih check` needs two routes that must **never** be in a production build: one makes an unpaid order, one says how often it was credited. A third, optional one asks your app to query the status. `latih check --help` gives their exact JSON, and the example app shows them. Then set `app_url` and the paths in `latih.toml`. If your callbacks are on other paths, name them under `[callback_urls]`.

### 5. Act as the provider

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

Put the request in a file as it was sent, and the secret in an environment variable or a file:

```console
$ latih explain --request request.txt --secret-env SECRET
the body was hashed with its whitespace; minify it before hashing
Expected string to sign: POST:/v1.0/qr/qr-mpm-query:[hidden]:9afeb0f2b203f254312ec8ded441d0318b7c34c57f8695ede42d2215a30c0960:2026-01-15T10:00:00+07:00
TEST - NOT A PAYMENT
```

## In a container

```sh
docker build -t latih .
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD":/data latih init
export LATIH_TOKEN="$(openssl rand -hex 16)"
docker run --rm --user "$(id -u):$(id -g)" -v "$PWD":/data -e LATIH_TOKEN \
    -p 127.0.0.1:8520:8520 latih
```

The `/_latih` routes then need `Authorization: Bearer $LATIH_TOKEN`; the page asks for the token. Run `scripts/build-web.sh` before `docker build` to have the page in the image. To call an app on your computer, set `app_url = "http://host.docker.internal:3000"` in `latih.toml` and add `up --bind 0.0.0.0 --allow-target host.docker.internal` after the image name.

## Limits

- Latih follows public SNAP documents. No provider or bank has checked it, and no real callback has been compared. Where the documents are silent or disagree, the choice is in [docs/assumptions.md](docs/assumptions.md). Passing is not a certification.
- No TLS. Latih calls `http` addresses only, and only this computer unless you name a host with `--allow-target`.
- `latih check` expects your app to credit an order before it answers the callback.
- `late` and `dropped` need an order that your create route made through Latih.
- The virtual account check tests the payment call, not the bill inquiry.
- `latih up` keeps everything in memory.
- QR content starts with `LATIH-TEST-`. No wallet can pay it.

## More

[docs/plan.md](docs/plan.md), [docs/design.md](docs/design.md), [docs/contracts.md](docs/contracts.md), [SECURITY.md](SECURITY.md), [CONTRIBUTING.md](CONTRIBUTING.md).

Licence: Apache 2.0.
