package io.github.straventa.latih;

import java.time.Instant;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;

/** A signed callback for your tests. Sign with test keys only. */
public final class TestCallback {
    private final Map<String, List<String>> headers = new LinkedHashMap<>();
    private final byte[] body;

    private TestCallback(Map<String, String> signed, byte[] body) {
        this.body = body.clone();
        signed.forEach((name, value) -> headers.put(name, List.of(value)));
        headers.put("Content-Type", List.of("application/json"));
        headers.put("X-PARTNER-ID", List.of("test-partner"));
        headers.put("X-EXTERNAL-ID", List.of(UUID.randomUUID().toString()));
        headers.put("CHANNEL-ID", List.of("95221"));
    }

    /** Signed with an RSA private key, as a provider in RSA mode would. */
    public static TestCallback rsa(
            String method, String path, byte[] body, String privateKeyPem, Instant now) {
        return new TestCallback(
                Snap.signTransactionRsa(method, path, body, privateKeyPem, now), body);
    }

    /** Signed with HMAC and the client secret, with the access token your app issued. */
    public static TestCallback hmac(
            String method,
            String path,
            byte[] body,
            String accessToken,
            String clientSecret,
            Instant now) {
        return new TestCallback(
                Snap.signTransaction(method, path, body, accessToken, clientSecret, now), body);
    }

    /** Ready to pass to {@link Verifier#verify}. */
    public Map<String, List<String>> headers() {
        return headers;
    }

    public byte[] body() {
        return body.clone();
    }
}
