package io.github.straventa.latih;

import static io.github.straventa.latih.Fixtures.bytes;
import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertNull;

import java.time.Instant;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import org.junit.jupiter.api.Test;

/** Every case in spec/vectors.json. */
class VectorsTest {
    private static String string(Map<String, Object> c, String name) {
        return (String) c.get(name);
    }

    /** The name the vectors use: BadSignature, not BAD_SIGNATURE. */
    private static String camel(Enum<?> value) {
        StringBuilder out = new StringBuilder();
        for (String word : value.name().split("_")) {
            out.append(word.charAt(0)).append(word.substring(1).toLowerCase(Locale.ROOT));
        }
        return out.toString();
    }

    private static List<Map<String, Object>> section(String name, int atLeast) {
        List<Map<String, Object>> cases = Fixtures.vectors(name);
        assertFalse(cases.size() < atLeast, name);
        return cases;
    }

    private static String stringToSign(Map<String, Object> c) {
        if (c.get("kind").equals("token")) {
            return Snap.stringToSignToken(string(c, "client_id"), string(c, "timestamp"));
        }
        return Snap.stringToSign(
                string(c, "method"),
                string(c, "path"),
                bytes(c.get("body")),
                string(c, "access_token"),
                string(c, "timestamp"));
    }

    private static String sign(String signer, String text) {
        return signer.startsWith("hmac")
                ? Signatures.signHmac(Fixtures.secret(signer), text)
                : Signatures.signRsa(Fixtures.privateKey(signer), text);
    }

    @Test
    void minify() {
        for (Map<String, Object> c : section("minify", 9)) {
            String name = string(c, "name");
            byte[] small = Minify.minify(bytes(c.get("body")));
            if (c.get("minified") == null) {
                assertNull(small, name);
            } else {
                assertArrayEquals(bytes(c.get("minified")), small, name);
                assertEquals(c.get("sha256"), Minify.sha256Hex(small), name);
            }
        }
    }

    @Test
    void signatures() {
        for (Map<String, Object> c : section("signatures", 10)) {
            String name = string(c, "name");
            String text = stringToSign(c);
            assertEquals(c.get("string_to_sign"), text, name);
            boolean hmac = c.get("kind").equals("symmetric");
            Signatures.Check check =
                    hmac
                            ? Signatures.hmac(Fixtures.secret("hmac"))
                            : Signatures.rsaPublic(Fixtures.publicKey("rsa"));
            String signature = string(c, "signature");
            boolean valid = (Boolean) c.get("valid");
            assertEquals(valid, check.matches(text, Signatures.base64(signature)), name);
            assertEquals(valid, sign(hmac ? "hmac" : "rsa", text).equals(signature), name);
        }
    }

    @Test
    void tokenRequests() {
        for (Map<String, Object> c : section("token_requests", 16)) {
            String name = string(c, "name");
            Object expected = c.getOrDefault("expected_client_id", c.get("client_id"));
            TokenVerifier verifier =
                    new TokenVerifier(
                            (String) expected,
                            Fixtures.publicKey("rsa"),
                            (Boolean) c.get("has_next") ? Fixtures.publicKey("rsa-next") : null);
            Map<String, List<String>> headers =
                    Fixtures.headers(
                            "X-CLIENT-KEY", c.get("client_id"),
                            "X-TIMESTAMP", c.get("timestamp"),
                            "X-SIGNATURE", c.get("signature"));
            String found;
            try {
                found =
                        camel(
                                verifier.verifyTokenRequest(
                                        headers, Instant.ofEpochSecond((Long) c.get("now"))));
            } catch (RejectedException e) {
                found = camel(e.reason());
            }
            assertEquals(c.get("expect"), found, name);
        }
    }

    private static Verifier verifier(boolean hmac, boolean hasNext) {
        return hmac
                ? Verifier.hmac(
                        Fixtures.secret("hmac"), hasNext ? Fixtures.secret("hmac-next") : null)
                : Verifier.rsa(
                        Fixtures.publicKey("rsa"),
                        hasNext ? Fixtures.publicKey("rsa-next") : null);
    }

    @Test
    void callbacks() {
        for (Map<String, Object> c : section("callbacks", 21)) {
            String name = string(c, "name");
            Map<String, List<String>> headers =
                    Fixtures.headers(
                            "x-timestamp", c.get("timestamp"),
                            "x-signature", c.get("signature"),
                            "authorization", c.get("authorization"));
            String found;
            byte[] matched = null;
            try {
                Verified verified =
                        verifier(c.get("mode").equals("hmac"), (Boolean) c.get("has_next"))
                                .verify(
                                        string(c, "method"),
                                        string(c, "path"),
                                        headers,
                                        bytes(c.get("body")));
                found = camel(verified.key());
                matched = verified.body();
            } catch (RejectedException e) {
                found = camel(e.reason());
            }
            assertEquals(c.get("expect"), found, name);
            Object body = c.get("matched_body");
            assertArrayEquals(body == null ? null : bytes(body), matched, name);
        }
    }

    @Test
    void secrets() {
        for (Map<String, Object> c : section("secrets", 10)) {
            String found = "Ok";
            try {
                Verifier.hmac(string(c, "secret"), null);
            } catch (BadKeyException e) {
                found = camel(e.problem());
            }
            assertEquals(c.get("expect"), found, string(c, "name"));
        }
    }

    /**
     * The library does not explain mistakes. It must still accept the right cases and refuse the
     * wrong ones. A signer that hashes the body without minifying it is right too (assumption 5).
     */
    @Test
    void explainCases() {
        for (Map<String, Object> c : section("explain", 22)) {
            String name = string(c, "name");
            if (c.get("signed_with") != null && c.get("encoding").equals("base64")) {
                String ours = sign(string(c, "signed_with"), string(c, "signed_string"));
                assertEquals(c.get("signature"), ours, name);
            }
            boolean accepted = true;
            try {
                if (c.get("kind").equals("token")) {
                    Instant now = java.time.OffsetDateTime.parse(string(c, "timestamp")).toInstant();
                    new TokenVerifier(string(c, "client_id"), Fixtures.publicKey("rsa"), null)
                            .verifyTokenRequest(
                                    Fixtures.headers(
                                            "X-CLIENT-KEY", c.get("client_id"),
                                            "X-TIMESTAMP", c.get("timestamp"),
                                            "X-SIGNATURE", c.get("signature")),
                                    now);
                } else {
                    Object token = c.get("access_token");
                    verifier(c.get("key").equals("hmac"), false)
                            .verify(
                                    string(c, "method"),
                                    string(c, "path"),
                                    Fixtures.headers(
                                            "X-TIMESTAMP", c.get("timestamp"),
                                            "X-SIGNATURE", c.get("signature"),
                                            "Authorization",
                                                    token == null ? null : "Bearer " + token),
                                    bytes(c.get("body")));
                }
            } catch (RejectedException e) {
                accepted = false;
            }
            Object expect = c.get("expect");
            assertEquals(
                    expect.equals("Valid") || expect.equals("BodyNotMinified"), accepted, name);
        }
    }
}
