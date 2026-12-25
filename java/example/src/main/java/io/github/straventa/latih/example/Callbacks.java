package io.github.straventa.latih.example;

import io.github.straventa.latih.Reason;
import io.github.straventa.latih.RejectedException;
import io.github.straventa.latih.Reply;
import io.github.straventa.latih.TokenVerifier;
import io.github.straventa.latih.Verified;
import io.github.straventa.latih.Verifier;
import jakarta.servlet.http.HttpServletRequest;
import java.io.IOException;
import java.security.SecureRandom;
import java.time.Instant;
import java.util.Collections;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import org.slf4j.Logger;
import org.slf4j.LoggerFactory;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RestController;
import tools.jackson.core.JacksonException;
import tools.jackson.databind.json.JsonMapper;

/** What the provider calls. */
@RestController
class Callbacks {
    private static final Logger log = LoggerFactory.getLogger(Callbacks.class);
    private static final int MAX_BODY = 65_536;

    private final Orders orders;
    private final JsonMapper json;
    private final Verifier verifier;
    private final TokenVerifier tokenVerifier;
    /** Tokens given to the provider, and when each ends. */
    private final Map<String, Instant> issued = new ConcurrentHashMap<>();
    private final SecureRandom random = new SecureRandom();

    Callbacks(Settings settings, Orders orders, JsonMapper json) {
        this.orders = orders;
        this.json = json;
        this.verifier =
                settings.hmac
                        ? Verifier.hmac(settings.clientSecret, null)
                        : Verifier.rsa(settings.providerKey, null);
        this.tokenVerifier = new TokenVerifier(settings.clientId, settings.providerKey, null);
    }

    /** The provider asks for a token before it sends HMAC callbacks. */
    @PostMapping("/v1.0/access-token/b2b")
    ResponseEntity<?> token(HttpServletRequest request) {
        try {
            tokenVerifier.verifyTokenRequest(headers(request), Instant.now());
        } catch (RejectedException e) {
            return send(Reply.reject(e.reason(), "73"));
        }
        byte[] bytes = new byte[24];
        random.nextBytes(bytes);
        String token = String.format("%048x", new java.math.BigInteger(1, bytes));
        issued.put(token, Instant.now().plusSeconds(900));
        return ResponseEntity.ok(
                Map.of(
                        "responseCode", "2007300",
                        "responseMessage", "Successful",
                        "accessToken", token,
                        "tokenType", "Bearer",
                        "expiresIn", "900"));
    }

    @PostMapping("/v1.0/qr/qr-mpm-notify")
    ResponseEntity<?> qris(HttpServletRequest request) {
        return notice(request, "52");
    }

    @PostMapping("/v1.0/debit/notify")
    ResponseEntity<?> ewallet(HttpServletRequest request) {
        return notice(request, "56");
    }

    private ResponseEntity<?> notice(HttpServletRequest request, String service) {
        try {
            // The raw bytes: a parsed and rewritten body has another signature.
            byte[] body = request.getInputStream().readNBytes(MAX_BODY + 1);
            if (body.length > MAX_BODY) {
                return send(Reply.reject(Reason.MALFORMED_BODY, service));
            }
            String query = request.getQueryString();
            String path = request.getRequestURI() + (query == null ? "" : "?" + query);
            Verified verified =
                    verifier.verify(request.getMethod(), path, headers(request), body);
            // The token is looked up after the signature.
            if (verified.accessToken() != null) {
                Instant ends = issued.get(verified.accessToken());
                if (ends == null || ends.isBefore(Instant.now())) {
                    return send(Reply.reject(Reason.INVALID_TOKEN, service));
                }
            }
            return send(settle(service, json.readValue(verified.body(), Map.class)));
        } catch (RejectedException e) {
            return send(Reply.reject(e.reason(), service));
        } catch (JacksonException e) {
            return send(Reply.reject(Reason.MALFORMED_BODY, service));
        } catch (IOException | RuntimeException e) {
            // The kind of error only: a message can hold part of the request.
            log.error("callback {} failed: {}", service, e.getClass().getName());
            return send(Reply.reject(Reason.INTERNAL, service));
        }
    }

    /** Credits an order once, if the signed body says it was paid in full. */
    private Reply settle(String service, Map<?, ?> paid) {
        Orders.Order order =
                orders.find(
                        paid.get("originalPartnerReferenceNo"), paid.get("originalReferenceNo"));
        if (order == null) {
            return Reply.reject(Reason.NOT_FOUND, service);
        }
        if (!"00".equals(paid.get("latestTransactionStatus"))) {
            return Reply.ack(service);
        }
        if (!Map.of("value", order.amount, "currency", "IDR").equals(paid.get("amount"))) {
            return Reply.reject(Reason.INVALID_AMOUNT, service);
        }
        order.credit();
        // A repeat of a payment already credited is a success too.
        return Reply.ack(service);
    }

    private static Map<String, List<String>> headers(HttpServletRequest request) {
        Map<String, List<String>> headers = new LinkedHashMap<>();
        for (String name : Collections.list(request.getHeaderNames())) {
            headers.put(name, Collections.list(request.getHeaders(name)));
        }
        return headers;
    }

    private static ResponseEntity<byte[]> send(Reply reply) {
        return ResponseEntity.status(reply.status())
                .headers(headers -> reply.headers().forEach(headers::set))
                .body(reply.body());
    }
}
