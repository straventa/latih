# Assumptions

Where the public SNAP documents are silent or disagree, Latih picks one reading and lists it here.

| No. | Question | Choice | Why |
|---|---|---|---|
| 1 | How is a signature written in `X-SIGNATURE`? | Base64 | The standard's samples look like hex, but [BCA](https://developer.bca.co.id/en/Dokumentasi) states Base64, and public samples from [Durianpay](https://docs.durianpay.id/docs/snap-qris-notify-callback-handling), [Winpay](https://docs.winpay.id/en/payments/snap-api/signature-callback-validation) and [DANA](https://github.com/dana-id/dana-go) decode Base64 |
| 2 | Which key signs a transaction without a token? | The RSA private key | The standard writes `clientSecret`, which cannot be an RSA key |
| 3 | What does "minify" do? | Removes whitespace outside JSON strings, nothing else | The standard names the step but does not define it |
