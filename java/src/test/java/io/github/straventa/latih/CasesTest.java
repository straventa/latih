package io.github.straventa.latih;

import static io.github.straventa.latih.Fixtures.bytes;
import static io.github.straventa.latih.Fixtures.headers;
import static org.junit.jupiter.api.Assertions.assertArrayEquals;
import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.nio.charset.StandardCharsets;
import java.security.GeneralSecurityException;
import java.security.KeyPair;
import java.security.KeyPairGenerator;
import java.security.PrivateKey;
import java.security.Signature;
import java.security.spec.ECGenParameterSpec;
import java.security.spec.PKCS8EncodedKeySpec;
import java.time.Instant;
import java.util.Base64;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import javax.crypto.Mac;
import javax.crypto.spec.SecretKeySpec;
import org.junit.jupiter.api.Test;

/** Cases every Latih library is tested with, beyond the shared vectors. */
class CasesTest {
    private static final Instant NOW = Instant.parse("2026-01-15T03:00:00Z");
    private static final String PATH = "/notify?x=1&y=2";
    private static final String SECRET = Fixtures.secret("hmac");
    private static final String PRIVATE = Fixtures.privateKey("rsa");
    private static final String PUBLIC = Fixtures.publicKey("rsa");

    private final Verifier hmac = Verifier.hmac(SECRET, null);
    private final Verifier rsa = Verifier.rsa(PUBLIC, null);

    private List<Verifier> both() {
        return List.of(hmac, rsa);
    }

    /** A callback of {@code body}, signed the way {@code verifier} checks. */
    private TestCallback signed(Verifier verifier, String body) {
        return verifier == hmac
                ? TestCallback.hmac("POST", PATH, bytes(body), "tok", SECRET, NOW)
                : TestCallback.rsa("POST", PATH, bytes(body), PRIVATE, NOW);
    }

    private static Reason refused(
            Verifier verifier,
            String method,
            String path,
            Map<String, List<String>> headers,
            byte[] body) {
        return assertThrows(
                        RejectedException.class,
                        () -> verifier.verify(method, path, headers, body))
                .reason();
    }

    private static Map<String, List<String>> with(TestCallback callback, String name, String value) {
        Map<String, List<String>> headers = new HashMap<>(callback.headers());
        headers.put(name, List.of(value));
        return headers;
    }

    @Test
    void unicodeEscapesAndBigNumbersAreSignedByteForByte() throws Exception {
        String small =
                "{\"\":\"\",\"name\":\"Budi é 漢 🎉\",\"note\":\"a \\\"b\\\" \\\\ \\u005cu00e9 \\/ {  }\","
                        + "\"amount\":12345678901234567890.00,\"n\":1E400}";
        byte[] spaced = bytes("{\r\n\t" + small.substring(1, small.length() - 1) + "\n} ");
        for (Verifier verifier : both()) {
            Map<String, List<String>> headers = signed(verifier, small).headers();
            assertArrayEquals(bytes(small), verifier.verify("POST", PATH, headers, spaced).body());
            // The same JSON value, written another way.
            for (String[] change :
                    new String[][] {
                        {"890.00", "890.0"},
                        {"\\/", "/"},
                        {"1E400", "1e400"},
                        {"{  }", "{ }"},
                        {"é", "\\u005cu00e9"},
                    }) {
                String other = small.replace(change[0], change[1]);
                assertEquals(
                        Reason.BAD_SIGNATURE,
                        refused(verifier, "POST", PATH, headers, bytes(other)),
                        change[1]);
            }
        }
    }

    @Test
    void anEmptyBodyAndALargeOne() throws Exception {
        String large = "{\"a\":[" + "1,".repeat(1 << 18) + "1]}";
        for (Verifier verifier : both()) {
            Map<String, List<String>> headers = signed(verifier, "").headers();
            verifier.verify("POST", PATH, headers, new byte[0]);
            assertEquals(0, verifier.verify("POST", PATH, headers, bytes(" \r\n")).body().length);
            assertEquals(
                    Reason.BAD_SIGNATURE, refused(verifier, "POST", PATH, headers, bytes("{}")));
            byte[] spaced = bytes(large.replace(",", ", "));
            assertArrayEquals(
                    bytes(large),
                    verifier.verify("POST", PATH, signed(verifier, large).headers(), spaced).body());
        }
    }

    @Test
    void theVerifiedBodyIsACopy() throws Exception {
        for (Verifier verifier : both()) {
            TestCallback callback = signed(verifier, "{\"a\":1}");
            byte[] body = callback.body();
            Verified verified = verifier.verify("POST", PATH, callback.headers(), body);
            body[5] = '9';
            verified.body()[5] = '8';
            assertArrayEquals(bytes("{\"a\":1}"), verified.body());
        }
    }

    @Test
    void thePathAndMethodAreSignedAsReceived() {
        for (Verifier verifier : both()) {
            TestCallback callback = signed(verifier, "{\"a\":1}");
            for (String path :
                    List.of(
                            "/notify",
                            "/notify?y=2&x=1",
                            "/notify/?x=1&y=2",
                            "//notify?x=1&y=2",
                            "/./notify?x=1&y=2",
                            "/a/../notify?x=1&y=2",
                            "/%6Eotify?x=1&y=2",
                            "/NOTIFY?x=1&y=2",
                            "/notify?x=1&y=2#f",
                            "http://localhost/notify?x=1&y=2")) {
                assertEquals(
                        Reason.BAD_SIGNATURE,
                        refused(verifier, "POST", path, callback.headers(), callback.body()),
                        path);
            }
            assertEquals(
                    Reason.BAD_SIGNATURE,
                    refused(verifier, "post", PATH, callback.headers(), callback.body()));
        }
    }

    private static String mac(String algorithm, String secret, String text)
            throws GeneralSecurityException {
        Mac mac = Mac.getInstance(algorithm);
        mac.init(new SecretKeySpec(secret.getBytes(StandardCharsets.UTF_8), algorithm));
        return Base64.getEncoder().encodeToString(mac.doFinal(bytes(text)));
    }

    private static String rsaSign(String algorithm, String text) throws GeneralSecurityException {
        byte[] der =
                Base64.getMimeDecoder().decode(PRIVATE.replaceAll("-----[^-]+-----", "").strip());
        PrivateKey key =
                java.security.KeyFactory.getInstance("RSA")
                        .generatePrivate(new PKCS8EncodedKeySpec(der));
        Signature signer = Signature.getInstance(algorithm);
        signer.initSign(key);
        signer.update(bytes(text));
        return Base64.getEncoder().encodeToString(signer.sign());
    }

    @Test
    void aSignatureOfAnotherAlgorithmIsRefused() throws Exception {
        String time = Snap.timestamp(NOW);
        byte[] body = bytes("{\"a\":1}");
        String withToken = Snap.stringToSign("POST", PATH, body, "tok", time);
        String without = Snap.stringToSign("POST", PATH, body, null, time);
        Object[][] cases = {
            {hmac, mac("HmacSHA256", SECRET, withToken)},
            {hmac, rsaSign("SHA256withRSA", withToken)},
            {rsa, rsaSign("SHA512withRSA", without)},
            {rsa, mac("HmacSHA512", PUBLIC, without)},
        };
        for (Object[] c : cases) {
            Verifier verifier = (Verifier) c[0];
            Map<String, List<String>> headers =
                    with(signed(verifier, "{\"a\":1}"), "X-SIGNATURE", (String) c[1]);
            assertEquals(
                    Reason.BAD_SIGNATURE, refused(verifier, "POST", PATH, headers, body));
        }
    }

    @Test
    void base64WrittenAnotherWayIsRefused() {
        for (Verifier verifier : both()) {
            TestCallback callback = signed(verifier, "{}");
            String right = callback.headers().get("X-SIGNATURE").get(0);
            for (String signature :
                    List.of(
                            right.replace('+', '-').replace('/', '_').replace("=", ""),
                            right + "\n",
                            right.substring(0, 8) + " " + right.substring(8),
                            right.substring(0, right.length() - 4),
                            right + "AAAA",
                            right + ", " + right)) {
                assertEquals(
                        Reason.BAD_SIGNATURE,
                        refused(
                                verifier,
                                "POST",
                                PATH,
                                with(callback, "X-SIGNATURE", signature),
                                callback.body()),
                        signature);
            }
        }
    }

    @Test
    void theAuthorizationHeader() throws Exception {
        TestCallback callback = signed(hmac, "{}");
        for (String value : List.of("bearer tok", "BEARER  tok ")) {
            Map<String, List<String>> headers = with(callback, "Authorization", value);
            assertEquals("tok", hmac.verify("POST", PATH, headers, bytes("{}")).accessToken());
        }
        for (String value :
                List.of("", "  ", "Bearer", "Bearer   ", "Bearertok", "Basic tok", "tok",
                        " tok", "xBearer tok", "Basic Bearer tok", "Bearer a:tok", "Bearer :tok")) {
            assertEquals(
                    Reason.MISSING_TOKEN,
                    refused(hmac, "POST", PATH, with(callback, "Authorization", value),
                            bytes("{}")),
                    value);
        }
        assertEquals(
                Reason.BAD_SIGNATURE,
                refused(hmac, "POST", PATH, with(callback, "Authorization", "Bearer tok2"),
                        bytes("{}")));
        assertNull(rsa.verify("POST", PATH, signed(rsa, "{}").headers(), bytes("{}")).accessToken());
    }

    private static Map<String, List<String>> tokenHeaders(String clientId, String time) {
        return new HashMap<>(
                headers(
                        "X-CLIENT-KEY", clientId,
                        "X-TIMESTAMP", time,
                        "X-SIGNATURE",
                                Signatures.signRsa(
                                        PRIVATE, Snap.stringToSignToken(clientId, time))));
    }

    @Test
    void aTokenRequestCountsTheOffsetAndTakesOneExactClientId() throws Exception {
        TokenVerifier tokens = new TokenVerifier("client-1", PUBLIC, null);
        for (String time :
                List.of(
                        "2026-01-15T03:00:00Z",
                        "2026-01-14T22:00:00-05:00",
                        "2026-01-15T08:30:00+05:30",
                        "2026-01-15T10:00:00.999999999+07:00",
                        "2026-01-15T03:05:00-00:00",
                        "2026-01-15T10:04:59+07:00",
                        // The last hour, minute and second, and the last offset.
                        "2026-01-14T23:59:59-03:00",
                        "2026-01-16T02:59:00+23:59",
                        "2026-01-14T03:01:00-23:59")) {
            assertEquals(
                    KeySlot.CURRENT,
                    tokens.verifyTokenRequest(tokenHeaders("client-1", time), NOW),
                    time);
        }
        // Right if the sign of the offset were read the other way.
        for (String time : List.of(
                "2026-01-14T20:00:00+07:00",
                "2026-01-15T08:00:00-05:00",
                "2026-01-15T10:05:01+07:00")) {
            assertEquals(Reason.STALE_TIMESTAMP, refusedToken(tokens, tokenHeaders("client-1", time)));
        }
        for (String clientId : List.of("CLIENT-1", "client-1 ", "client-10", "client")) {
            assertEquals(
                    Reason.WRONG_CLIENT_ID,
                    refusedToken(tokens, tokenHeaders(clientId, "2026-01-15T03:00:00Z")),
                    clientId);
        }
        for (String name : List.of("X-SIGNATURE", "X-TIMESTAMP", "X-CLIENT-KEY")) {
            Map<String, List<String>> twice = tokenHeaders("client-1", "2026-01-15T03:00:00Z");
            twice.put(name.toLowerCase(java.util.Locale.ROOT), twice.get(name));
            assertEquals(Reason.REPEATED_HEADER, refusedToken(tokens, twice), name);
        }
    }

    private static Reason refusedToken(TokenVerifier tokens, Map<String, List<String>> headers) {
        return assertThrows(RejectedException.class, () -> tokens.verifyTokenRequest(headers, NOW))
                .reason();
    }

    private static KeyPair pair(String algorithm, int bits) throws GeneralSecurityException {
        KeyPairGenerator generator = KeyPairGenerator.getInstance(algorithm);
        if (algorithm.equals("EC")) {
            generator.initialize(new ECGenParameterSpec("secp256r1"));
        } else {
            generator.initialize(bits);
        }
        return generator.generateKeyPair();
    }

    private static String pem(String label, byte[] der) {
        return "-----BEGIN " + label + "-----\n"
                + Base64.getMimeEncoder().encodeToString(der)
                + "\n-----END " + label + "-----\n";
    }

    private static void assertProblem(BadKeyException.Problem problem, Runnable use) {
        assertEquals(problem, assertThrows(BadKeyException.class, use::run).problem());
    }

    @Test
    void keysThatAreJustTooShortOrOfAnotherKind() throws Exception {
        KeyPair shortPair = pair("RSA", 2047);
        String shortPublic = pem("PUBLIC KEY", shortPair.getPublic().getEncoded());
        String shortPrivate = pem("PRIVATE KEY", shortPair.getPrivate().getEncoded());
        KeyPair curve = pair("EC", 0);
        String curvePublic = pem("PUBLIC KEY", curve.getPublic().getEncoded());
        String curvePrivate = pem("PRIVATE KEY", curve.getPrivate().getEncoded());

        assertProblem(BadKeyException.Problem.TOO_SHORT, () -> Verifier.rsa(shortPublic, null));
        assertProblem(BadKeyException.Problem.TOO_SHORT, () -> Verifier.rsa(PUBLIC, shortPublic));
        assertProblem(
                BadKeyException.Problem.TOO_SHORT,
                () -> Snap.signTokenRequest("c", shortPrivate, NOW));
        assertProblem(BadKeyException.Problem.PUBLIC, () -> Verifier.rsa(curvePublic, null));
        assertProblem(
                BadKeyException.Problem.PRIVATE,
                () -> Snap.signTokenRequest("c", curvePrivate, NOW));
        for (String bad :
                List.of(
                        PUBLIC.replace("PUBLIC KEY", "RSA PUBLIC KEY"),
                        PUBLIC.replace("-----END PUBLIC KEY-----", ""),
                        "-----BEGIN PUBLIC KEY-----\nA\n-----END PUBLIC KEY-----",
                        "-----BEGIN PUBLIC KEY-----\nAAAA\n-----END PUBLIC KEY-----")) {
            assertProblem(BadKeyException.Problem.PUBLIC, () -> Verifier.rsa(bad, null));
            assertProblem(
                    BadKeyException.Problem.PUBLIC, () -> new TokenVerifier("c", PUBLIC, bad));
        }
    }

    @Test
    void signingRefusesTheSecretsThatVerifyingRefuses() {
        byte[] body = bytes("{}");
        assertProblem(
                BadKeyException.Problem.SECRET_IS_PEM,
                () -> Snap.signTransaction("POST", PATH, body, "tok", PUBLIC, NOW));
        assertProblem(
                BadKeyException.Problem.BLANK_SECRET,
                () -> Snap.signTransaction("POST", PATH, body, "tok", " ", NOW));
    }

    @Test
    void theStringToSignNeedsAWholeBody() {
        String time = Snap.timestamp(NOW);
        assertEquals("2026-01-15T10:00:00+07:00", time);
        assertThrows(
                IllegalArgumentException.class,
                () -> Snap.stringToSign("POST", PATH, bytes("{\"a"), null, time));
    }

    @Test
    void aMemberNeverReplacesTheResponseCodeOrMessage() {
        for (String member : List.of("responseCode", "responseMessage")) {
            assertThrows(
                    IllegalArgumentException.class, () -> Reply.ack("25", member, "\"x\""), member);
        }
        assertEquals(
                "{\"responseCode\":\"2002500\",\"responseMessage\":\"Successful\",\"a\":\"é\"}",
                new String(Reply.ack("25", "a", "\"é\"").body(), StandardCharsets.UTF_8));
        for (String service : List.of("5", "520", "5a", " 52", "")) {
            assertThrows(IllegalArgumentException.class, () -> Reply.ack(service), service);
            assertThrows(
                    IllegalArgumentException.class,
                    () -> Reply.reject(Reason.INTERNAL, service),
                    service);
        }
    }

    @Test
    void whiteSpaceBeforeThePemLineIsNoFault() {
        Verifier.rsa("\n\n" + PUBLIC + "\n ", null);
    }

    @Test
    void aSecretThatOnlyLooksALittleLikeAKeyIsASecret() {
        // Base64 that reads as DER, and is no key.
        for (String secret : List.of("MAMCAQE=", "MAYCAQEEAQE=", "MAEC", "MAA=", "====")) {
            Verifier.hmac(secret, null);
        }
    }
}
