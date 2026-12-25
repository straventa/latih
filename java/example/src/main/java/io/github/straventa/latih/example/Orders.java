package io.github.straventa.latih.example;

import java.util.Map;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.atomic.AtomicInteger;
import org.springframework.stereotype.Component;

/** A real app keeps these in its database. */
@Component
class Orders {
    static final class Order {
        final String product;
        final String reference;
        final String amount;
        /** Times credited. More than one would be a bug. */
        final AtomicInteger credits = new AtomicInteger();

        Order(String product, String reference, String amount) {
            this.product = product;
            this.reference = reference;
            this.amount = amount;
        }

        /**
         * Credits once. In a database this is one transaction, with a unique key on provider and
         * originalReferenceNo.
         */
        void credit() {
            credits.compareAndSet(0, 1);
        }
    }

    private final Map<String, Order> byPartnerReference = new ConcurrentHashMap<>();

    void add(String partnerReference, Order order) {
        byPartnerReference.put(partnerReference, order);
    }

    /** The order with both references, or null. */
    Order find(Object partnerReference, Object reference) {
        if (!(partnerReference instanceof String)) {
            return null;
        }
        Order order = byPartnerReference.get(partnerReference);
        return order != null && order.reference.equals(reference) ? order : null;
    }
}
