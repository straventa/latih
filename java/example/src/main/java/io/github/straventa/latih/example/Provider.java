package io.github.straventa.latih.example;

import io.github.straventa.latih.Snap;
import io.github.straventa.latih.Token;
import io.github.straventa.latih.TokenCache;
import java.io.IOException;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.time.Duration;
import java.time.Instant;
import java.util.Map;
import java.util.concurrent.atomic.AtomicLong;
import org.springframework.stereotype.Component;
import tools.jackson.databind.json.JsonMapper;

/** Calls from the app to the provider. */
@Component
class Provider {
    private static final Duration TIMEOUT = Duration.ofSeconds(5);

    private final Settings settings;
    private final JsonMapper json;
    private final HttpClient http = HttpClient.newBuilder().connectTimeout(TIMEOUT).build();
    private final TokenCache tokens = new TokenCache(this::fetchToken);
    private final AtomicLong externalId = new AtomicLong(System.currentTimeMillis() * 1000);

    Provider(Settings settings, JsonMapper json) {
        this.settings = settings;
        this.json = json;
    }

    /** A signed call. A token the provider no longer knows is replaced once. */
    Map<?, ?> call(String path, Map<String, ?> value) throws Exception {
        byte[] body = json.writeValueAsBytes(value);
        for (int attempt = 1; ; attempt++) {
            String token = tokens.get();
            Map<String, String> headers =
                    Snap.signTransaction(
                            "POST", path, body, token, settings.clientSecret, Instant.now());
            headers.put("X-PARTNER-ID", settings.clientId);
            headers.put("X-EXTERNAL-ID", Long.toString(externalId.incrementAndGet()));
            headers.put("CHANNEL-ID", "95221");
            HttpResponse<byte[]> response = post(path, headers, body);
            Map<?, ?> reply = json.readValue(response.body(), Map.class);
            if (response.statusCode() < 300) {
                return reply;
            }
            String code = String.valueOf(reply.get("responseCode"));
            // 401, any service, case 01: invalid token.
            if (attempt > 1 || !code.matches("401..01")) {
                throw new IOException("the provider answered " + code);
            }
            tokens.forget(token);
        }
    }

    private Token fetchToken() throws Exception {
        HttpResponse<byte[]> response =
                post(
                        "/v1.0/access-token/b2b",
                        Snap.signTokenRequest(settings.clientId, settings.privateKey, Instant.now()),
                        json.writeValueAsBytes(Map.of("grantType", "client_credentials")));
        Map<?, ?> reply = json.readValue(response.body(), Map.class);
        if (response.statusCode() != 200) {
            throw new IOException("no access token: " + reply.get("responseCode"));
        }
        long seconds = Long.parseLong((String) reply.get("expiresIn"));
        return new Token((String) reply.get("accessToken"), Duration.ofSeconds(seconds));
    }

    private HttpResponse<byte[]> post(String path, Map<String, String> headers, byte[] body)
            throws IOException, InterruptedException {
        HttpRequest.Builder request =
                HttpRequest.newBuilder(URI.create(settings.url + path))
                        .timeout(TIMEOUT)
                        .header("Content-Type", "application/json")
                        .POST(HttpRequest.BodyPublishers.ofByteArray(body));
        headers.forEach(request::header);
        return http.send(request.build(), HttpResponse.BodyHandlers.ofByteArray());
    }
}
