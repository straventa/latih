package io.github.straventa.latih;

import java.time.Duration;
import java.util.Objects;
import java.util.concurrent.Callable;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.function.LongSupplier;

/**
 * Keeps one access token and replaces it shortly before it ends. Callers that arrive while it is
 * being fetched wait for that one request. Safe to share between threads.
 */
public final class TokenCache {
    /** How long before the end a token is replaced; at most half its lifetime. */
    private static final Duration EARLY = Duration.ofMinutes(1);

    private final Callable<Token> fetch;
    private final LongSupplier nanos;
    private Token token;
    private long refreshAt;
    private CompletableFuture<String> pending;

    /**
     * @param fetch your request to the provider. Give it a time limit: every caller waits for it.
     */
    public TokenCache(Callable<Token> fetch) {
        this(fetch, System::nanoTime);
    }

    TokenCache(Callable<Token> fetch, LongSupplier nanos) {
        this.fetch = fetch;
        this.nanos = nanos;
    }

    /**
     * The token to send. If the fetch fails, everyone waiting for it gets its exception and the
     * next call tries again.
     */
    public String get() throws Exception {
        CompletableFuture<String> result;
        boolean mine = false;
        synchronized (this) {
            if (token != null && nanos.getAsLong() - refreshAt < 0) {
                return token.value();
            }
            if (pending == null) {
                pending = new CompletableFuture<>();
                mine = true;
            }
            result = pending;
        }
        if (mine) {
            fill(result);
        }
        try {
            return result.get();
        } catch (ExecutionException e) {
            if (e.getCause() instanceof Error) {
                throw (Error) e.getCause();
            }
            throw (Exception) e.getCause();
        }
    }

    /**
     * Drops this token, for when the provider no longer knows it (401, case 01). A newer token is
     * kept.
     */
    public synchronized void forget(String value) {
        if (token != null && token.value().equals(value)) {
            token = null;
        }
    }

    private void fill(CompletableFuture<String> result) {
        try {
            long asked = nanos.getAsLong();
            Token fresh = Objects.requireNonNull(fetch.call(), "the fetch gave no token");
            Duration early = fresh.lifetime().dividedBy(2);
            if (early.compareTo(EARLY) > 0) {
                early = EARLY;
            }
            synchronized (this) {
                token = fresh;
                refreshAt = asked + fresh.lifetime().minus(early).toNanos();
                pending = null;
            }
            result.complete(fresh.value());
        } catch (Throwable e) {
            synchronized (this) {
                pending = null;
            }
            result.completeExceptionally(e);
        }
    }
}
