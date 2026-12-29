package io.github.straventa.latih;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertThrows;
import static org.junit.jupiter.api.Assertions.assertTrue;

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
import java.util.concurrent.FutureTask;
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
    void aRenewalThatCannotStartIsTriedAgain() throws Exception {
        AtomicBoolean full = new AtomicBoolean(true);
        TokenCache cache =
                new TokenCache(
                        this::next,
                        nanos::get,
                        task -> {
                            if (full.get()) {
                                throw new OutOfMemoryError("unable to create native thread");
                            }
                            task.run();
                        });
        assertEquals("t1", cache.get());
        advance(850);
        assertEquals("t1", cache.get());
        full.set(false);
        assertEquals("t1", cache.get());
        assertEquals("t2", cache.get());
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
        // Due: the old one at once, and the new one once the renewal is done.
        assertEquals("t1", cache.get());
        awaitToken(cache, "t2");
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

    private static void awaitToken(TokenCache cache, String wanted) throws Exception {
        long end = System.nanoTime() + TimeUnit.SECONDS.toNanos(10);
        while (!cache.get().equals(wanted)) {
            assertTrue(System.nanoTime() < end, "no " + wanted);
            Thread.sleep(1);
        }
    }

    @Test
    void anUnexpiredTokenIsGivenAtOnceWhileOneRenewalRuns() throws Exception {
        CountDownLatch release = new CountDownLatch(1);
        TokenCache cache =
                new TokenCache(
                        () -> {
                            if (requests.get() > 0) {
                                release.await(30, TimeUnit.SECONDS);
                            }
                            return next();
                        },
                        nanos::get);
        assertEquals("t1", cache.get());
        advance(850);
        ExecutorService pool = Executors.newSingleThreadExecutor();
        try {
            Future<?> calls =
                    pool.submit(
                            () -> {
                                for (int i = 0; i < 100; i++) {
                                    assertEquals("t1", cache.get());
                                }
                                return null;
                            });
            calls.get(5, TimeUnit.SECONDS);
        } finally {
            pool.shutdownNow();
        }
        release.countDown();
        awaitToken(cache, "t2");
        assertEquals(2, requests.get());
    }

    @Test
    void anInterruptOfTheFetchingThreadIsNotGivenToWaiters() throws Exception {
        // The interrupt can show as its own exception, or as another one with the flag set.
        for (boolean flagOnly : new boolean[] {false, true}) {
            AtomicInteger calls = new AtomicInteger();
            CountDownLatch fetching = new CountDownLatch(1);
            TokenCache cache =
                    new TokenCache(
                            () -> {
                                if (calls.incrementAndGet() > 1) {
                                    return next();
                                }
                                fetching.countDown();
                                try {
                                    new CountDownLatch(1).await(30, TimeUnit.SECONDS);
                                } catch (InterruptedException e) {
                                    if (!flagOnly) {
                                        throw e;
                                    }
                                    Thread.currentThread().interrupt();
                                }
                                throw new IOException("cut off");
                            },
                            nanos::get);
            Class<?> wanted = flagOnly ? IOException.class : InterruptedException.class;
            FutureTask<String> first = new FutureTask<>(cache::get);
            FutureTask<String> second = new FutureTask<>(cache::get);
            Thread fetcher = new Thread(first);
            Thread waiter = new Thread(second);
            fetcher.start();
            assertTrue(fetching.await(10, TimeUnit.SECONDS));
            waiter.start();
            while (waiter.getState() != Thread.State.WAITING) {
                Thread.sleep(1);
            }
            fetcher.interrupt();
            ExecutionException e =
                    assertThrows(ExecutionException.class, () -> first.get(10, TimeUnit.SECONDS));
            assertEquals(wanted, e.getCause().getClass());
            assertTrue(second.get(10, TimeUnit.SECONDS).startsWith("t"));
            assertEquals(2, calls.get());
        }
    }

    @Test
    void aShortLifeIsRenewedHalfWay() throws Exception {
        TokenCache cache =
                new TokenCache(
                        () -> new Token("t" + requests.incrementAndGet(), Duration.ofSeconds(20)),
                        nanos::get,
                        Runnable::run);
        assertEquals("t1", cache.get());
        advance(9);
        assertEquals("t1", cache.get());
        assertEquals(1, requests.get());
        advance(1);
        assertEquals("t1", cache.get());
        assertEquals("t2", cache.get());
        assertEquals(2, requests.get());
    }

    @Test
    void aLifetimeTooLongToCountIsAFailedFetch() throws Exception {
        // A clock below zero, as System.nanoTime may be.
        AtomicLong clock = new AtomicLong(-1000);
        TokenCache cache =
                new TokenCache(
                        () ->
                                requests.incrementAndGet() == 1
                                        ? new Token("endless", Duration.ofSeconds(Long.MAX_VALUE))
                                        : new Token("t", Duration.ofSeconds(900)),
                        clock::get);
        assertThrows(ArithmeticException.class, cache::get);
        // Nothing of the failed answer is kept.
        assertEquals("t", cache.get());
    }

    @Test
    void aFetchThatGivesNothingFailsAndAnEmptyCacheForgetsNothing() {
        TokenCache cache = new TokenCache(() -> null);
        cache.forget("x");
        assertThrows(NullPointerException.class, cache::get);
    }

    @Test
    void aRenewalRunsOnAThreadThatDoesNotKeepTheAppAlive() throws Exception {
        AtomicBoolean daemon = new AtomicBoolean();
        TokenCache cache =
                new TokenCache(
                        () -> {
                            daemon.set(Thread.currentThread().isDaemon());
                            return next();
                        },
                        nanos::get);
        // The first request runs on the caller's own thread.
        assertEquals("t1", cache.get());
        assertFalse(daemon.get());
        advance(850);
        cache.get();
        awaitToken(cache, "t2");
        assertTrue(daemon.get());
    }

    @Test
    void aPrintedTokenHidesItsValue() {
        assertEquals("Token[lifetime=PT15M]", new Token("secret", Duration.ofMinutes(15)).toString());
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
