package io.github.straventa.latih;

import java.util.List;
import java.util.Map;

/**
 * Verifies transaction callbacks. You choose RSA or HMAC; it is never guessed from the request.
 * There is no age limit on a callback, because a provider may resend the same one for hours.
 *
 * <p>{@code X-EXTERNAL-ID}, {@code X-PARTNER-ID} and {@code CHANNEL-ID} are not signed. An attacker
 * can change them on a replay, so find duplicates by the reference in the verified body.
 *
 * <p>A right signature does not name the merchant: a provider may use one key for all its
 * merchants. Match {@code originalReferenceNo} in the body to the one the provider returned for that
 * order, not only your own reference.
 */
public final class Verifier {
    private final Keys keys;
    /** HMAC signs the access token too; RSA does not. */
    private final boolean symmetric;

    private Verifier(Keys keys, boolean symmetric) {
        this.keys = keys;
        this.symmetric = symmetric;
    }

    /**
     * For callbacks signed with the sender's RSA private key. Takes public keys in PEM; {@code
     * next} may be null.
     */
    public static Verifier rsa(String current, String next) {
        return new Verifier(new Keys(current, next, Signatures::rsaPublic), false);
    }

    /** For callbacks signed with HMAC and the client secret; {@code next} may be null. */
    public static Verifier hmac(String current, String next) {
        return new Verifier(new Keys(current, next, Signatures::hmac), true);
    }

    /**
     * Tries the received bytes as they are, then the minified body. With HMAC, this says nothing
     * about whether the access token was ever issued: check {@link Verified#accessToken()}
     * afterwards.
     *
     * @param path relative URL with its query, exactly as received
     * @param headers every header as received; names are matched ignoring case
     * @param body the raw bytes received
     */
    public Verified verify(
            String method, String path, Map<String, ? extends List<String>> headers, byte[] body)
            throws RejectedException {
        String signature = Headers.required(headers, "X-SIGNATURE", Reason.MISSING_SIGNATURE);
        String timestamp = Headers.required(headers, "X-TIMESTAMP", Reason.MISSING_TIMESTAMP);
        // A time holds ':' too, so only the strict form keeps the signed string from being split
        // another way. Its age is not limited.
        TokenVerifier.unixSeconds(timestamp);
        String token = symmetric ? bearer(Headers.single(headers, "Authorization")) : null;
        byte[] decoded = Signatures.base64(signature);
        if (decoded == null) {
            throw new RejectedException(Reason.BAD_SIGNATURE);
        }
        KeySlot key = keys.matching(string(method, path, token, body, timestamp), decoded);
        if (key != null) {
            return new Verified(body, key, token);
        }
        byte[] small = Minify.minify(body);
        if (small == null) {
            throw new RejectedException(Reason.MALFORMED_BODY);
        }
        key = keys.matching(string(method, path, token, small, timestamp), decoded);
        if (key == null) {
            throw new RejectedException(Reason.BAD_SIGNATURE);
        }
        return new Verified(small, key, token);
    }

    private static String string(
            String method, String path, String token, byte[] body, String timestamp) {
        return Snap.join(method, path, token, Minify.sha256Hex(body), timestamp);
    }

    /** The token in {@code Bearer <token>}. One with ':' could be part of the signed path. */
    private static String bearer(String authorization) throws RejectedException {
        if (authorization != null) {
            int space = authorization.indexOf(' ');
            if (space > 0 && authorization.substring(0, space).equalsIgnoreCase("Bearer")) {
                String token = authorization.substring(space + 1).strip();
                if (!token.isEmpty() && token.indexOf(':') < 0) {
                    return token;
                }
            }
        }
        throw new RejectedException(Reason.MISSING_TOKEN);
    }
}
