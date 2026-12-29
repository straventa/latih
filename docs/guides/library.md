# Integrate SNAP with the library

[Bahasa Indonesia](id/library.md) · [Express](express.md) · [Laravel](laravel.md)

Latih is also a library for your app. It signs your requests, keeps one access token, verifies callbacks and answers them, in Node, Go, Java, PHP and Rust. This guide builds a small shop with it: it makes a dynamic QRIS, receives the payment callback, credits the order once, and passes `latih check`. Read the steps for your language only.

**The library does not** send requests, have a ready-made `createQris` call, or know any provider's address. You write the HTTP calls with your own client. It covers SNAP only, not a provider's own older format.

You need your language, and `latih` [installed](../../README.md#install).

**TEST - NOT A PAYMENT.** The library follows public SNAP documents, and no provider or bank has checked it. Your provider may differ: see [providers](../providers.md) and compare with its documents before you go live.

## 1. Install

Make a folder for the shop. Run every command of this guide in it.

```sh
mkdir shop && cd shop
```

### Node

Node 20 or newer.

<!-- doc: as (cd "$CLONE/node" && npm ci --silent && npm pack --silent --pack-destination "$LATIH_DOCS") && mkdir node && (cd node && npm init -y >/dev/null && npm install --silent "$LATIH_DOCS"/latih-snap-*.tgz) -->
```sh
mkdir node && (cd node && npm init -y && npm install latih-snap)
```

### Go

Go 1.26 or newer.

<!-- doc: as mkdir go && (cd go && go mod init shop && go mod edit -require=github.com/straventa/latih/go@v0.0.0 -replace="github.com/straventa/latih/go=$CLONE/go") -->
```sh
mkdir go && (cd go && go mod init shop && go get github.com/straventa/latih/go@v0.2.0)
```

### Java

Java 17 and Maven for this sample; the library itself runs on Java 11. Save this as `java/pom.xml`. Jackson reads the JSON, and JUnit runs the test.

<!-- doc: file java/pom.xml -->
```xml
<?xml version="1.0" encoding="UTF-8"?>
<project xmlns="http://maven.apache.org/POM/4.0.0">
  <modelVersion>4.0.0</modelVersion>
  <groupId>example</groupId>
  <artifactId>shop</artifactId>
  <version>1.0.0</version>
  <properties>
    <maven.compiler.release>17</maven.compiler.release>
    <project.build.sourceEncoding>UTF-8</project.build.sourceEncoding>
    <exec.mainClass>App</exec.mainClass>
  </properties>
  <dependencies>
    <dependency>
      <groupId>io.github.straventa</groupId>
      <artifactId>latih-snap</artifactId>
      <version>0.2.0</version>
    </dependency>
    <dependency>
      <groupId>com.fasterxml.jackson.core</groupId>
      <artifactId>jackson-databind</artifactId>
      <version>2.22.1</version>
    </dependency>
    <dependency>
      <groupId>org.junit.jupiter</groupId>
      <artifactId>junit-jupiter</artifactId>
      <version>5.14.5</version>
      <scope>test</scope>
    </dependency>
  </dependencies>
  <build>
    <plugins>
      <plugin>
        <artifactId>maven-surefire-plugin</artifactId>
        <version>3.7.0</version>
      </plugin>
    </plugins>
  </build>
</project>
```

<!-- doc: also mvn -B -q -f "$CLONE/java/pom.xml" install -DskipTests -->

### PHP

PHP 8.2 or newer with `ext-openssl`, and Composer. The sample also uses `pdo_sqlite`.

<!-- doc: as mkdir php && (cd php && composer init -q -n --name=example/shop && composer config repositories.latih "{\"type\":\"path\",\"url\":\"$CLONE/php\",\"options\":{\"symlink\":false,\"versions\":{\"straventa/latih-snap\":\"0.2.0\"}}}" && composer require -q straventa/latih-snap:0.2.0) -->
```sh
mkdir php && (cd php && composer require straventa/latih-snap)
```

### Rust

Rust 1.88 or newer. `latih-snap` for Rust is newer than release 0.2.0, so take it from the repository. `ureq` is the HTTP client of this sample and `tiny_http` its server.

<!-- doc: as cargo init -q --name shop rust && (cd rust && cargo add -q latih-snap --path "$CLONE/crates/latih-snap" && cargo add -q serde_json ureq@3 tiny_http@0.12 && cargo build -q) -->
```sh
cargo init --name shop rust && (cd rust && cargo add latih-snap --git https://github.com/straventa/latih && cargo add serde_json ureq@3 tiny_http@0.12)
```

## 2. Keys and settings

The library has no configuration of its own: you pass it keys and values, so keep them in the environment or your secret store.

| Setting | What it is | From your provider | From `latih init` |
|---|---|---|---|
| `SNAP_URL` | the provider's address | its documents | `latih up` on your computer |
| `SNAP_CLIENT_ID` | your ID, also sent as `X-PARTNER-ID` | registration | `.latih/client_id` |
| `SNAP_CLIENT_SECRET` | signs your transaction requests (HMAC) | registration | `.latih/client_secret` |
| `SNAP_PRIVATE_KEY_FILE` | your RSA private key, signs the token request | you make it, and give the provider the public half | `.latih/app_private.pem` |
| `SNAP_PROVIDER_KEY_FILE` | the provider's public key, verifies callbacks | registration | `.latih/provider_public.pem` |

Save this as `latih-setup.sh`. It makes test keys and writes these settings to `.env.latih`:

<!-- doc: file latih-setup.sh -->
```sh
set -eu
latih init
# Also run the scenario `dropped`, which needs the third test route.
sed -i.bak 's/^# reconcile_path/reconcile_path/' latih.toml
rm latih.toml.bak
cat >.env.latih <<END
SNAP_URL=http://127.0.0.1:8520
SNAP_CLIENT_ID=$(cat .latih/client_id)
SNAP_CLIENT_SECRET=$(cat .latih/client_secret)
SNAP_PRIVATE_KEY_FILE="$PWD/.latih/app_private.pem"
SNAP_PROVIDER_KEY_FILE="$PWD/.latih/provider_public.pem"
LATIH_TEST_ROUTES=1
END
```

Run it once. Load the settings in every terminal that runs your app, and keep them out of git:

```sh
sh latih-setup.sh
set -a; . ./.env.latih; set +a
```

## 3. Get an access token

You sign a token request with your private key (`signTokenRequest`), send it, and give the answer to a `TokenCache`. The cache keeps the token, renews it a minute before the end, and makes one request however many callers wait. Give your request a time limit.

`POST /v1.0/access-token/b2b` takes `{"grantType":"client_credentials"}` and answers `accessToken` and `expiresIn`, the lifetime in seconds written as text. Source: [ASPI security](https://apidevportal.aspi-indonesia.or.id/api-services/keamanan); what Latih accepts is in [contracts](../contracts.md#access-token-app-to-latih).

### Node

`node/snap.mjs`:

<!-- doc: file node/snap.mjs -->
```js
import { readFileSync } from "node:fs";
import { signTokenRequest, TokenCache } from "latih-snap";

// The settings come from the environment. The library reads none of them itself.
export const clientId = process.env.SNAP_CLIENT_ID;
export const clientSecret = process.env.SNAP_CLIENT_SECRET;

/** Your HTTP client, with a time limit. `body` is sent as the bytes given. */
export async function post(path, headers, body) {
  const response = await fetch(process.env.SNAP_URL + path, {
    method: "POST",
    headers,
    body,
    signal: AbortSignal.timeout(5000),
  });
  return response.json();
}

export const tokens = new TokenCache(() => {
  const privateKey = readFileSync(process.env.SNAP_PRIVATE_KEY_FILE, "utf8");
  const headers = signTokenRequest({ clientId, privateKey });
  return post("/v1.0/access-token/b2b", headers, '{"grantType":"client_credentials"}');
});
```

### Go

`go/snap.go`:

<!-- doc: file go/snap.go -->
```go
package main

import (
	"bytes"
	"context"
	"encoding/json"
	"net/http"
	"os"
	"strconv"
	"time"

	latihsnap "github.com/straventa/latih/go"
)

// The settings come from the environment. The library reads none of them itself.
var (
	clientID     = os.Getenv("SNAP_CLIENT_ID")
	clientSecret = os.Getenv("SNAP_CLIENT_SECRET")
)

// Your HTTP client, with a time limit.
var client = &http.Client{Timeout: 5 * time.Second}

// post sends the bytes of body as they are and decodes the answer into out.
func post(ctx context.Context, path string, header http.Header, body []byte, out any) error {
	request, err := http.NewRequestWithContext(ctx, http.MethodPost, os.Getenv("SNAP_URL")+path, bytes.NewReader(body))
	if err != nil {
		return err
	}
	request.Header = header
	request.Header.Set("Content-Type", "application/json")
	response, err := client.Do(request)
	if err != nil {
		return err
	}
	defer response.Body.Close()
	return json.NewDecoder(response.Body).Decode(out)
}

var tokens = latihsnap.NewTokenCache(func(ctx context.Context) (latihsnap.Token, error) {
	var none latihsnap.Token
	pem, err := os.ReadFile(os.Getenv("SNAP_PRIVATE_KEY_FILE"))
	if err != nil {
		return none, err
	}
	key, err := latihsnap.ParsePrivateKey(string(pem))
	if err != nil {
		return none, err
	}
	timestamp := latihsnap.Timestamp(time.Now())
	signature, err := latihsnap.SignTokenRequest(key, clientID, timestamp)
	if err != nil {
		return none, err
	}
	header := http.Header{}
	header.Set("X-TIMESTAMP", timestamp)
	header.Set("X-CLIENT-KEY", clientID)
	header.Set("X-SIGNATURE", signature)
	var answer struct{ AccessToken, ExpiresIn string }
	if err := post(ctx, "/v1.0/access-token/b2b", header, []byte(`{"grantType":"client_credentials"}`), &answer); err != nil {
		return none, err
	}
	seconds, err := strconv.Atoi(answer.ExpiresIn)
	return latihsnap.Token{Value: answer.AccessToken, ExpiresIn: time.Duration(seconds) * time.Second}, err
})
```

### Java

`java/src/main/java/SnapClient.java`:

<!-- doc: file java/src/main/java/SnapClient.java -->
```java
import com.fasterxml.jackson.databind.JsonNode;
import com.fasterxml.jackson.databind.ObjectMapper;
import io.github.straventa.latih.Snap;
import io.github.straventa.latih.Token;
import io.github.straventa.latih.TokenCache;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.time.Instant;
import java.util.Map;

final class SnapClient {
    static final ObjectMapper JSON = new ObjectMapper();
    // The settings come from the environment. The library reads none of them itself.
    static final String CLIENT_ID = System.getenv("SNAP_CLIENT_ID");
    static final String CLIENT_SECRET = System.getenv("SNAP_CLIENT_SECRET");

    private static final Duration LIMIT = Duration.ofSeconds(5);
    private static final HttpClient HTTP = HttpClient.newBuilder()
            .version(HttpClient.Version.HTTP_1_1).connectTimeout(LIMIT).build();

    /** Your HTTP client, with a time limit. {@code body} is sent as the bytes given. */
    static JsonNode post(String path, Map<String, String> headers, byte[] body) throws Exception {
        HttpRequest.Builder request = HttpRequest.newBuilder(URI.create(System.getenv("SNAP_URL") + path))
                .timeout(LIMIT)
                .header("Content-Type", "application/json")
                .POST(HttpRequest.BodyPublishers.ofByteArray(body));
        headers.forEach(request::header);
        return JSON.readTree(HTTP.send(request.build(), HttpResponse.BodyHandlers.ofByteArray()).body());
    }

    static final TokenCache TOKENS = new TokenCache(() -> {
        String key = Files.readString(Path.of(System.getenv("SNAP_PRIVATE_KEY_FILE")));
        JsonNode answer = post("/v1.0/access-token/b2b",
                Snap.signTokenRequest(CLIENT_ID, key, Instant.now()),
                "{\"grantType\":\"client_credentials\"}".getBytes(StandardCharsets.UTF_8));
        return new Token(answer.path("accessToken").asText(),
                Duration.ofSeconds(answer.path("expiresIn").asLong()));
    });
}
```

### PHP

`php/snap.php`. PHP starts afresh for each request, so the cache keeps the token in a file that only your app may read:

<!-- doc: file php/snap.php -->
```php
<?php

require_once __DIR__ . '/vendor/autoload.php';

use Straventa\LatihSnap\{Signer, TokenCache};

/** Your HTTP client, with a time limit. $body is sent as the bytes given. */
function post(string $path, array $headers, string $body): array
{
    $lines = 'Content-Type: application/json';
    foreach ($headers as $name => $value) {
        $lines .= "\r\n$name: $value";
    }
    $answer = file_get_contents(getenv('SNAP_URL') . $path, false, stream_context_create(['http' => [
        'method' => 'POST', 'header' => $lines, 'content' => $body, 'timeout' => 5, 'ignore_errors' => true,
    ]]));

    return json_decode($answer, true, flags: JSON_THROW_ON_ERROR);
}

// The settings come from the environment. The library reads none of them itself.
function tokens(): TokenCache
{
    return new TokenCache(
        fn (): array => post('/v1.0/access-token/b2b', Signer::signTokenRequest(
            getenv('SNAP_CLIENT_ID'),
            file_get_contents(getenv('SNAP_PRIVATE_KEY_FILE')),
        ), '{"grantType":"client_credentials"}'),
        __DIR__ . '/snap-token',
        getenv('SNAP_CLIENT_ID') . ' ' . getenv('SNAP_URL'),
    );
}
```

### Rust

`rust/src/snap.rs`:

<!-- doc: file rust/src/snap.rs -->
```rust
use latih_snap::{Token, TokenCache, sign_token_request};
use serde_json::Value;
use std::{env, error::Error, fs, sync::LazyLock, time::Duration, time::SystemTime};

pub type Failure = Box<dyn Error + Send + Sync>;

/// The settings come from the environment. The library reads none of them itself.
pub fn setting(name: &str) -> Result<String, Failure> {
    env::var(name).map_err(|_| format!("set {name}").into())
}

/// Your HTTP client, with a time limit. `body` is sent as the bytes given.
pub fn post(path: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<Value, Failure> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(5)))
        .http_status_as_error(false)
        .build()
        .into();
    let mut request = agent.post(setting("SNAP_URL")? + path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let answer = request.send(body)?.into_body().read_to_vec()?;
    Ok(serde_json::from_slice(&answer)?)
}

pub static TOKENS: LazyLock<TokenCache> = LazyLock::new(|| {
    TokenCache::new(|| {
        let key = fs::read_to_string(setting("SNAP_PRIVATE_KEY_FILE")?)?;
        let signed = sign_token_request(&setting("SNAP_CLIENT_ID")?, &key, SystemTime::now())?;
        let headers: Vec<_> = signed.iter().collect();
        let body = br#"{"grantType":"client_credentials"}"#;
        let answer = post("/v1.0/access-token/b2b", &headers, body)?;
        let value = answer["accessToken"]
            .as_str()
            .ok_or("no accessToken")?
            .to_owned();
        // SNAP writes the seconds as text: "900".
        let seconds = answer["expiresIn"]
            .as_str()
            .ok_or("no expiresIn")?
            .parse()?;
        Ok(Token {
            value,
            lifetime: Duration::from_secs(seconds),
        })
    })
});
```

## 4. Create and query a dynamic QRIS

Write the body once, sign those bytes with `signTransaction` and send the same bytes. `X-PARTNER-ID`, `X-EXTERNAL-ID` (a new number for each request) and `CHANNEL-ID` are yours to add: no signature covers them. When the provider answers 401 with case 01, the token is gone: `forget` it and try once more.

| Call | Request | Answer |
|---|---|---|
| `POST /v1.0/qr/qr-mpm-generate` | `partnerReferenceNo`, `amount`, `merchantId` | `referenceNo`, `qrContent` |
| `POST /v1.0/qr/qr-mpm-query` | `originalReferenceNo`, `serviceCode` `"47"` | `latestTransactionStatus`, `00` is paid |

`amount` is `{"value": "10000.00", "currency": "IDR"}`. Source: [ASPI MPM](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/mpm); all fields are in [contracts](../contracts.md#qris). Show `qrContent` to your customer as a QR code.

### Node

`node/qris.mjs`:

<!-- doc: file node/qris.mjs -->
```js
import { randomInt } from "node:crypto";
import { signTransaction } from "latih-snap";
import { clientId, clientSecret, post, tokens } from "./snap.mjs";

async function call(path, value, again = true) {
  const accessToken = await tokens.get();
  // Written once: these bytes are signed, and these are sent.
  const body = Buffer.from(JSON.stringify(value));
  const reply = await post(path, {
    ...signTransaction({ method: "POST", path, body, clientSecret, accessToken }),
    "X-PARTNER-ID": clientId,
    "X-EXTERNAL-ID": `${Date.now()}${randomInt(1e9)}`,
    "CHANNEL-ID": "95221",
  }, body);
  // 401, case 01: the provider no longer knows this token.
  if (again && /^401..01$/.test(reply.responseCode)) {
    tokens.forget(accessToken);
    return call(path, value, false);
  }
  if (!/^2/.test(reply.responseCode)) throw new Error(`the provider answered ${reply.responseCode}`);
  return reply;
}

export function createQris(orderId, amount) {
  return call("/v1.0/qr/qr-mpm-generate", {
    partnerReferenceNo: orderId,
    amount: { value: amount, currency: "IDR" },
    merchantId: "EXAMPLE",
  });
}

export async function isPaid(reference) {
  const reply = await call("/v1.0/qr/qr-mpm-query", { originalReferenceNo: reference, serviceCode: "47" });
  return reply.latestTransactionStatus === "00";
}
```

### Go

`go/qris.go`:

<!-- doc: file go/qris.go -->
```go
package main

import (
	"context"
	"encoding/json"
	"fmt"
	"net/http"
	"regexp"
	"strconv"
	"strings"
	"time"

	latihsnap "github.com/straventa/latih/go"
)

type answer struct{ ResponseCode, ReferenceNo, LatestTransactionStatus string }

var tokenGone = regexp.MustCompile(`^401..01$`)

func call(ctx context.Context, path string, value any, again bool) (answer, error) {
	var reply answer
	token, err := tokens.Get(ctx)
	if err != nil {
		return reply, err
	}
	// Written once: these bytes are signed, and these are sent.
	body, err := json.Marshal(value)
	if err != nil {
		return reply, err
	}
	timestamp := latihsnap.Timestamp(time.Now())
	signature, err := latihsnap.SignTransactionHMAC(clientSecret, latihsnap.Transaction{
		Method: http.MethodPost, Path: path, AccessToken: token, Body: body, Timestamp: timestamp,
	})
	if err != nil {
		return reply, err
	}
	header := http.Header{}
	header.Set("Authorization", "Bearer "+token)
	header.Set("X-TIMESTAMP", timestamp)
	header.Set("X-SIGNATURE", signature)
	header.Set("X-PARTNER-ID", clientID)
	header.Set("X-EXTERNAL-ID", strconv.FormatInt(time.Now().UnixNano(), 10))
	header.Set("CHANNEL-ID", "95221")
	if err := post(ctx, path, header, body, &reply); err != nil {
		return reply, err
	}
	// 401, case 01: the provider no longer knows this token.
	if again && tokenGone.MatchString(reply.ResponseCode) {
		tokens.Forget(token)
		return call(ctx, path, value, false)
	}
	if !strings.HasPrefix(reply.ResponseCode, "2") {
		return reply, fmt.Errorf("the provider answered %s", reply.ResponseCode)
	}
	return reply, nil
}

func createQris(ctx context.Context, orderID, amount string) (string, error) {
	reply, err := call(ctx, "/v1.0/qr/qr-mpm-generate", map[string]any{
		"partnerReferenceNo": orderID,
		"amount":             map[string]string{"value": amount, "currency": "IDR"},
		"merchantId":         "EXAMPLE",
	}, true)
	return reply.ReferenceNo, err
}

func isPaid(ctx context.Context, reference string) (bool, error) {
	reply, err := call(ctx, "/v1.0/qr/qr-mpm-query",
		map[string]string{"originalReferenceNo": reference, "serviceCode": "47"}, true)
	return reply.LatestTransactionStatus == "00", err
}
```

### Java

`java/src/main/java/Qris.java`:

<!-- doc: file java/src/main/java/Qris.java -->
```java
import com.fasterxml.jackson.databind.JsonNode;
import io.github.straventa.latih.Snap;
import java.time.Instant;
import java.util.HashMap;
import java.util.Map;
import java.util.concurrent.ThreadLocalRandom;

final class Qris {
    private static JsonNode call(String path, Map<String, Object> value, boolean again) throws Exception {
        String token = SnapClient.TOKENS.get();
        // Written once: these bytes are signed, and these are sent.
        byte[] body = SnapClient.JSON.writeValueAsBytes(value);
        Map<String, String> headers = new HashMap<>(Snap.signTransaction(
                "POST", path, body, token, SnapClient.CLIENT_SECRET, Instant.now()));
        headers.put("X-PARTNER-ID", SnapClient.CLIENT_ID);
        headers.put("X-EXTERNAL-ID", Long.toString(ThreadLocalRandom.current().nextLong(1, Long.MAX_VALUE)));
        headers.put("CHANNEL-ID", "95221");
        JsonNode reply = SnapClient.post(path, headers, body);
        String code = reply.path("responseCode").asText();
        // 401, case 01: the provider no longer knows this token.
        if (again && code.matches("401..01")) {
            SnapClient.TOKENS.forget(token);
            return call(path, value, false);
        }
        if (!code.startsWith("2")) {
            throw new IllegalStateException("the provider answered " + code);
        }
        return reply;
    }

    /** The provider's reference for the new QR. */
    static String create(String orderId, String amount) throws Exception {
        return call("/v1.0/qr/qr-mpm-generate", Map.of(
                "partnerReferenceNo", orderId,
                "amount", Map.of("value", amount, "currency", "IDR"),
                "merchantId", "EXAMPLE"), true).path("referenceNo").asText();
    }

    static boolean isPaid(String reference) throws Exception {
        return call("/v1.0/qr/qr-mpm-query", Map.of("originalReferenceNo", reference, "serviceCode", "47"), true)
                .path("latestTransactionStatus").asText().equals("00");
    }
}
```

### PHP

`php/qris.php`:

<!-- doc: file php/qris.php -->
```php
<?php

require_once __DIR__ . '/snap.php';

use Straventa\LatihSnap\Signer;

function call(string $path, array $value, bool $again = true): array
{
    $tokens = tokens();
    $token = $tokens->get();
    // Written once: these bytes are signed, and these are sent.
    $body = json_encode($value, JSON_THROW_ON_ERROR);
    $reply = post($path, Signer::signTransaction('POST', $path, $body, getenv('SNAP_CLIENT_SECRET'), $token) + [
        'X-PARTNER-ID' => getenv('SNAP_CLIENT_ID'),
        'X-EXTERNAL-ID' => (string) random_int(1, PHP_INT_MAX),
        'CHANNEL-ID' => '95221',
    ], $body);
    $code = $reply['responseCode'] ?? '';
    // 401, case 01: the provider no longer knows this token.
    if ($again && preg_match('/\A401\d\d01\z/', $code)) {
        $tokens->forget($token);

        return call($path, $value, false);
    }
    if (!str_starts_with($code, '2')) {
        throw new RuntimeException("the provider answered $code");
    }

    return $reply;
}

function createQris(string $orderId, string $amount): array
{
    return call('/v1.0/qr/qr-mpm-generate', [
        'partnerReferenceNo' => $orderId,
        'amount' => ['value' => $amount, 'currency' => 'IDR'],
        'merchantId' => 'EXAMPLE',
    ]);
}

function isPaid(string $reference): bool
{
    $reply = call('/v1.0/qr/qr-mpm-query', ['originalReferenceNo' => $reference, 'serviceCode' => '47']);

    return ($reply['latestTransactionStatus'] ?? '') === '00';
}
```

### Rust

`rust/src/qris.rs`:

<!-- doc: file rust/src/qris.rs -->
```rust
use crate::snap::{Failure, TOKENS, post, setting};
use latih_snap::{Request, SigningKey, sign_transaction};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

fn call(path: &str, value: &Value, again: bool) -> Result<Value, Failure> {
    let access_token = TOKENS.get_blocking()?;
    // Written once: these bytes are signed, and these are sent.
    let body = value.to_string();
    let client_secret = setting("SNAP_CLIENT_SECRET")?;
    let request = Request {
        method: "POST",
        path,
        body: body.as_bytes(),
    };
    let key = SigningKey::Hmac {
        client_secret: &client_secret,
        access_token: &access_token,
    };
    let signed = sign_transaction(&request, key, SystemTime::now())?;
    let client_id = setting("SNAP_CLIENT_ID")?;
    let external_id = SystemTime::now()
        .duration_since(UNIX_EPOCH)?
        .as_nanos()
        .to_string();
    let mut headers: Vec<_> = signed.iter().collect();
    headers.extend([
        ("X-PARTNER-ID", client_id.as_str()),
        ("X-EXTERNAL-ID", external_id.as_str()),
        ("CHANNEL-ID", "95221"),
    ]);
    let reply = post(path, &headers, body.as_bytes())?;
    let code = reply["responseCode"].as_str().unwrap_or("");
    // 401, case 01: the provider no longer knows this token.
    if again && code.starts_with("401") && code.ends_with("01") {
        TOKENS.forget(&access_token);
        return call(path, value, false);
    }
    if !code.starts_with('2') {
        return Err(format!("the provider answered {code}").into());
    }
    Ok(reply)
}

/// The provider's reference for the new QR.
pub fn create_qris(order_id: &str, amount: &str) -> Result<String, Failure> {
    let value = json!({
        "partnerReferenceNo": order_id,
        "amount": { "value": amount, "currency": "IDR" },
        "merchantId": "EXAMPLE",
    });
    let reply = call("/v1.0/qr/qr-mpm-generate", &value, true)?;
    Ok(reply["referenceNo"]
        .as_str()
        .ok_or("no referenceNo")?
        .to_owned())
}

pub fn is_paid(reference: &str) -> Result<bool, Failure> {
    let value = json!({ "originalReferenceNo": reference, "serviceCode": "47" });
    Ok(call("/v1.0/qr/qr-mpm-query", &value, true)?["latestTransactionStatus"] == "00")
}
```

## 5. Receive the callback, answer it, credit once

The provider calls `POST /v1.0/qr/qr-mpm-notify` on your app. Do this in order:

1. Verify the signature over the raw bytes received, with the provider's public key.
2. Parse the bytes the signature covers, not the ones received.
3. Find the order by `originalPartnerReferenceNo`, and check that `originalReferenceNo` is the one the provider gave for it.
4. Credit only when `latestTransactionStatus` is `00` and `amount` is the order's.
5. Credit once: providers repeat callbacks. Answer a repeat with success.

`ack` and `reject` make the answer; `52` is the service code of a QRIS callback. Fields: [ASPI MPM](https://apidevportal.aspi-indonesia.or.id/api-services/transfer-kredit/mpm). Providers differ here: see [providers](../providers.md) and the choices in [assumptions](../assumptions.md). One that signs callbacks with HMAC needs the HMAC verifier, and then you also check that you issued the token in the request.

The sample keeps orders in memory or in a small file. Use your database, with a **unique key** on the provider's reference.

### Node

`node/payments.mjs`:

<!-- doc: file node/payments.mjs -->
```js
import { ack, reject } from "latih-snap";

export const orders = new Map(); // your order ID -> { reference, amount }
const credited = new Map(); // the provider's reference -> your order ID, so one credit each

export const credit = (id) => credited.set(orders.get(id).reference, id);
export const credits = (id) => [...credited.values()].filter((v) => v === id).length;

/** `body` is the raw bytes received, `path` the path with its query. */
export function onCallback(verifier, { method, path, headers, body }) {
  const result = verifier.verify({ method, path, headers, body });
  if (!result.ok) return reject(result.reason, "52");
  const paid = JSON.parse(result.callback.body);

  const order = orders.get(paid.originalPartnerReferenceNo);
  if (!order || order.reference !== paid.originalReferenceNo) return reject("not-found", "52");
  if (paid.latestTransactionStatus !== "00") return ack("52");
  if (paid.amount?.value !== order.amount || paid.amount?.currency !== "IDR") {
    return reject("invalid-amount", "52");
  }
  credit(paid.originalPartnerReferenceNo);
  return ack("52");
}
```

### Go

`go/payments.go`:

<!-- doc: file go/payments.go -->
```go
package main

import (
	"encoding/json"
	"sync"

	latihsnap "github.com/straventa/latih/go"
)

type order struct{ Reference, Amount string }

var (
	mu       sync.Mutex
	orders   = map[string]order{}  // your order ID
	credited = map[string]string{} // the provider's reference -> your order ID, so one credit each
)

func save(id string, o order) {
	mu.Lock()
	defer mu.Unlock()
	orders[id] = o
}

func find(id string) (order, bool) {
	mu.Lock()
	defer mu.Unlock()
	o, found := orders[id]
	return o, found
}

func credit(id string) {
	mu.Lock()
	defer mu.Unlock()
	credited[orders[id].Reference] = id
}

func credits(id string) int {
	mu.Lock()
	defer mu.Unlock()
	n := 0
	for _, v := range credited {
		if v == id {
			n++
		}
	}
	return n
}

// onCallback takes the raw bytes received and the path with its query.
func onCallback(verifier *latihsnap.Verifier, callback latihsnap.Callback) latihsnap.Response {
	verified, err := verifier.Verify(callback)
	if err != nil {
		return latihsnap.Reject("52", err)
	}
	var paid struct {
		OriginalPartnerReferenceNo, OriginalReferenceNo, LatestTransactionStatus string
		Amount                                                                   struct{ Value, Currency string }
	}
	if err := json.Unmarshal(verified.Body, &paid); err != nil {
		return latihsnap.Reject("52", latihsnap.MalformedBody)
	}

	o, found := find(paid.OriginalPartnerReferenceNo)
	if !found || o.Reference != paid.OriginalReferenceNo {
		return latihsnap.Reject("52", latihsnap.OrderNotFound)
	}
	if paid.LatestTransactionStatus != "00" {
		return latihsnap.Ack("52", nil)
	}
	if paid.Amount.Value != o.Amount || paid.Amount.Currency != "IDR" {
		return latihsnap.Reject("52", latihsnap.WrongAmount)
	}
	credit(paid.OriginalPartnerReferenceNo)
	return latihsnap.Ack("52", nil)
}
```

### Java

`java/src/main/java/Payments.java`:

<!-- doc: file java/src/main/java/Payments.java -->
```java
import com.fasterxml.jackson.databind.JsonNode;
import io.github.straventa.latih.Reason;
import io.github.straventa.latih.RejectedException;
import io.github.straventa.latih.Reply;
import io.github.straventa.latih.Verified;
import io.github.straventa.latih.Verifier;
import java.io.IOException;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;

final class Payments {
    record Order(String reference, String amount) {}

    static final Map<String, Order> ORDERS = new ConcurrentHashMap<>(); // by your order ID
    // The provider's reference -> your order ID, so one credit each.
    private static final Map<String, String> CREDITED = new ConcurrentHashMap<>();

    static void credit(String id) {
        CREDITED.put(ORDERS.get(id).reference(), id);
    }

    static long credits(String id) {
        return CREDITED.values().stream().filter(id::equals).count();
    }

    /** Takes the raw bytes received and the path with its query. */
    static Reply onCallback(Verifier verifier, String method, String path,
            Map<String, List<String>> headers, byte[] body) throws IOException {
        Verified callback;
        try {
            callback = verifier.verify(method, path, headers, body);
        } catch (RejectedException e) {
            return Reply.reject(e.reason(), "52");
        }
        JsonNode paid = SnapClient.JSON.readTree(callback.body());

        String id = paid.path("originalPartnerReferenceNo").asText();
        Order order = ORDERS.get(id);
        if (order == null || !order.reference().equals(paid.path("originalReferenceNo").asText())) {
            return Reply.reject(Reason.NOT_FOUND, "52");
        }
        if (!paid.path("latestTransactionStatus").asText().equals("00")) {
            return Reply.ack("52");
        }
        JsonNode amount = paid.path("amount");
        if (!amount.path("value").asText().equals(order.amount())
                || !amount.path("currency").asText().equals("IDR")) {
            return Reply.reject(Reason.INVALID_AMOUNT, "52");
        }
        credit(id);
        return Reply.ack("52");
    }
}
```

### PHP

`php/payments.php`:

<!-- doc: file php/payments.php -->
```php
<?php

require_once __DIR__ . '/vendor/autoload.php';

use Straventa\LatihSnap\{Reason, Refused, Response, Verifier};

function db(string $file = __DIR__ . '/shop.db'): PDO
{
    static $db;
    if ($db === null) {
        $db = new PDO("sqlite:$file", options: [PDO::ATTR_TIMEOUT => 5]);
        $db->exec('CREATE TABLE IF NOT EXISTS orders (id TEXT PRIMARY KEY, reference TEXT UNIQUE, amount TEXT)');
        // The key allows one credit for each of the provider's references.
        $db->exec('CREATE TABLE IF NOT EXISTS credits (reference TEXT PRIMARY KEY, order_id TEXT)');
    }

    return $db;
}

function query(string $sql, array $values): PDOStatement
{
    $statement = db()->prepare($sql);
    $statement->execute($values);

    return $statement;
}

function save(string $id, string $reference, string $amount): void
{
    query('INSERT INTO orders VALUES (?, ?, ?)', [$id, $reference, $amount]);
}

function find(string $id): ?array
{
    return query('SELECT * FROM orders WHERE id = ?', [$id])->fetch(PDO::FETCH_ASSOC) ?: null;
}

function credit(array $order): void
{
    query('INSERT OR IGNORE INTO credits VALUES (?, ?)', [$order['reference'], $order['id']]);
}

function credits(string $id): int
{
    return (int) query('SELECT count(*) FROM credits WHERE order_id = ?', [$id])->fetchColumn();
}

/** Takes the raw bytes received and the path with its query. */
function onCallback(Verifier $verifier, string $method, string $path, array $headers, string $body): Response
{
    try {
        $callback = $verifier->verify($method, $path, $headers, $body);
    } catch (Refused $e) {
        return Response::reject('52', $e->reason);
    }
    $paid = json_decode($callback->body, true);

    $order = find((string) ($paid['originalPartnerReferenceNo'] ?? ''));
    if ($order === null || $order['reference'] !== ($paid['originalReferenceNo'] ?? '')) {
        return Response::reject('52', Reason::TransactionNotFound);
    }
    if (($paid['latestTransactionStatus'] ?? '') !== '00') {
        return Response::ack('52');
    }
    if (($paid['amount']['value'] ?? '') !== $order['amount'] || ($paid['amount']['currency'] ?? '') !== 'IDR') {
        return Response::reject('52', Reason::InvalidAmount);
    }
    credit($order);

    return Response::ack('52');
}
```

### Rust

`rust/src/payments.rs`:

<!-- doc: file rust/src/payments.rs -->
```rust
use latih_snap::{Callback, Reason, Reply, Verifier, ack, reject, single_header};
use serde_json::Value;
use std::{collections::HashMap, sync::LazyLock, sync::Mutex, sync::MutexGuard};

#[derive(Default)]
pub struct Shop {
    /// Your order ID -> the provider's reference and the amount.
    orders: HashMap<String, (String, String)>,
    /// The provider's reference -> your order ID, so one credit each.
    credited: HashMap<String, String>,
}

static SHOP: LazyLock<Mutex<Shop>> = LazyLock::new(Mutex::default);

fn shop() -> MutexGuard<'static, Shop> {
    SHOP.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn save(id: &str, reference: &str, amount: &str) {
    shop()
        .orders
        .insert(id.into(), (reference.into(), amount.into()));
}

pub fn reference(id: &str) -> Option<String> {
    Some(shop().orders.get(id)?.0.clone())
}

pub fn credit(id: &str) {
    let mut shop = shop();
    if let Some((reference, _)) = shop.orders.get(id).cloned() {
        shop.credited.insert(reference, id.into());
    }
}

pub fn credits(id: &str) -> usize {
    shop()
        .credited
        .values()
        .filter(|order| *order == id)
        .count()
}

/// Takes the raw bytes received and the path with its query.
pub fn on_callback(
    verifier: &Verifier,
    path: &str,
    headers: &[(&str, &[u8])],
    body: &[u8],
) -> Reply {
    match check(verifier, path, headers, body) {
        Ok(()) => ack("52"),
        Err(reason) => reject("52", reason),
    }
}

fn check(
    verifier: &Verifier,
    path: &str,
    headers: &[(&str, &[u8])],
    body: &[u8],
) -> Result<(), Reason> {
    // Refuses a header that came twice.
    let header = |name| single_header(headers.iter().copied(), name);
    let verified = verifier.verify(&Callback {
        method: "POST",
        path,
        timestamp: header("X-TIMESTAMP")?,
        signature: header("X-SIGNATURE")?,
        authorization: header("Authorization")?,
        body,
    })?;
    let paid: Value = serde_json::from_slice(&verified.body).map_err(|_| Reason::MalformedBody)?;

    let id = paid["originalPartnerReferenceNo"].as_str().unwrap_or("");
    let order = shop().orders.get(id).cloned();
    let Some((reference, amount)) = order else {
        return Err(Reason::NotFound);
    };
    if paid["originalReferenceNo"] != reference.as_str() {
        return Err(Reason::NotFound);
    }
    if paid["latestTransactionStatus"] != "00" {
        return Ok(());
    }
    if paid["amount"]["value"] != amount.as_str() || paid["amount"]["currency"] != "IDR" {
        return Err(Reason::InvalidAmount);
    }
    credit(id);
    Ok(())
}
```

## 6. Test your callback handler

The library builds a callback signed as a provider would, so your tests need no provider. Make a key pair for tests only; the test signs with the private half and the handler verifies with the public half.

```sh
openssl genpkey -algorithm RSA -pkeyopt rsa_keygen_bits:2048 -out test_private.pem
openssl pkey -in test_private.pem -pubout -out test_public.pem
```

### Node

`node/payments.test.mjs`:

<!-- doc: file node/payments.test.mjs -->
```js
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { signedCallback, Verifier } from "latih-snap";
import { credits, onCallback, orders } from "./payments.mjs";

const pem = (name) => readFileSync(new URL(`../${name}`, import.meta.url), "utf8");

test("a paid callback credits once, a forged one not at all", () => {
  const verifier = new Verifier({ mode: "rsa", key: pem("test_public.pem") });
  orders.set("order-1", { reference: "ref-1", amount: "10000.00" });
  const call = signedCallback({
    privateKey: pem("test_private.pem"),
    path: "/v1.0/qr/qr-mpm-notify",
    body: {
      originalPartnerReferenceNo: "order-1",
      originalReferenceNo: "ref-1",
      latestTransactionStatus: "00",
      amount: { value: "10000.00", currency: "IDR" },
    },
  });

  const forged = { ...call, body: Buffer.from(call.body.toString().replace("10000.00", "1.00")) };
  assert.equal(onCallback(verifier, forged).status, 401);
  assert.equal(credits("order-1"), 0);
  assert.equal(onCallback(verifier, call).status, 200);
  assert.equal(onCallback(verifier, call).status, 200);
  assert.equal(credits("order-1"), 1);
});
```

```sh
(cd node && node --test)
```

### Go

`go/payments_test.go`:

<!-- doc: file go/payments_test.go -->
```go
package main

import (
	"bytes"
	"os"
	"testing"

	latihsnap "github.com/straventa/latih/go"
)

func TestCallback(t *testing.T) {
	read := func(name string) string {
		text, err := os.ReadFile("../" + name)
		if err != nil {
			t.Fatal(err)
		}
		return string(text)
	}
	key, err := latihsnap.ParsePrivateKey(read("test_private.pem"))
	if err != nil {
		t.Fatal(err)
	}
	verifier, err := latihsnap.NewRSAVerifier(read("test_public.pem"), "")
	if err != nil {
		t.Fatal(err)
	}
	save("order-1", order{"ref-1", "10000.00"})
	call, err := latihsnap.TestCallbackRSA(key, "/v1.0/qr/qr-mpm-notify", []byte(`{"originalPartnerReferenceNo":"order-1",`+
		`"originalReferenceNo":"ref-1","latestTransactionStatus":"00","amount":{"value":"10000.00","currency":"IDR"}}`))
	if err != nil {
		t.Fatal(err)
	}

	forged := call
	forged.Body = bytes.Replace(call.Body, []byte("10000.00"), []byte("1.00"), 1)
	if status := onCallback(verifier, forged).Status; status != 401 || credits("order-1") != 0 {
		t.Fatalf("forged: %d, %d credits", status, credits("order-1"))
	}
	for range 2 {
		if status := onCallback(verifier, call).Status; status != 200 || credits("order-1") != 1 {
			t.Fatalf("paid: %d, %d credits", status, credits("order-1"))
		}
	}
}
```

```sh
(cd go && go test ./...)
```

### Java

`java/src/test/java/PaymentsTest.java`:

<!-- doc: file java/src/test/java/PaymentsTest.java -->
```java
import static java.nio.charset.StandardCharsets.UTF_8;
import static org.junit.jupiter.api.Assertions.assertEquals;

import io.github.straventa.latih.TestCallback;
import io.github.straventa.latih.Verifier;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Instant;
import org.junit.jupiter.api.Test;

class PaymentsTest {
    @Test
    void aPaidCallbackCreditsOnceAndAForgedOneNotAtAll() throws Exception {
        String path = "/v1.0/qr/qr-mpm-notify";
        Verifier verifier = Verifier.rsa(Files.readString(Path.of("../test_public.pem")), null);
        Payments.ORDERS.put("order-1", new Payments.Order("ref-1", "10000.00"));
        String body = "{\"originalPartnerReferenceNo\":\"order-1\",\"originalReferenceNo\":\"ref-1\","
                + "\"latestTransactionStatus\":\"00\",\"amount\":{\"value\":\"10000.00\",\"currency\":\"IDR\"}}";
        TestCallback call = TestCallback.rsa("POST", path, body.getBytes(UTF_8),
                Files.readString(Path.of("../test_private.pem")), Instant.now());

        byte[] forged = body.replace("10000.00", "1.00").getBytes(UTF_8);
        assertEquals(401, Payments.onCallback(verifier, "POST", path, call.headers(), forged).status());
        assertEquals(0, Payments.credits("order-1"));
        for (int i = 0; i < 2; i++) {
            assertEquals(200, Payments.onCallback(verifier, "POST", path, call.headers(), call.body()).status());
        }
        assertEquals(1, Payments.credits("order-1"));
    }
}
```

```sh
mvn -B -q -f java/pom.xml test
```

### PHP

`php/payments_test.php`. The same checks fit a PHPUnit test.

<!-- doc: file php/payments_test.php -->
```php
<?php

require __DIR__ . '/payments.php';

use Straventa\LatihSnap\{TestCallback, Verifier};

function check(bool $ok, string $what): void
{
    if (!$ok) {
        fwrite(STDERR, "FAIL: $what\n");
        exit(1);
    }
}

db(':memory:');
save('order-1', 'ref-1', '10000.00');
$verifier = Verifier::rsa(file_get_contents(__DIR__ . '/../test_public.pem'));
$call = TestCallback::signed('/v1.0/qr/qr-mpm-notify', json_encode([
    'originalPartnerReferenceNo' => 'order-1',
    'originalReferenceNo' => 'ref-1',
    'latestTransactionStatus' => '00',
    'amount' => ['value' => '10000.00', 'currency' => 'IDR'],
]), file_get_contents(__DIR__ . '/../test_private.pem'));
$send = fn (string $body) => onCallback($verifier, $call->method, $call->path, $call->headers, $body)->status;

check($send(str_replace('10000.00', '1.00', $call->body)) === 401, 'a forged callback is refused');
check(credits('order-1') === 0, 'a forged callback credits nothing');
check($send($call->body) === 200 && $send($call->body) === 200, 'a paid callback and its repeat succeed');
check(credits('order-1') === 1, 'one credit');
echo "ok\n";
```

```sh
php php/payments_test.php
```

### Rust

`rust/src/payments_test.rs`:

<!-- doc: file rust/src/payments_test.rs -->
```rust
use crate::payments::{credits, on_callback, save};
use latih_snap::{SigningKey, Verifier, signed_callback};
use std::{error::Error, fs, time::SystemTime};

#[test]
fn a_paid_callback_credits_once_and_a_forged_one_not_at_all() -> Result<(), Box<dyn Error>> {
    let private_key = fs::read_to_string("../test_private.pem")?;
    let verifier = Verifier::rsa(&fs::read_to_string("../test_public.pem")?, None)?;
    save("order-1", "ref-1", "10000.00");
    let body = concat!(
        r#"{"originalPartnerReferenceNo":"order-1","originalReferenceNo":"ref-1","#,
        r#""latestTransactionStatus":"00","amount":{"value":"10000.00","currency":"IDR"}}"#,
    );
    let key = SigningKey::Rsa {
        private_key: &private_key,
    };
    let call = signed_callback(
        "/v1.0/qr/qr-mpm-notify",
        body.as_bytes(),
        key,
        SystemTime::now(),
    )?;
    let headers: Vec<_> = call
        .headers
        .iter()
        .map(|(n, v)| (n, v.as_bytes()))
        .collect();

    let forged = body.replace("10000.00", "1.00");
    assert_eq!(
        on_callback(&verifier, &call.path, &headers, forged.as_bytes()).status,
        401
    );
    assert_eq!(credits("order-1"), 0);
    for _ in 0..2 {
        assert_eq!(
            on_callback(&verifier, &call.path, &headers, &call.body).status,
            200
        );
    }
    assert_eq!(credits("order-1"), 1);
    Ok(())
}
```

It runs with the app of the next step.

## 7. Run it against Latih

`latih check` sends your app right and wrong callbacks. It needs three test routes, to make an order, count its credits and ask for its status. They need no login, so they must **never** be in production.

Then pay an order yourself, with `latih up` as the provider. Save this as `try.sh`. It pays one order and sends a forged callback for another:

<!-- doc: file try.sh -->
```sh
set -eu
post() { curl -sS "$1" -H 'Content-Type: application/json' -d "$2"; }
field() { sed -n "s/.*\"$1\":\"\([^\"]*\)\".*/\1/p"; }
order() { post http://127.0.0.1:3000/latih/create '{"product":"qris"}'; }
act() { post http://127.0.0.1:8520/_latih/command "{\"type\":\"qris\",\"reference_no\":\"$1\",$2}" >/dev/null; sleep 2; }
credits() { post http://127.0.0.1:3000/latih/probe "{\"partnerReferenceNo\":\"$1\"}"; }

made=$(order)
act "$(echo "$made" | field referenceNo)" '"action":"pay"'
paid=$(credits "$(echo "$made" | field partnerReferenceNo)")
echo "paid order: $paid"

made=$(order)
act "$(echo "$made" | field referenceNo)" '"action":"notify","fault":"bad_signature"'
forged=$(credits "$(echo "$made" | field partnerReferenceNo)")
echo "forged callback: $forged"

# Your app refused it with 4015200, and credited only the paid order.
curl -sS http://127.0.0.1:8520/_latih/view | grep -q 4015200
[ "$paid" = '{"credits":1}' ] && [ "$forged" = '{"credits":0}' ]
```

Start your app, run `latih check` in a second terminal, then start `latih up` there and run `sh try.sh` in a third. All three run in the `shop` folder; load the settings in the app's terminal.

### Node

`node/app.mjs`:

<!-- doc: file node/app.mjs -->
```js
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { reject, Verifier } from "latih-snap";
import { credit, credits, onCallback, orders } from "./payments.mjs";
import { createQris, isPaid } from "./qris.mjs";

const key = readFileSync(process.env.SNAP_PROVIDER_KEY_FILE, "utf8");
const verifier = new Verifier({ mode: "rsa", key });

// The test routes of `latih check`. They need no login: never in production.
const testRoutes = {
  async "/latih/create"() {
    const id = randomUUID();
    const amount = "10000.00";
    const { referenceNo } = await createQris(id, amount);
    orders.set(id, { reference: referenceNo, amount });
    return { partnerReferenceNo: id, referenceNo, amount };
  },
  "/latih/probe": ({ partnerReferenceNo }) => ({ credits: credits(partnerReferenceNo) }),
  // For a callback that never came: ask, then credit.
  async "/latih/reconcile"({ partnerReferenceNo }) {
    if (await isPaid(orders.get(partnerReferenceNo).reference)) credit(partnerReferenceNo);
    return {};
  },
};

createServer(async (req, res) => {
  const send = ({ status, headers, body }) => res.writeHead(status, headers).end(body);
  try {
    const chunks = [];
    let size = 0;
    for await (const chunk of req) {
      if ((size += chunk.length) > 65536) return send(reject("bad-request", "52"));
      chunks.push(chunk);
    }
    // The raw bytes: the signature covers them.
    const body = Buffer.concat(chunks);
    if (req.url.startsWith("/v1.0/qr/qr-mpm-notify")) {
      return send(onCallback(verifier, { method: req.method, path: req.url, headers: req.headers, body }));
    }
    const route = process.env.LATIH_TEST_ROUTES === "1" && testRoutes[req.url];
    if (!route) return send({ status: 404, headers: {}, body: "" });
    const made = await route(JSON.parse(body));
    send({ status: 200, headers: { "Content-Type": "application/json" }, body: JSON.stringify(made) });
  } catch (error) {
    console.error(error.message);
    send(reject("internal", "52"));
  }
}).listen(3000, "127.0.0.1", () => console.log("http://127.0.0.1:3000"));
```

<!-- doc: background http://127.0.0.1:3000 -->
```sh
node node/app.mjs
```

```sh
latih check
```

<!-- doc: background http://127.0.0.1:8520 -->
```sh
latih up
```

```sh
sh try.sh
```

<!-- doc: stop -->

### Go

`go/main.go`:

<!-- doc: file go/main.go -->
```go
package main

import (
	"crypto/rand"
	"encoding/json"
	"io"
	"log"
	"net/http"
	"os"

	latihsnap "github.com/straventa/latih/go"
)

func main() {
	pem, err := os.ReadFile(os.Getenv("SNAP_PROVIDER_KEY_FILE"))
	if err != nil {
		log.Fatal(err)
	}
	verifier, err := latihsnap.NewRSAVerifier(string(pem), "")
	if err != nil {
		log.Fatal(err)
	}

	http.HandleFunc("POST /v1.0/qr/qr-mpm-notify", func(w http.ResponseWriter, r *http.Request) {
		// The raw bytes, with a limit: the signature covers them.
		body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 64<<10))
		if err != nil {
			latihsnap.Reject("52", latihsnap.MalformedBody).Write(w)
			return
		}
		onCallback(verifier, latihsnap.Callback{
			Method: r.Method, Path: r.RequestURI, Header: r.Header, Body: body,
		}).Write(w)
	})
	if os.Getenv("LATIH_TEST_ROUTES") == "1" {
		testRoutes()
	}

	log.Println("http://127.0.0.1:3000")
	log.Fatal(http.ListenAndServe("127.0.0.1:3000", nil))
}

// The test routes of `latih check`. They need no login: never in production.
func testRoutes() {
	route := func(path string, handle func(r *http.Request, id string) (any, error)) {
		http.HandleFunc("POST "+path, func(w http.ResponseWriter, r *http.Request) {
			var asked struct{ PartnerReferenceNo string }
			err := json.NewDecoder(r.Body).Decode(&asked)
			var made any
			if err == nil {
				made, err = handle(r, asked.PartnerReferenceNo)
			}
			if err != nil {
				log.Print(err)
				http.Error(w, "failed", http.StatusInternalServerError)
				return
			}
			w.Header().Set("Content-Type", "application/json")
			_ = json.NewEncoder(w).Encode(made)
		})
	}
	route("/latih/create", func(r *http.Request, _ string) (any, error) {
		id, amount := rand.Text(), "10000.00"
		reference, err := createQris(r.Context(), id, amount)
		save(id, order{reference, amount})
		return map[string]string{"partnerReferenceNo": id, "referenceNo": reference, "amount": amount}, err
	})
	route("/latih/probe", func(_ *http.Request, id string) (any, error) {
		return map[string]int{"credits": credits(id)}, nil
	})
	// For a callback that never came: ask, then credit.
	route("/latih/reconcile", func(r *http.Request, id string) (any, error) {
		o, _ := find(id)
		paid, err := isPaid(r.Context(), o.Reference)
		if paid {
			credit(id)
		}
		return struct{}{}, err
	})
}
```

<!-- doc: background http://127.0.0.1:3000 -->
```sh
go -C go run .
```

```sh
latih check
```

<!-- doc: background http://127.0.0.1:8520 -->
```sh
latih up
```

```sh
sh try.sh
```

<!-- doc: stop -->

### Java

`java/src/main/java/App.java`:

<!-- doc: file java/src/main/java/App.java -->
```java
import com.fasterxml.jackson.databind.JsonNode;
import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpServer;
import io.github.straventa.latih.Reason;
import io.github.straventa.latih.Reply;
import io.github.straventa.latih.Verifier;
import java.io.IOException;
import java.net.InetSocketAddress;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.Executors;

public class App {
    public static void main(String[] args) throws IOException {
        Verifier verifier = Verifier.rsa(
                Files.readString(Path.of(System.getenv("SNAP_PROVIDER_KEY_FILE"))), null);
        boolean testRoutes = "1".equals(System.getenv("LATIH_TEST_ROUTES"));
        HttpServer server = HttpServer.create(new InetSocketAddress("127.0.0.1", 3000), 0);
        server.createContext("/", exchange -> {
            try {
                // The raw bytes, with a limit: the signature covers them.
                byte[] body = exchange.getRequestBody().readNBytes(65_536);
                String path = exchange.getRequestURI().toString();
                if (path.startsWith("/v1.0/qr/qr-mpm-notify")) {
                    send(exchange, Payments.onCallback(
                            verifier, exchange.getRequestMethod(), path, exchange.getRequestHeaders(), body));
                } else if (testRoutes && path.startsWith("/latih/")) {
                    byte[] made = SnapClient.JSON.writeValueAsBytes(test(path, SnapClient.JSON.readTree(body)));
                    exchange.getResponseHeaders().set("Content-Type", "application/json");
                    exchange.sendResponseHeaders(200, made.length);
                    exchange.getResponseBody().write(made);
                    exchange.close();
                } else {
                    exchange.sendResponseHeaders(404, -1);
                    exchange.close();
                }
            } catch (Exception e) {
                System.err.println(e.getMessage());
                send(exchange, Reply.reject(Reason.INTERNAL, "52"));
            }
        });
        server.setExecutor(Executors.newCachedThreadPool());
        server.start();
        System.out.println("http://127.0.0.1:3000");
    }

    private static void send(HttpExchange exchange, Reply reply) throws IOException {
        try (exchange) {
            reply.headers().forEach(exchange.getResponseHeaders()::set);
            exchange.sendResponseHeaders(reply.status(), reply.body().length);
            exchange.getResponseBody().write(reply.body());
        }
    }

    /** The test routes of {@code latih check}. They need no login: never in production. */
    private static Object test(String path, JsonNode asked) throws Exception {
        String id = asked.path("partnerReferenceNo").asText();
        switch (path) {
            case "/latih/create": {
                String order = UUID.randomUUID().toString();
                String amount = "10000.00";
                String reference = Qris.create(order, amount);
                Payments.ORDERS.put(order, new Payments.Order(reference, amount));
                return Map.of("partnerReferenceNo", order, "referenceNo", reference, "amount", amount);
            }
            case "/latih/probe":
                return Map.of("credits", Payments.credits(id));
            case "/latih/reconcile":
                // For a callback that never came: ask, then credit.
                if (Qris.isPaid(Payments.ORDERS.get(id).reference())) {
                    Payments.credit(id);
                }
                return Map.of();
            default:
                throw new IllegalArgumentException("no such route");
        }
    }
}
```

<!-- doc: background http://127.0.0.1:3000 -->
```sh
mvn -B -q -f java/pom.xml compile org.codehaus.mojo:exec-maven-plugin:3.6.3:java
```

```sh
latih check
```

<!-- doc: background http://127.0.0.1:8520 -->
```sh
latih up
```

```sh
sh try.sh
```

<!-- doc: stop -->

### PHP

`php/public/index.php`:

<!-- doc: file php/public/index.php -->
```php
<?php

require __DIR__ . '/../qris.php';
require __DIR__ . '/../payments.php';

use Straventa\LatihSnap\{Reason, Response, Verifier};

$path = $_SERVER['REQUEST_URI'];
try {
    if (str_starts_with($path, '/v1.0/qr/qr-mpm-notify')) {
        $verifier = Verifier::rsa(file_get_contents(getenv('SNAP_PROVIDER_KEY_FILE')));
        // The path with its query as received, and the raw bytes.
        onCallback($verifier, $_SERVER['REQUEST_METHOD'], $path, getallheaders(),
            file_get_contents('php://input', length: 65536))->send();
    } elseif (getenv('LATIH_TEST_ROUTES') === '1' && str_starts_with($path, '/latih/')) {
        header('Content-Type: application/json');
        echo json_encode(testRoute($path, json_decode(file_get_contents('php://input'), true)));
    } else {
        http_response_code(404);
    }
} catch (Throwable $e) {
    error_log($e->getMessage());
    Response::reject('52', Reason::InternalError)->send();
}

/** The test routes of `latih check`. They need no login: never in production. */
function testRoute(string $path, array $asked): array|object
{
    $id = $asked['partnerReferenceNo'] ?? '';
    if ($path === '/latih/create') {
        $id = bin2hex(random_bytes(16));
        $amount = '10000.00';
        $reference = createQris($id, $amount)['referenceNo'];
        save($id, $reference, $amount);

        return ['partnerReferenceNo' => $id, 'referenceNo' => $reference, 'amount' => $amount];
    }
    if ($path === '/latih/probe') {
        return ['credits' => credits($id)];
    }
    // /latih/reconcile, for a callback that never came: ask, then credit.
    $order = find($id);
    if (isPaid($order['reference'])) {
        credit($order);
    }

    return (object) [];
}
```

PHP's built-in server is for tests only. It needs several workers, as `latih check` sends callbacks at the same time:

<!-- doc: background http://127.0.0.1:3000 -->
```sh
PHP_CLI_SERVER_WORKERS=6 php -S 127.0.0.1:3000 -t php/public php/public/index.php
```

```sh
latih check
```

<!-- doc: background http://127.0.0.1:8520 -->
```sh
latih up
```

```sh
sh try.sh
```

<!-- doc: stop -->

### Rust

`rust/src/main.rs`:

<!-- doc: file rust/src/main.rs -->
```rust
mod payments;
#[cfg(test)]
mod payments_test;
mod qris;
mod snap;

use latih_snap::{Reason, Verifier, reject};
use serde_json::{Value, json};
use snap::{Failure, setting};
use std::{fs, io::Read, sync::Arc, thread, time::SystemTime, time::UNIX_EPOCH};
use tiny_http::{Header, Request, Response, Server};

fn main() -> Result<(), Failure> {
    let key = fs::read_to_string(setting("SNAP_PROVIDER_KEY_FILE")?)?;
    let verifier = Arc::new(Verifier::rsa(&key, None)?);
    let server = Server::http("127.0.0.1:3000")?;
    println!("http://127.0.0.1:3000");
    for request in server.incoming_requests() {
        let verifier = verifier.clone();
        thread::spawn(move || {
            if let Err(error) = serve(&verifier, request) {
                eprintln!("{error}");
            }
        });
    }
    Ok(())
}

fn serve(verifier: &Verifier, mut request: Request) -> Result<(), Failure> {
    // The raw bytes, with a limit: the signature covers them.
    let mut body = Vec::new();
    request.as_reader().take(65536).read_to_end(&mut body)?;
    let path = request.url().to_owned();
    let (status, headers, text) = if path.starts_with("/v1.0/qr/qr-mpm-notify") {
        let received: Vec<_> = request
            .headers()
            .iter()
            .map(|h| (h.field.as_str().as_str(), h.value.as_str().as_bytes()))
            .collect();
        let reply = payments::on_callback(verifier, &path, &received, &body);
        (reply.status, reply.headers.to_vec(), reply.body)
    } else if setting("LATIH_TEST_ROUTES").is_ok_and(|on| on == "1") && path.starts_with("/latih/")
    {
        match test_route(&path, &serde_json::from_slice(&body)?) {
            Ok(made) => (
                200,
                vec![("Content-Type", "application/json".to_owned())],
                made.to_string(),
            ),
            Err(error) => {
                eprintln!("{error}");
                let reply = reject("52", Reason::Internal);
                (reply.status, reply.headers.to_vec(), reply.body)
            }
        }
    } else {
        (404, Vec::new(), String::new())
    };
    let mut response = Response::from_string(text).with_status_code(status);
    for (name, value) in headers {
        response.add_header(Header::from_bytes(name, value).map_err(|()| "bad header")?);
    }
    Ok(request.respond(response)?)
}

/// The test routes of `latih check`. They need no login: never in production.
fn test_route(path: &str, asked: &Value) -> Result<Value, Failure> {
    let id = asked["partnerReferenceNo"].as_str().unwrap_or("");
    match path {
        "/latih/create" => {
            let id = format!(
                "order-{}",
                SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos()
            );
            let amount = "10000.00";
            let reference = qris::create_qris(&id, amount)?;
            payments::save(&id, &reference, amount);
            Ok(json!({ "partnerReferenceNo": id, "referenceNo": reference, "amount": amount }))
        }
        "/latih/probe" => Ok(json!({ "credits": payments::credits(id) })),
        // For a callback that never came: ask, then credit.
        "/latih/reconcile" => {
            let reference = payments::reference(id).ok_or("no such order")?;
            if qris::is_paid(&reference)? {
                payments::credit(id);
            }
            Ok(json!({}))
        }
        _ => Err("no such route".into()),
    }
}
```

With axum, a `Reply` is `(StatusCode::from_u16(reply.status)?, reply.headers, reply.body)`; in a nested router take the path from `OriginalUri`.

```sh
(cd rust && cargo test)
```

<!-- doc: background http://127.0.0.1:3000 -->
```sh
cargo run --manifest-path rust/Cargo.toml
```

```sh
latih check
```

<!-- doc: background http://127.0.0.1:8520 -->
```sh
latih up
```

```sh
sh try.sh
```

<!-- doc: stop -->

## Before you go live

- `LATIH_TEST_ROUTES` is not set in production, and `/latih/create` answers 404 there.
- The keys, the client ID, the secret and the address come from your provider.
- With PHP, the web server serves only `public/`. The token file, the database and your code are outside it, as in the sample.
- Orders are in your database, with a unique key on the provider's reference.
- Something queries unpaid orders, for a callback that never came.
- Your provider's own sandbox has been tested too. Passing here is not a certification.

Each library has more: [Node](../../node/README.md), [Go](../../go/README.md), [Java](../../java/README.md), [PHP](../../php/README.md), [Rust](../../crates/latih-snap/README.md). If a check fails, see [Fix a failed check](fix-failed-checks.md).
