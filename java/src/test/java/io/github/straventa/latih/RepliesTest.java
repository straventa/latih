package io.github.straventa.latih;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertTrue;

import java.nio.charset.StandardCharsets;
import java.util.List;
import java.util.Locale;
import java.util.Map;
import org.junit.jupiter.api.Test;

/** Every case in spec/replies.json: the answer that refuses a callback. */
class RepliesTest {
    @Test
    void replies() {
        List<Map<String, Object>> cases = Fixtures.replies();
        assertFalse(cases.isEmpty());
        for (Map<String, Object> c : cases) {
            // NotFound in the file is NOT_FOUND here.
            String name = ((String) c.get("reason")).replaceAll("(?<!^)(?=[A-Z])", "_");
            Reply reply =
                    Reply.reject(
                            Reason.valueOf(name.toUpperCase(Locale.ROOT)), (String) c.get("service"));
            assertEquals((Long) c.get("status"), (long) reply.status(), name);
            String body = new String(reply.body(), StandardCharsets.UTF_8);
            assertTrue(body.contains("\"responseCode\":\"" + c.get("responseCode") + "\""), name);
        }
    }
}
