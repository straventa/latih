# latihsnap (Go)

Verify SNAP BI callbacks, sign requests and reuse access tokens. Standard library only, Go 1.26 or newer.

Unofficial, not related to ASPI or any bank. No provider or bank has checked it.

## Install

In your module:

```sh
go get github.com/straventa/latih/go@v0.1.1
```

```go
import latihsnap "github.com/straventa/latih/go"
```

## A callback handler

A QRIS payment notification (service code 52), signed with RSA:

```go
func notify(verifier *latihsnap.Verifier) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		// The raw bytes, with a limit.
		body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 64<<10))
		if err != nil {
			latihsnap.Reject("52", latihsnap.MalformedBody).Write(w)
			return
		}
		verified, err := verifier.Verify(latihsnap.Callback{
			Method: r.Method, Path: r.RequestURI, Header: r.Header, Body: body,
		})
		if err != nil {
			latihsnap.Reject("52", err).Write(w)
			return
		}
		// One database transaction: the status is 00, the reference is known,
		// the amount and currency equal the order, and a unique key on
		// provider + originalReferenceNo allows one credit.
		// Parse verified.Body, not body.
		if err := creditOnce(r.Context(), verified.Body); err != nil {
			// A Reason such as latihsnap.WrongAmount gives its own code;
			// any other error gives 500.
			latihsnap.Reject("52", err).Write(w)
			return
		}
		latihsnap.Ack("52", nil).Write(w)
	}
}
```

Make the verifier once, at start:

```go
verifier, err := latihsnap.NewRSAVerifier(providerPublicPEM, "") // or NewHMACVerifier(clientSecret, "")
```

The second argument is the next key or secret, for when the provider changes keys. `Verified.Key` says which one matched.

The service code differs for each callback: 52 QRIS, 25 virtual account payment, 24 virtual account inquiry, 56 e-wallet. The virtual account answers carry `virtualAccountData`; pass it as the second argument of `Ack`.

## Rules people forget

1. Verify the raw bytes received, never a parsed object written again. Then parse `Verified.Body`, the exact bytes that matched.
2. You choose RSA or HMAC. Never pick it from what the request carries.
3. `X-EXTERNAL-ID`, `X-PARTNER-ID` and `CHANNEL-ID` are not signed. Anyone can change them on a replay, so find duplicates by the reference in the signed body.
4. A payment already credited gets a success answer (`2005200`), not `409`, or the provider keeps sending it.
5. A callback has no age limit: one provider sends the same payload again for hours.
6. With HMAC, a right signature does not mean you issued the token. Look up `Verified.AccessToken` after `Verify`, and answer `latihsnap.UnknownToken` if it is not yours.
7. A client secret is not the provider's public key. The library refuses a key as a secret, a blank secret and RSA keys under 2048 bits.
8. The status and the amount come from the signed body: check both before you credit.
9. A provider may use one key for all its merchants, so a right signature does not say the payment is yours. Match `originalReferenceNo` to the one the provider returned for that order, not only your own reference.

## Other operations

| Job | Use |
|---|---|
| Verify the provider's token request (your client ID, 5 minutes) | `NewTokenVerifier(clientID, publicPEM, "")`, then `Verify(r.Header, time.Now())` |
| Sign your token request | `SignTokenRequest(key, clientID, timestamp)`, with `key` from `ParsePrivateKey` |
| Sign a transaction | `SignTransactionHMAC(secret, t)` or `SignTransactionRSA(key, t)` |
| See the string to sign | `t.StringToSign()`, `TokenStringToSign(clientID, timestamp)` |
| Write `X-TIMESTAMP` | `Timestamp(time.Now())` |
| Test your handler | `TestCallbackHMAC(secret, token, path, body)` or `TestCallbackRSA(key, path, body)` |

## Reusing a token

```go
tokens := latihsnap.NewTokenCache(func(ctx context.Context) (latihsnap.Token, error) {
	return requestToken(ctx) // your HTTP call, with ctx
})
token, err := tokens.Get(ctx)
```

It keeps one token, renews it a minute before the end and makes one request however many callers wait. While the old token lasts it is given at once, and a failed renewal does not fail anyone. If the provider answers `401` with case `01`, call `tokens.Forget(token)` and get a new one. The library makes no HTTP call of its own.

## Example and checks

[`example`](example) is a `net/http` app with the QRIS and e-wallet callbacks and the test routes of `latih check`. In an empty folder, run `latih init`, add `reconcile_path = "/latih/reconcile"` to `latih.toml`, then start it from the `go` folder of your clone with `LATIH_DIR` set to that folder's `.latih`:

```sh
LATIH_DIR=/path/to/folder/.latih go run ./example
```

Run `latih check` and `latih check --product ewallet` in the folder. Set `signing = "hmac"` and `LATIH_SIGNING=hmac` for HMAC. `PORT` and `LATIH_URL` change the addresses. It is test code: never put the `/latih` routes in a production build.

`./check.sh` runs everything, including `latih check` against the example, so it needs Cargo too.
