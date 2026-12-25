package io.github.straventa.latih.example;

import java.util.Map;
import java.util.UUID;
import org.springframework.http.ResponseEntity;
import org.springframework.web.bind.annotation.PostMapping;
import org.springframework.web.bind.annotation.RequestBody;
import org.springframework.web.bind.annotation.RestController;

/** TEST ONLY: these make orders without a login. Never put them in a production build. */
@RestController
class TestRoutes {
    private static final String AMOUNT = "10000.00";

    private final Orders orders;
    private final Provider provider;

    TestRoutes(Orders orders, Provider provider) {
        this.orders = orders;
        this.provider = provider;
    }

    @PostMapping("/latih/create")
    ResponseEntity<?> create(@RequestBody Map<String, String> request) throws Exception {
        String product = String.valueOf(request.get("product"));
        String path;
        switch (product) {
            case "qris" -> path = "/v1.0/qr/qr-mpm-generate";
            case "ewallet" -> path = "/v1.0/debit/payment-host-to-host";
            default -> {
                return ResponseEntity.badRequest().body(Map.of("error", "unknown product"));
            }
        }
        String partner = "order-" + UUID.randomUUID();
        Map<?, ?> reply =
                provider.call(
                        path,
                        Map.of(
                                "partnerReferenceNo", partner,
                                "amount", Map.of("value", AMOUNT, "currency", "IDR"),
                                "merchantId", "EXAMPLE"));
        String reference = (String) reply.get("referenceNo");
        orders.add(partner, new Orders.Order(product, reference, AMOUNT));
        return ResponseEntity.ok(
                Map.of(
                        "partnerReferenceNo", partner,
                        "referenceNo", reference,
                        "amount", AMOUNT));
    }

    @PostMapping("/latih/probe")
    ResponseEntity<?> probe(@RequestBody Map<String, String> request) {
        Orders.Order order = find(request);
        return order == null
                ? ResponseEntity.notFound().build()
                : ResponseEntity.ok(Map.of("credits", order.credits.get()));
    }

    /** For a callback that never came: ask the provider. */
    @PostMapping("/latih/reconcile")
    ResponseEntity<?> reconcile(@RequestBody Map<String, String> request) throws Exception {
        Orders.Order order = find(request);
        if (order == null) {
            return ResponseEntity.notFound().build();
        }
        if (order.credits.get() == 0) {
            boolean qris = order.product.equals("qris");
            Map<?, ?> reply =
                    provider.call(
                            qris ? "/v1.0/qr/qr-mpm-query" : "/v1.0/debit/status",
                            Map.of(
                                    "originalReferenceNo", order.reference,
                                    "serviceCode", qris ? "47" : "54"));
            if ("00".equals(reply.get("latestTransactionStatus"))) {
                order.credit();
            }
        }
        return ResponseEntity.ok(Map.of());
    }

    private Orders.Order find(Map<String, String> request) {
        return orders.find(request.get("partnerReferenceNo"), request.get("referenceNo"));
    }
}
