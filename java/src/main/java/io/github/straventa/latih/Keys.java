package io.github.straventa.latih;

import java.util.function.Function;

/** The current key and, while keys are being changed, the next one. */
final class Keys {
    private final Signatures.Check current;
    private final Signatures.Check next;

    Keys(String current, String next, Function<String, Signatures.Check> parse) {
        this.current = parse.apply(current);
        this.next = next == null ? null : parse.apply(next);
    }

    /** The key that made this base64 signature, or null. */
    KeySlot matching(String stringToSign, byte[] signature) {
        if (signature == null) {
            return null;
        }
        if (current.matches(stringToSign, signature)) {
            return KeySlot.CURRENT;
        }
        return next != null && next.matches(stringToSign, signature) ? KeySlot.NEXT : null;
    }
}
