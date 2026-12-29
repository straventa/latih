package io.github.straventa.latih;

import java.nio.charset.StandardCharsets;
import java.time.Instant;
import java.util.Map;

/**
 * An answer to send. The service code is the two digits of the callback you received, for example
 * 52 for a QRIS notification, 25 for a virtual account payment, 56 for an e-wallet notification.
 */
public final class Reply {
    private final int status;
    private final String timestamp = Snap.timestamp(Instant.now());
    private final String body;

    private Reply(int status, String serviceCode, String caseCode, String message, String more) {
        if (!serviceCode.matches("[0-9]{2}")) {
            throw new IllegalArgumentException("the service code is two digits");
        }
        this.status = status;
        this.body =
                "{\"responseCode\":\"" + status + serviceCode + caseCode
                        + "\",\"responseMessage\":\"" + message + "\"" + more + "}";
    }

    /** Success. An app that already credited the payment answers this too. */
    public static Reply ack(String serviceCode) {
        return new Reply(200, serviceCode, "00", "Successful", "");
    }

    /**
     * Success with one more member, such as {@code virtualAccountData} for services 24 and 25.
     * {@code json} is the value as JSON that you wrote; it is not checked.
     *
     * @throws IllegalArgumentException if the member is the response code or message
     */
    public static Reply ack(String serviceCode, String member, String json) {
        // A second one would replace the first for whoever reads the body.
        if (member.equals("responseCode") || member.equals("responseMessage")) {
            throw new IllegalArgumentException("the member is already in the body");
        }
        String more = ",\"" + member + "\":" + json;
        return new Reply(200, serviceCode, "00", "Successful", more);
    }

    public static Reply reject(Reason reason, String serviceCode) {
        String caseCode = reason.caseCode();
        String message = reason.message();
        // Virtual account services name the bill instead.
        if (reason == Reason.NOT_FOUND && (serviceCode.equals("24") || serviceCode.equals("25"))) {
            caseCode = "12";
            message = "invalid bill or virtual account";
        }
        return new Reply(reason.status(), serviceCode, caseCode, message, "");
    }

    public int status() {
        return status;
    }

    public Map<String, String> headers() {
        return Map.of("Content-Type", "application/json", "X-TIMESTAMP", timestamp);
    }

    public byte[] body() {
        return body.getBytes(StandardCharsets.UTF_8);
    }
}
