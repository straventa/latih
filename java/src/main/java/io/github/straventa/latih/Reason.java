package io.github.straventa.latih;

/** Why a request is refused, with the SNAP HTTP status and case code to answer. */
public enum Reason {
    /** No {@code X-SIGNATURE}, or an empty one. */
    MISSING_SIGNATURE(400, "02", "the signature is missing or empty"),
    /** No {@code X-TIMESTAMP}, or an empty one. */
    MISSING_TIMESTAMP(400, "02", "the timestamp is missing or empty"),
    /** HMAC only: no {@code Authorization: Bearer} token. */
    MISSING_TOKEN(401, "01", "the bearer access token is missing"),
    /** For your code: the token of a verified HMAC callback is not one you issued. */
    INVALID_TOKEN(401, "01", "the access token is not valid"),
    /** A header that takes part in the check came more than once. */
    REPEATED_HEADER(400, "01", "a signed header is repeated"),
    /** Token requests only. */
    WRONG_CLIENT_ID(401, "00", "the client ID is not the expected one"),
    /** {@code X-TIMESTAMP} is not in the accepted form. */
    MALFORMED_TIMESTAMP(400, "01", "the timestamp is not ISO 8601 with an offset"),
    /** Token requests only: more than 5 minutes from now. */
    STALE_TIMESTAMP(401, "00", "the timestamp is more than 5 minutes from now"),
    /** The body ends inside a JSON string, or is not the JSON expected. */
    MALFORMED_BODY(400, "00", "the body is not valid JSON"),
    /** The signature does not match. */
    BAD_SIGNATURE(401, "00", "the signature does not match"),
    /** For your code: no such order. Services 24 and 25 answer case 12, which names the bill. */
    NOT_FOUND(404, "01", "transaction not found"),
    /** For your code: the amount or currency is not the order's. */
    INVALID_AMOUNT(404, "13", "invalid amount"),
    /** For your code: something failed on your side. */
    INTERNAL(500, "00", "internal error");

    private final int status;
    private final String caseCode;
    private final String message;

    Reason(int status, String caseCode, String message) {
        this.status = status;
        this.caseCode = caseCode;
        this.message = message;
    }

    /** The HTTP status to answer with. */
    public int status() {
        return status;
    }

    /** The last two digits of the SNAP response code. */
    public String caseCode() {
        return caseCode;
    }

    /** A short text without any value from the request. */
    public String message() {
        return message;
    }
}
