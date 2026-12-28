package io.github.straventa.latih;

import java.time.DateTimeException;
import java.time.Instant;
import java.time.LocalDateTime;
import java.time.ZoneOffset;
import java.util.List;
import java.util.Map;
import java.util.regex.Matcher;
import java.util.regex.Pattern;

/** Verifies access token requests, which are always signed with RSA. */
public final class TokenVerifier {
    /** How far a timestamp may be from now, either way. */
    private static final long MAX_AGE_SECONDS = 5 * 60;

    private static final Pattern TIMESTAMP =
            Pattern.compile(
                    "(\\d{4})-(\\d\\d)-(\\d\\d)T(\\d\\d):(\\d\\d):(\\d\\d)(?:\\.\\d+)?"
                            + "(?:Z|([+-])(\\d\\d):(\\d\\d))");

    private final String clientId;
    private final Keys keys;

    /**
     * Takes the ID of the one client to accept, and that client's public keys in PEM; {@code next}
     * may be null. A signature alone does not say whom a request was meant for, so a request with
     * another {@code X-CLIENT-KEY} is refused.
     */
    public TokenVerifier(String clientId, String current, String next) {
        this.clientId = clientId;
        this.keys = new Keys(current, next, Signatures::rsaPublic);
    }

    public KeySlot verifyTokenRequest(Map<String, ? extends List<String>> headers, Instant now)
            throws RejectedException {
        String signature = Headers.required(headers, "X-SIGNATURE", Reason.MISSING_SIGNATURE);
        String timestamp = Headers.required(headers, "X-TIMESTAMP", Reason.MISSING_TIMESTAMP);
        String sender = Headers.single(headers, "X-CLIENT-KEY");
        if (sender == null || !sender.equals(clientId)) {
            throw new RejectedException(Reason.WRONG_CLIENT_ID);
        }
        long sent = unixSeconds(timestamp);
        if (Math.abs(now.getEpochSecond() - sent) > MAX_AGE_SECONDS) {
            throw new RejectedException(Reason.STALE_TIMESTAMP);
        }
        KeySlot key =
                keys.matching(
                        Snap.stringToSignToken(sender, timestamp), Signatures.base64(signature));
        if (key == null) {
            throw new RejectedException(Reason.BAD_SIGNATURE);
        }
        return key;
    }

    /** The time in the one accepted form; callbacks use it too. */
    static long unixSeconds(String timestamp) throws RejectedException {
        Matcher m = TIMESTAMP.matcher(timestamp);
        if (m.matches()) {
            try {
                long local =
                        LocalDateTime.of(
                                        number(m, 1), number(m, 2), number(m, 3),
                                        number(m, 4), number(m, 5), number(m, 6))
                                .toEpochSecond(ZoneOffset.UTC);
                if (m.group(7) == null) {
                    return local;
                }
                int hours = number(m, 8);
                int minutes = number(m, 9);
                if (hours <= 23 && minutes <= 59) {
                    long offset = hours * 3600L + minutes * 60L;
                    return m.group(7).equals("+") ? local - offset : local + offset;
                }
            } catch (DateTimeException e) {
                // A date or time that does not exist.
            }
        }
        throw new RejectedException(Reason.MALFORMED_TIMESTAMP);
    }

    private static int number(Matcher m, int group) {
        return Integer.parseInt(m.group(group));
    }
}
