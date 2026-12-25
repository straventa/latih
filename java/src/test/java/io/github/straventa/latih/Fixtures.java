package io.github.straventa.latih;

import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** The shared vectors and the public test keys in ../spec. Maven runs in java/. */
final class Fixtures {
    private static final Path SPEC = Path.of("..", "spec");

    private Fixtures() {}

    static String read(Path path) {
        try {
            return Files.readString(path, StandardCharsets.UTF_8);
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
    }

    static String key(String name) {
        return read(SPEC.resolve("keys").resolve(name));
    }

    static String publicKey(String name) {
        return key(name + "-public.pem");
    }

    static String privateKey(String name) {
        return key(name + "-private.pem");
    }

    static String secret(String name) {
        return key(name + "-secret.txt");
    }

    @SuppressWarnings("unchecked")
    static List<Map<String, Object>> vectors(String section) {
        Map<String, Object> all =
                (Map<String, Object>) Json.parse(read(SPEC.resolve("vectors.json")));
        return (List<Map<String, Object>>) all.get(section);
    }

    @SuppressWarnings("unchecked")
    static List<Map<String, Object>> replies() {
        return (List<Map<String, Object>>) Json.parse(read(SPEC.resolve("replies.json")));
    }

    /** Headers, leaving out those whose value is null. */
    static Map<String, List<String>> headers(Object... namesAndValues) {
        Map<String, List<String>> headers = new LinkedHashMap<>();
        for (int i = 0; i < namesAndValues.length; i += 2) {
            if (namesAndValues[i + 1] != null) {
                headers.put((String) namesAndValues[i], List.of((String) namesAndValues[i + 1]));
            }
        }
        return headers;
    }

    static byte[] bytes(Object text) {
        return ((String) text).getBytes(StandardCharsets.UTF_8);
    }
}
