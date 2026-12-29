package io.github.straventa.latih;

import static io.github.straventa.latih.Fixtures.bytes;
import static io.github.straventa.latih.Fixtures.headers;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.time.Instant;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Base64;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.Random;
import org.junit.jupiter.api.Test;

class HostileInputTest {
    private static final Instant NOW = Instant.parse("2026-01-15T03:00:00Z");
    private static final String PATH = "/v1.0/qr/qr-mpm-notify";
    private static final byte[] BODY = bytes("{\"a\": 1}");
    private static final String SECRET = Fixtures.secret("hmac");

    private final Verifier hmac = Verifier.hmac(SECRET, null);
    private final Verifier rsa = Verifier.rsa(Fixtures.publicKey("rsa"), null);
    private final TokenVerifier tokens =
            new TokenVerifier("app", Fixtures.publicKey("rsa"), null);

    private static Map<String, List<String>> signed() {
        return new HashMap<>(
                TestCallback.hmac("POST", PATH, BODY, "tok", SECRET, NOW).headers());
    }

    private static Reason refused(Verifier verifier, Map<String, List<String>> headers) {
        return assertThrows(
                        RejectedException.class,
                        () -> verifier.verify("POST", PATH, headers, BODY))
                .reason();
    }

    @Test
    void helperBuildsCallbacksThatVerify() throws Exception {
        Verified verified = hmac.verify("POST", PATH, signed(), BODY);
        assertEquals("tok", verified.accessToken());
        TestCallback other =
                TestCallback.rsa("POST", PATH, BODY, Fixtures.privateKey("rsa"), NOW);
        assertEquals(
                KeySlot.CURRENT,
                rsa.verify("POST", PATH, other.headers(), other.body()).key());
        assertFalse(verified.toString().contains("tok"));
        assertEquals("Verified[bodyBytes=7, key=CURRENT]", verified.toString());
    }

    @Test
    void signedTokenRequestVerifies() throws Exception {
        Map<String, List<String>> headers = new HashMap<>();
        Snap.signTokenRequest("app", Fixtures.privateKey("rsa"), NOW)
                .forEach((name, value) -> headers.put(name.toLowerCase(java.util.Locale.ROOT), List.of(value)));
        assertEquals(KeySlot.CURRENT, tokens.verifyTokenRequest(headers, NOW));
    }

    @Test
    void repeatedSignedHeadersAreRefused() {
        for (String name : List.of("X-SIGNATURE", "X-TIMESTAMP", "Authorization")) {
            Map<String, List<String>> twice = signed();
            String value = twice.get(name).get(0);
            twice.put(name, List.of(value, value));
            assertEquals(Reason.REPEATED_HEADER, refused(hmac, twice), name);

            Map<String, List<String>> otherCase = signed();
            otherCase.put(name.toLowerCase(java.util.Locale.ROOT), List.of(value));
            assertEquals(Reason.REPEATED_HEADER, refused(hmac, otherCase), name);
        }
    }

    @Test
    void brokenHeadersGiveAReason() {
        Map<String, List<String>> odd = new HashMap<>();
        odd.put(null, List.of("HTTP/1.1 200"));
        assertEquals(Reason.MISSING_SIGNATURE, refused(hmac, odd));
        odd.put("X-SIGNATURE", null);
        assertEquals(Reason.MISSING_SIGNATURE, refused(hmac, odd));
        odd.put("X-SIGNATURE", Arrays.asList((String) null));
        assertEquals(Reason.MISSING_SIGNATURE, refused(hmac, odd));
        odd.put("X-SIGNATURE", new ArrayList<>());
        assertEquals(Reason.MISSING_SIGNATURE, refused(hmac, odd));
        odd.put("X-SIGNATURE", List.of("   "));
        assertEquals(Reason.MISSING_SIGNATURE, refused(hmac, odd));

        for (String signature :
                List.of("x", "====", "AAAA", "a b", "\u0000", "é", "A".repeat(100_000))) {
            Map<String, List<String>> headers = signed();
            headers.put("X-SIGNATURE", List.of(signature));
            assertEquals(Reason.BAD_SIGNATURE, refused(hmac, headers));
            assertEquals(Reason.BAD_SIGNATURE, refused(rsa, headers));
        }
    }

    @Test
    void signatureWithoutItsPaddingIsRefused() {
        Map<String, List<String>> headers = signed();
        headers.put(
                "X-SIGNATURE", List.of(headers.get("X-SIGNATURE").get(0).replace("=", "")));
        assertEquals(Reason.BAD_SIGNATURE, refused(hmac, headers));
    }

    @Test
    void randomBytesNeverCrash() {
        Random random = new Random(1);
        for (int i = 0; i < 2000; i++) {
            byte[] body = new byte[random.nextInt(64)];
            random.nextBytes(body);
            byte[] signature = new byte[random.nextBoolean() ? 64 : 256];
            random.nextBytes(signature);
            byte[] text = new byte[random.nextInt(40)];
            random.nextBytes(text);
            Map<String, List<String>> headers =
                    headers(
                            "X-SIGNATURE", Base64.getEncoder().encodeToString(signature),
                            "X-TIMESTAMP", i % 2 == 0 ? "2026-01-15T10:00:00+07:00" : new String(text) + "x",
                            "X-CLIENT-KEY", "app",
                            "Authorization", i % 4 < 2 ? "Bearer token" : "Bearer " + new String(text));
            assertThrows(RejectedException.class, () -> hmac.verify("POST", PATH, headers, body));
            assertThrows(RejectedException.class, () -> rsa.verify("POST", PATH, headers, body));
            assertThrows(
                    RejectedException.class, () -> tokens.verifyTokenRequest(headers, NOW));
        }
    }

    @Test
    void oddTimestampsAreRefused() {
        for (String timestamp :
                List.of(
                        "2026-01-15",
                        "2026-01-15t10:00:00+07:00",
                        "2026-01-15T10:00:00+0700",
                        "2026-01-15T10:00:00.+07:00",
                        "2026-01-15T10:00:00+07:00 ",
                        "2026-01-15T10:00:00+24:00",
                        "2026-01-15T10:00:00+07:60",
                        "2026-13-15T10:00:00Z",
                        "2026-04-31T10:00:00Z",
                        "2026-01-15T24:00:00Z",
                        "2026-01-15T10:00:60Z",
                        "+026-01-15T10:00:00Z",
                        "2026-01-15T1\u0660:00:00Z")) {
            Map<String, List<String>> headers =
                    headers("X-SIGNATURE", "AAAA", "X-TIMESTAMP", timestamp, "X-CLIENT-KEY", "app");
            RejectedException e =
                    assertThrows(
                            RejectedException.class,
                            () -> tokens.verifyTokenRequest(headers, NOW));
            assertEquals(Reason.MALFORMED_TIMESTAMP, e.reason(), timestamp);
            // A callback takes the same form, at any age.
            assertEquals(Reason.MALFORMED_TIMESTAMP, refused(hmac, headers(
                    "X-SIGNATURE", "AAAA", "X-TIMESTAMP", timestamp,
                    "Authorization", "Bearer tok")), timestamp);
            assertEquals(Reason.MALFORMED_TIMESTAMP, refused(rsa, headers), timestamp);
        }
    }

    @Test
    void unsafeKeysAreRefusedWithoutBeingShown() throws Exception {
        KeyPairGenerator generator = KeyPairGenerator.getInstance("RSA");
        generator.initialize(1024);
        KeyPair pair = generator.generateKeyPair();
        String publicPem = pem("PUBLIC KEY", pair.getPublic().getEncoded());
        String privatePem = pem("PRIVATE KEY", pair.getPrivate().getEncoded());

        assertProblem(BadKeyException.Problem.TOO_SHORT, () -> Verifier.rsa(publicPem, null));
        assertProblem(
                BadKeyException.Problem.TOO_SHORT,
                () -> Snap.signTokenRequest("app", privatePem, NOW));
        assertProblem(BadKeyException.Problem.PUBLIC, () -> Verifier.rsa(privatePem, null));
        assertProblem(
                BadKeyException.Problem.PUBLIC,
                () -> Verifier.rsa(Fixtures.publicKey("rsa"), "nonsense"));
        assertProblem(
                BadKeyException.Problem.PRIVATE,
                () -> Snap.signTokenRequest("app", publicPem, NOW));
        assertProblem(
                BadKeyException.Problem.BLANK_SECRET, () -> Verifier.hmac(SECRET, " \n"));
        assertProblem(
                BadKeyException.Problem.SECRET_IS_PEM, () -> Verifier.hmac(publicPem, null));
    }

    private static void assertProblem(BadKeyException.Problem problem, Runnable use) {
        BadKeyException e = assertThrows(BadKeyException.class, use::run);
        assertEquals(problem, e.problem());
        assertFalse(e.getMessage().contains("MI"));
    }

    private static String pem(String label, byte[] der) {
        return "-----BEGIN " + label + "-----\n"
                + Base64.getMimeEncoder().encodeToString(der)
                + "\n-----END " + label + "-----\n";
    }

    @Test
    void replies() {
        Reply refused = Reply.reject(Reason.BAD_SIGNATURE, "52");
        assertEquals(401, refused.status());
        assertEquals(
                "{\"responseCode\":\"4015200\",\"responseMessage\":\"the signature does not match\"}",
                new String(refused.body()));
        assertEquals(
                "{\"responseCode\":\"2002500\",\"responseMessage\":\"Successful\",\"v\":{}}",
                new String(Reply.ack("25", "v", "{}").body()));
        assertEquals("application/json", Reply.ack("52").headers().get("Content-Type"));
        assertThrows(IllegalArgumentException.class, () -> Reply.ack("5\""));
    }

    @Test
    void signingRefusesNoAccessToken() {
        for (String token : Arrays.asList(null, "", "  ")) {
            assertThrows(
                    IllegalArgumentException.class,
                    () -> Snap.signTransaction("POST", PATH, BODY, token, SECRET, NOW));
        }
    }
}
