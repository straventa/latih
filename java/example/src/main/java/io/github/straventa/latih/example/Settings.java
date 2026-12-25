package io.github.straventa.latih.example;

import java.io.IOException;
import java.io.UncheckedIOException;
import java.nio.file.Files;
import java.nio.file.Path;
import org.springframework.stereotype.Component;

/** The values `latih init` made. A real app takes them from its secret store. */
@Component
class Settings {
    final String url = env("LATIH_URL", "http://127.0.0.1:8520");
    final boolean hmac = env("LATIH_SIGNING", "rsa").equals("hmac");
    final String clientId = file("client_id").strip();
    final String clientSecret = file("client_secret").strip();
    final String privateKey = file("app_private.pem");
    final String providerKey = file("provider_public.pem");

    private static String env(String name, String otherwise) {
        String value = System.getenv(name);
        return value == null ? otherwise : value;
    }

    private static String file(String name) {
        try {
            return Files.readString(Path.of(env("LATIH_DIR", ".latih"), name));
        } catch (IOException e) {
            throw new UncheckedIOException(e);
        }
    }
}
