# latih-snap for Java

Verify SNAP BI payment callbacks, sign requests and reuse access tokens. Java 11 or newer, no runtime dependency.

Unofficial, not related to ASPI or any bank. No provider or bank has checked it.

## Install

It is not on Maven Central yet. Put it in your local Maven repository from a clone:

```sh
git clone --branch v0.1.1 https://github.com/straventa/latih
cd latih/java && mvn install -DskipTests
```

Then add the dependency:

```xml
<dependency>
  <groupId>io.github.straventa</groupId>
  <artifactId>latih-snap</artifactId>
  <version>0.1.1</version>
</dependency>
```

## A callback handler

A Spring controller for the QRIS notification. Make one `Verifier` and keep it.

```java
// RSA: the provider's public key. HMAC: Verifier.hmac(clientSecret, null).
// The second argument is the next key while the provider changes keys.
private final Verifier verifier = Verifier.rsa(providerPublicKeyPem, null);

@PostMapping("/v1.0/qr/qr-mpm-notify")
ResponseEntity<byte[]> notify(HttpServletRequest request) {
    Reply reply;
    try {
        byte[] body = request.getInputStream().readNBytes(65_536); // raw bytes
        String query = request.getQueryString();
        String path = request.getRequestURI() + (query == null ? "" : "?" + query);
        Map<String, List<String>> headers = new HashMap<>();
        for (String name : Collections.list(request.getHeaderNames())) {
            headers.put(name, Collections.list(request.getHeaders(name)));
        }
        Verified callback = verifier.verify(request.getMethod(), path, headers, body);
        // HMAC only: now check that callback.accessToken() is one you issued.

        // Parse callback.body(), then in one database transaction check the status,
        // reference, amount and currency, and credit the order once.
        creditOnce(callback.body());
        reply = Reply.ack("52");
    } catch (RejectedException e) {
        reply = Reply.reject(e.reason(), "52");
    } catch (Exception e) {
        reply = Reply.reject(Reason.INTERNAL, "52");
    }
    Reply send = reply;
    return ResponseEntity.status(send.status())
            .headers(h -> send.headers().forEach(h::set))
            .body(send.body());
}
```

The service code belongs to the callback: 52 QRIS notification, 56 e-wallet notification, 25 virtual account payment, 24 virtual account bill inquiry. For 24 and 25 add the data the provider expects: `Reply.ack("25", "virtualAccountData", json)`.

## Rules people forget

- Verify the raw bytes received, then parse `Verified.body()`. Never verify a parsed and rewritten object.
- You set RSA or HMAC. Never choose it from the request.
- With HMAC, look up `Verified.accessToken()` after verifying. The library cannot know which tokens you issued.
- `X-EXTERNAL-ID`, `X-PARTNER-ID` and `CHANNEL-ID` are not signed. Find duplicates by the reference in the body, with a unique key on provider and `originalReferenceNo`.
- Credit only when the status is `00` and the amount and currency equal the order.
- A repeat of a payment you already credited gets success again, not `409`.
- A callback has no age limit: a provider may resend it for hours.
- A provider may use one key for all its merchants, so a right signature does not say the payment is yours. Match `originalReferenceNo` to the one the provider returned for that order, not only your own reference.

## Other operations

```java
// The provider asks your app for a token (HMAC callbacks). 5 minute limit.
new TokenVerifier(clientId, providerPublicKeyPem, null)
        .verifyTokenRequest(headers, Instant.now());

// Your calls to the provider. Add the headers to your HTTP request.
Snap.signTokenRequest(clientId, yourPrivateKeyPem, Instant.now());
Snap.signTransaction("POST", path, body, accessToken, clientSecret, Instant.now());
Snap.signTransactionRsa("POST", path, body, yourPrivateKeyPem, Instant.now());

// One token shared by all threads, renewed a minute before it ends. While the old
// token lasts it is given at once, and a failed renewal does not fail anyone.
TokenCache tokens = new TokenCache(() -> requestToken()); // returns new Token(value, lifetime)
String token = tokens.get();
tokens.forget(token); // after a 401 with case 01, then try once more

// The string that is signed, for when a signature does not match.
Snap.stringToSign("POST", path, body, accessToken, timestamp); // null token: RSA form
```

`requestToken` is your own HTTP call. Give it a time limit, because callers without a token wait for it. A renewal runs it on a daemon thread.

In your tests, build a signed callback with test keys:

```java
TestCallback call = TestCallback.rsa("POST", path, body, testPrivateKeyPem, Instant.now());
verifier.verify("POST", path, call.headers(), call.body());
```

Keys are PEM: `BEGIN PUBLIC KEY` and `BEGIN PRIVATE KEY` (PKCS#8), 2048 bits or more. A bad key or secret throws `BadKeyException` when you build the object.

## Example and checks

[example/](example/) is a Spring Boot app (Java 17) with the test-only routes of `latih check`, for QRIS and e-wallet. It is not part of the library. Never put its `/latih` routes in a production build.

To run it, make the keys with `latih init` in an empty folder, then from that folder:

```sh
java -jar /path/to/latih/java/example/target/latih-snap-example-*.jar
latih check                      # in a second terminal
latih check --product ewallet
```

It reads `PORT` (3000), `LATIH_URL` (`http://127.0.0.1:8520`), `LATIH_DIR` (`.latih`) and `LATIH_SIGNING` (`rsa`, or `hmac` if latih.toml says so).

`./check.sh` runs everything: the library tests (the shared vectors, hostile input, the token cache), the example build, and `latih check` for QRIS and e-wallet with RSA and HMAC. It needs JDK 17 or newer, Maven, Rust and Python 3.
