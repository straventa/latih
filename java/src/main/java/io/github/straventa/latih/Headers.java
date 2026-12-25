package io.github.straventa.latih;

import java.util.List;
import java.util.Map;

/** Header lookup that ignores case. */
final class Headers {
    private Headers() {}

    /** The only value of a header, or null if there is none. */
    static String single(Map<String, ? extends List<String>> headers, String name)
            throws RejectedException {
        String found = null;
        for (Map.Entry<String, ? extends List<String>> header : headers.entrySet()) {
            if (!name.equalsIgnoreCase(header.getKey()) || header.getValue() == null) {
                continue;
            }
            for (String value : header.getValue()) {
                if (found != null) {
                    throw new RejectedException(Reason.REPEATED_HEADER);
                }
                found = value == null ? "" : value;
            }
        }
        return found;
    }

    /** The only value of a header that must be there and not blank. */
    static String required(
            Map<String, ? extends List<String>> headers, String name, Reason missing)
            throws RejectedException {
        String value = single(headers, name);
        if (value == null || value.isBlank()) {
            throw new RejectedException(missing);
        }
        return value;
    }
}
