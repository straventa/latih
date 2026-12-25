package io.github.straventa.latih;

/** A callback whose signature is right. */
public final class Verified {
    private final byte[] body;
    private final KeySlot key;
    private final String accessToken;

    Verified(byte[] body, KeySlot key, String accessToken) {
        this.body = body.clone();
        this.key = key;
        this.accessToken = accessToken;
    }

    /** The exact bytes the signature covers. Parse these, not the received ones. */
    public byte[] body() {
        return body.clone();
    }

    public KeySlot key() {
        return key;
    }

    /**
     * HMAC only, else null: the signed access token. Check that you issued it and that it has not
     * expired.
     */
    public String accessToken() {
        return accessToken;
    }

    /** Hides the body and the token, so that neither ends up in a log. */
    @Override
    public String toString() {
        return "Verified[bodyBytes=" + body.length + ", key=" + key + "]";
    }
}
