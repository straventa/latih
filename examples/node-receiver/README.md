# Example receiver (Node)

A small app that receives Latih's callbacks correctly, with the test routes that `latih check` needs. It uses the Node standard library only (Node 20 or newer). Test code: never put the `/latih` routes in a production build.

## Run it

In an empty folder:

```sh
latih init
# Add this line to latih.toml to also run the `dropped` scenario:
#   reconcile_path = "/latih/reconcile"
node /path/to/latih/examples/node-receiver/server.mjs
```

In a second terminal, in the same folder:

```sh
latih check
```

| Variable | Default | Meaning |
|---|---|---|
| `PORT` | `3000` | where the app listens, on 127.0.0.1 |
| `LATIH_DIR` | `.latih` | the folder `latih init` made |
| `LATIH_URL` | `http://127.0.0.1:8520` | where Latih is |
| `LATIH_SIGNING` | `rsa` | `hmac` if latih.toml says so |
| `BREAK` | empty | switches in one bug |
| `LATIH_CHALLENGE` | empty | the `challenge_code` of a hosted session, answered at `/.well-known/latih-challenge` |

## Break it on purpose

Each value of `BREAK` switches in one real bug. `latih check` then fails these scenarios and no others (QRIS):

| `BREAK` | The bug | Fails |
|---|---|---|
| `no-signature-check` | the signature is never verified | `bad-signature`, `missing-signature`, `tampered-body`, `wrong-path`, and with HMAC `forged-token` |
| `credit-twice` | no check whether the order is paid | `duplicate-same-id`, `duplicate-new-id`, `concurrent`, `late` |
| `dedupe-external-id` | duplicates are found by `X-EXTERNAL-ID` | `duplicate-new-id`, `late` |
| `ignore-amount` | any amount is credited | `wrong-amount` |
| `credit-failed` | a failed payment is credited | `not-paid` |
| `crash-bad-input` | a missing header crashes the handler | `missing-signature` |
| `rebuild-body` | the body is parsed and written again before it is verified | `raw-body` |

`late` fails only when latih.toml has a `reconcile_path`: the app then learns of the payment from a query first and from the callback second.
