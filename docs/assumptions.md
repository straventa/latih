# Assumptions

Where the public SNAP documents are silent or disagree, Latih picks one reading and lists it here.

| No. | Question | Choice | Why |
|---|---|---|---|
| 1 | How is a signature written in `X-SIGNATURE`? | Base64 | The standard's samples look like hex, but [BCA](https://developer.bca.co.id/en/Dokumentasi) states Base64, and public samples from [Durianpay](https://docs.durianpay.id/docs/snap-qris-notify-callback-handling), [Winpay](https://docs.winpay.id/en/payments/snap-api/signature-callback-validation) and [DANA](https://github.com/dana-id/dana-go) decode Base64 |
| 2 | Which key signs a transaction without a token? | The RSA private key | The standard writes `clientSecret`, which cannot be an RSA key |
| 3 | What does "minify" do? | Removes whitespace outside JSON strings, nothing else | The standard names the step but does not define it |
| 4 | Which `X-TIMESTAMP` forms are accepted, and how old may a token request be? | `YYYY-MM-DDTHH:MM:SS`, an optional fraction that is ignored, then `Z` or `+HH:MM` / `-HH:MM`. A token request may be up to 300 seconds old or early, inclusive. A callback has no age limit | The standard asks for ISO 8601 and states no limit. One provider resends the same callback for hours |
| 5 | Which body bytes is a callback's hash taken from? | The bytes as received, then the minified body. The app gets the bytes that matched | The standard says to minify, and a sender may hash exactly what it sends. Returning the matched bytes means the app reads only what was signed |
