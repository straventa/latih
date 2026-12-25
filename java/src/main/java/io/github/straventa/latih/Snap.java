package io.github.straventa.latih;

import java.time.Instant;
import java.time.ZoneOffset;
import java.time.format.DateTimeFormatter;
import java.util.LinkedHashMap;
import java.util.Locale;
import java.util.Map;

/**
 * Builds the string to sign and signs requests you send. In a string to sign, {@code path} is the
 * relative URL with its query, and the body is hashed minified.
 */
public final class Snap {
    private static final DateTimeFormatter TIMESTAMP =
            DateTimeFormatter.ofPattern("uuuu-MM-dd'T'HH:mm:ssxxx", Locale.ROOT)
                    .withZone(ZoneOffset.ofHours(7));

    private Snap() {}

    /** The {@code X-TIMESTAMP} form, in Jakarta time. */
    public static String timestamp(Instant instant) {
        return TIMESTAMP.format(instant);
    }

    /** For the access token request. */
    public static String stringToSignToken(String clientId, String timestamp) {
        return clientId + "|" + timestamp;
    }

    /**
     * For a transaction. Pass the access token for HMAC, or null for the RSA form without one.
     *
     * @throws IllegalArgumentException if the body ends inside a JSON string
     */
    public static String stringToSign(
            String method, String path, byte[] body, String accessToken, String timestamp) {
        byte[] small = Minify.minify(body);
        if (small == null) {
            throw new IllegalArgumentException("the body ends inside a JSON string");
        }
        return join(method, path, accessToken, Minify.sha256Hex(small), timestamp);
    }

    static String join(String method, String path, String token, String hash, String timestamp) {
        String tokenPart = token == null ? "" : token + ":";
        return method + ":" + path + ":" + tokenPart + hash + ":" + timestamp;
    }

    /** The headers of an access token request, signed with your RSA private key (PKCS#8 PEM). */
    public static Map<String, String> signTokenRequest(
            String clientId, String privateKeyPem, Instant now) {
        String time = timestamp(now);
        Map<String, String> headers = new LinkedHashMap<>();
        headers.put("X-TIMESTAMP", time);
        headers.put("X-CLIENT-KEY", clientId);
        headers.put(
                "X-SIGNATURE",
                Signatures.signRsa(privateKeyPem, stringToSignToken(clientId, time)));
        return headers;
    }

    /**
     * The signature headers of a transaction with an access token (HMAC-SHA512). Add {@code
     * Content-Type}, {@code X-PARTNER-ID}, {@code X-EXTERNAL-ID} and {@code CHANNEL-ID} yourself,
     * and send the same body.
     *
     * @throws IllegalArgumentException if the access token is null or blank, or the body ends
     *     inside a JSON string
     */
    public static Map<String, String> signTransaction(
            String method,
            String path,
            byte[] body,
            String accessToken,
            String clientSecret,
            Instant now) {
        if (accessToken == null || accessToken.isBlank()) {
            throw new IllegalArgumentException("there is no access token");
        }
        String time = timestamp(now);
        String string = stringToSign(method, path, body, accessToken, time);
        Map<String, String> headers = new LinkedHashMap<>();
        headers.put("Authorization", "Bearer " + accessToken);
        headers.put("X-TIMESTAMP", time);
        headers.put("X-SIGNATURE", Signatures.signHmac(clientSecret, string));
        return headers;
    }

    /** The same without an access token, signed with your RSA private key. */
    public static Map<String, String> signTransactionRsa(
            String method, String path, byte[] body, String privateKeyPem, Instant now) {
        String time = timestamp(now);
        String string = stringToSign(method, path, body, null, time);
        Map<String, String> headers = new LinkedHashMap<>();
        headers.put("X-TIMESTAMP", time);
        headers.put("X-SIGNATURE", Signatures.signRsa(privateKeyPem, string));
        return headers;
    }
}
