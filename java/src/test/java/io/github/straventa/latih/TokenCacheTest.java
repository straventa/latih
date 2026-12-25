package io.github.straventa.latih;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.io.IOException;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.concurrent.Callable;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;
import java.util.concurrent.Future;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicBoolean;
import java.util.concurrent.atomic.AtomicInteger;
import java.util.concurrent.atomic.AtomicLong;
import org.junit.jupiter.api.Test;

class TokenCacheTest {
    private static final int CALLERS = 32;

    private final AtomicInteger requests = new AtomicInteger();
    private final AtomicLong nanos = new AtomicLong(Long.MAX_VALUE - 1000);

    private Token next() {
        return new Token("t" + requests.incrementAndGet(), Duration.ofSeconds(900));
    }

    private void advance(long seconds) {
        nanos.addAndGet(Duration.ofSeconds(seconds).toNanos());
    }

    /** Starts every caller while the first request is still open. */
    private static List<Future<String>> together(
            TokenCache cache, CountDownLatch release, ExecutorService pool) throws Exception {
        List<Thread> threads = new ArrayList<>();
        List<Future<String>> results = new ArrayList<>();
        for (int i = 0; i < CALLERS; i++) {
            results.add(
                    pool.submit(
                            () -> {
                                synchronized (threads) {
                                    threads.add(Thread.currentThread());
                                }
                                return cache.get();
                            }));
        }
        // Until all of them are parked, on the request or on the result.
        while (true) {
            synchronized (threads) {
                if (threads.size() == CALLERS
                        && threads.stream()
                                .allMatch(
                                        t ->
                                                t.getState() == Thread.State.WAITING
                                                        || t.getState()
                                                                == Thread.State.TIMED_WAITING)) {
                    break;
                }
            }
            Thread.sleep(1);
        }
        release.countDown();
        return results;
    }

    @Test
    void oneRequestForManyCallers() throws Exception {
        CountDownLatch release = new CountDownLatch(1);
        TokenCache cache =
                new TokenCache(
                        () -> {
                            release.await(30, TimeUnit.SECONDS);
                            return next();
                        },
                        nanos::get);
        ExecutorService pool = Executors.newFixedThreadPool(CALLERS);
        try {
            for (Future<String> result : together(cache, release, pool)) {
                assertEquals("t1", result.get(10, TimeUnit.SECONDS));
            }
        } finally {
            pool.shutdownNow();
        }
        assertEquals(1, requests.get());
    }

    @Test
    void aFailureReachesEveryWaiterAndTheNextCallTriesAgain() throws Exception {
        CountDownLatch release = new CountDownLatch(1);
        Callable<Token> fetch =
                () -> {
                    release.await(30, TimeUnit.SECONDS);
                    if (requests.get() == 0) {
                        requests.incrementAndGet();
                        throw new IOException("no answer");
                    }
                    return next();
                };
        TokenCache cache = new TokenCache(fetch, nanos::get);
        ExecutorService pool = Executors.newFixedThreadPool(CALLERS);
        try {
            for (Future<String> result : together(cache, release, pool)) {
                ExecutionException e =
                        assertThrows(
                                ExecutionException.class,
                                () -> result.get(10, TimeUnit.SECONDS));
                assertEquals(IOException.class, e.getCause().getClass());
            }
        } finally {
            pool.shutdownNow();
        }
        assertEquals(1, requests.get());
        assertEquals("t2", cache.get());
    }

    @Test
    void refreshesAMinuteEarly() throws Exception {
        TokenCache cache = new TokenCache(this::next, nanos::get);
        assertEquals("t1", cache.get());
        advance(839);
        assertEquals("t1", cache.get());
        advance(1);
        assertEquals("t2", cache.get());
    }

    @Test
    void forgetsOnlyTheTokenNamed() throws Exception {
        TokenCache cache = new TokenCache(this::next, nanos::get);
        assertEquals("t1", cache.get());
        cache.forget("an older one");
        assertEquals("t1", cache.get());
        cache.forget("t1");
        assertEquals("t2", cache.get());
    }

    @Test
    void aFailedRenewalLeavesTheOldTokenUntilItEnds() throws Exception {
        AtomicBoolean down = new AtomicBoolean();
        TokenCache cache =
                new TokenCache(
                        () -> {
                            if (down.get()) {
                                throw new IOException("no answer");
                            }
                            return next();
                        },
                        nanos::get);
        assertEquals("t1", cache.get());
        down.set(true);
        advance(845);
        assertEquals("t1", cache.get());
        advance(54);
        assertEquals("t1", cache.get());
        advance(1);
        assertThrows(IOException.class, cache::get);
        down.set(false);
        assertEquals("t2", cache.get());
    }

    @Test
    void refusesABlankTokenOrNoLifetime() {
        Duration life = Duration.ofSeconds(900);
        for (Token bad :
                List.of(
                        new Token("", life),
                        new Token("  ", life),
                        new Token("t", Duration.ZERO),
                        new Token("t", life.negated()))) {
            assertThrows(IllegalStateException.class, new TokenCache(() -> bad)::get);
        }
    }
}
