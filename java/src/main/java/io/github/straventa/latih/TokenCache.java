package io.github.straventa.latih;

import java.time.Duration;
import java.util.Objects;
import java.util.concurrent.Callable;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Executor;
import java.util.function.LongSupplier;

/**
 * Keeps one access token and replaces it shortly before it ends. While the old token lasts it is
 * given at once, also when a renewal is due: one renewal runs on a daemon thread, and if it fails a
 * later call tries again. Callers that have no token wait for one request. Safe to share between
 * threads.
 */
public final class TokenCache {
    /** How long before the end a token is replaced; at most half its lifetime. */
    private static final Duration EARLY = Duration.ofMinutes(1);

    private final Callable<Token> fetch;
    private final LongSupplier nanos;
    private final Executor renewals;
    private Token token;
    private long refreshAt;
    private long expiresAt;
    private CompletableFuture<String> pending;

    /**
     * @param fetch your request to the provider. It may run on another thread. Give it a time limit:
     *     callers without a token wait for it, and no other renewal starts until it ends.
     */
    public TokenCache(Callable<Token> fetch) {
        this(fetch, System::nanoTime);
    }

    TokenCache(Callable<Token> fetch, LongSupplier nanos) {
        this(fetch, nanos, TokenCache::startThread);
    }

    TokenCache(Callable<Token> fetch, LongSupplier nanos, Executor renewals) {
        this.fetch = fetch;
        this.nanos = nanos;
        this.renewals = renewals;
    }

    private static void startThread(Runnable task) {
        Thread thread = new Thread(task, "latih-snap-token");
        thread.setDaemon(true);
        thread.start();
    }

    /**
     * The token to send. If there is no token that still lasts and the fetch fails, everyone waiting
     * for it gets its exception. The next call tries again. A blank token or a lifetime that is not
     * positive counts as a failed fetch. An interrupt of the thread that fetches is its own: the
     * other waiters ask again.
     */
    public String get() throws Exception {
        while (true) {
            CompletableFuture<String> result;
            String old = null;
            boolean mine = false;
            synchronized (this) {
                long now = nanos.getAsLong();
                if (token != null && now - expiresAt < 0) {
                    old = token.value();
                    if (now - refreshAt < 0) {
                        return old;
                    }
                }
                if (pending == null) {
                    pending = new CompletableFuture<>();
                    mine = true;
                }
                result = pending;
            }
            if (old != null) {
                if (mine) {
                    renew(result);
                }
                return old;
            }
            if (mine) {
                fill(result);
            }
            try {
                String value = result.get();
                // Null: the thread that fetched was interrupted.
                if (value != null) {
                    return value;
                }
            } catch (ExecutionException e) {
                if (e.getCause() instanceof Error) {
                    throw (Error) e.getCause();
                }
                throw (Exception) e.getCause();
            }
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

    private void renew(CompletableFuture<String> result) {
        try {
            renewals.execute(
                    () -> {
                        try {
                            fill(result);
                        } catch (Exception e) {
                            // The old token is still in use; a later call tries again.
                        }
                    });
        } catch (Throwable e) {
            // No thread could be started. The old token is still in use; waiters ask again.
            synchronized (this) {
                pending = null;
            }
            result.complete(null);
        }
    }

    /**
     * Fetches a token and completes {@code result}. Throws only when this thread was interrupted:
     * that is nobody else's failure.
     */
    private void fill(CompletableFuture<String> result) throws Exception {
        try {
            long asked = nanos.getAsLong();
            Token fresh = Objects.requireNonNull(fetch.call(), "the fetch gave no token");
            if (fresh.value().isBlank()
                    || fresh.lifetime().isZero()
                    || fresh.lifetime().isNegative()) {
                throw new IllegalStateException("the fetch gave a blank token or no lifetime");
            }
            Duration early = fresh.lifetime().dividedBy(2);
            if (early.compareTo(EARLY) > 0) {
                early = EARLY;
            }
            // Counted first: a lifetime too long for nanoseconds throws, and nothing is kept.
            long life = fresh.lifetime().toNanos();
            synchronized (this) {
                token = fresh;
                refreshAt = asked + life - early.toNanos();
                expiresAt = asked + life;
                pending = null;
            }
            result.complete(fresh.value());
        } catch (Throwable e) {
            synchronized (this) {
                pending = null;
            }
            boolean flagged = Thread.currentThread().isInterrupted();
            if (e instanceof Exception && (e instanceof InterruptedException || flagged)) {
                result.complete(null);
                throw (Exception) e;
            }
            result.completeExceptionally(e);
        }
    }
}
