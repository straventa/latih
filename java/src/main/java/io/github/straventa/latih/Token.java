package io.github.straventa.latih;

import java.time.Duration;
import java.util.Objects;

/** An access token and how long it lasts from when it was asked for. */
public final class Token {
    private final String value;
    private final Duration lifetime;

    public Token(String value, Duration lifetime) {
        this.value = Objects.requireNonNull(value);
        this.lifetime = Objects.requireNonNull(lifetime);
    }

    public String value() {
        return value;
    }

    public Duration lifetime() {
        return lifetime;
    }

    /** Hides the token. */
    @Override
    public String toString() {
        return "Token[lifetime=" + lifetime + "]";
    }
}
