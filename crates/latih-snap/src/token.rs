//! One access token, shared by blocking and async callers.
//!
//! The fetch runs on a thread of its own, so that no caller owns it. A caller
//! that must wait holds a future, which a waker completes.

use std::error::Error;
use std::fmt;
use std::future::{poll_fn, Future};
use std::pin::pin;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

/// An access token as the provider gave it. `Debug` hides the value.
#[derive(Clone)]
pub struct Token {
    /// The token itself.
    pub value: String,
    /// From when it was asked for.
    pub lifetime: Duration,
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token")
            .field("lifetime", &self.lifetime)
            .finish_non_exhaustive()
    }
}

/// Why there is no token. Every caller that waited gets the same one.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum TokenError {
    /// Your function's own error, also given by `source()`. Keep secrets out of
    /// it.
    Fetch(Arc<dyn Error + Send + Sync>),
    /// A blank token, or a lifetime of zero.
    NoToken,
    /// Your function panicked.
    Panicked,
    /// No answer in 30 seconds.
    TimedOut,
    /// The system could not start a thread.
    NoThread,
}

impl fmt::Display for TokenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TokenError::Fetch(_) => "the access token request failed",
            TokenError::NoToken => "the provider gave no usable access token",
            TokenError::Panicked => "the access token request panicked",
            TokenError::TimedOut => "the access token request took too long",
            TokenError::NoThread => "no thread for the access token request",
        })
    }
}

impl Error for TokenError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            TokenError::Fetch(error) => Some(&**error),
            _ => None,
        }
    }
}

type Fetch = dyn Fn() -> Result<Token, Box<dyn Error + Send + Sync>> + Send + Sync;

/// Keeps one access token for this process. Clones share it. Renews a minute
/// early (half way, for a life under two minutes) with one request however many
/// callers there are. While the old token lasts it is given at once, also during
/// a renewal and after a failed one; the next call then tries again.
#[derive(Clone)]
pub struct TokenCache {
    inner: Arc<Inner>,
}

struct Inner {
    fetch: Box<Fetch>,
    /// How long a fetch is waited for.
    limit: Duration,
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    token: Option<Kept>,
    running: Option<Arc<Flight>>,
}

struct Kept {
    value: String,
    asked: Instant,
    lifetime: Duration,
}

/// One request for a token, which any number of callers wait for.
#[derive(Default)]
struct Flight(Mutex<Progress>);

#[derive(Default)]
struct Progress {
    result: Option<Result<String, TokenError>>,
    wakers: Vec<Waker>,
}

enum Step {
    Have(String),
    Wait(Arc<Flight>),
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl TokenCache {
    /// `fetch` asks the provider. It runs on a thread of its own, so it may
    /// block. Give the request a time limit, such as 5 seconds: a fetch that
    /// never ends keeps its thread.
    pub fn new(
        fetch: impl Fn() -> Result<Token, Box<dyn Error + Send + Sync>> + Send + Sync + 'static,
    ) -> Self {
        TokenCache {
            inner: Arc::new(Inner {
                fetch: Box::new(fetch),
                limit: Duration::from_secs(30),
                state: Mutex::default(),
            }),
        }
    }

    /// For async code, on any runtime. Dropping the future ends only this wait.
    pub async fn get(&self) -> Result<String, TokenError> {
        match self.begin(Instant::now()) {
            Step::Have(value) => Ok(value),
            Step::Wait(flight) => poll_fn(|cx| flight.poll(cx)).await,
        }
    }

    /// For code without async. Do not call it in an async function: it blocks.
    pub fn get_blocking(&self) -> Result<String, TokenError> {
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut context = Context::from_waker(&waker);
        let mut get = pin!(self.get());
        loop {
            if let Poll::Ready(result) = get.as_mut().poll(&mut context) {
                return result;
            }
            thread::park();
        }
    }

    /// Drops a token the provider refused (401, case 01). A newer one is kept.
    pub fn forget(&self, token: &str) {
        let mut state = lock(&self.inner.state);
        if state.token.as_ref().is_some_and(|kept| kept.value == token) {
            state.token = None;
        }
    }

    /// The token to give at `now`, or the request to wait for. Starts a request
    /// if one is due and none is running.
    fn begin(&self, now: Instant) -> Step {
        let (old, flight, start) = {
            let mut state = lock(&self.inner.state);
            let mut old = None;
            if let Some(kept) = &state.token {
                let age = now.saturating_duration_since(kept.asked);
                let early = Duration::from_secs(60).min(kept.lifetime / 2);
                if age < kept.lifetime - early {
                    return Step::Have(kept.value.clone());
                }
                if age < kept.lifetime {
                    old = Some(kept.value.clone());
                }
            }
            match &state.running {
                Some(flight) => (old, flight.clone(), false),
                None => {
                    let flight = Arc::new(Flight::default());
                    state.running = Some(flight.clone());
                    (old, flight, true)
                }
            }
        };
        if start {
            let (inner, started) = (self.inner.clone(), flight.clone());
            let spawned = thread::Builder::new().spawn(move || {
                let answer = Inner::ask(&inner);
                inner.finish(&started, now, answer);
            });
            if spawned.is_err() {
                self.inner.finish(&flight, now, Err(TokenError::NoThread));
            }
        }
        match old {
            Some(value) => Step::Have(value),
            None => Step::Wait(flight),
        }
    }
}

impl Inner {
    /// Runs `fetch` on a second thread, so that the wait for it can end.
    fn ask(inner: &Arc<Inner>) -> Result<Token, TokenError> {
        let (send, receive) = mpsc::channel();
        let fetcher = inner.clone();
        thread::Builder::new()
            // Nobody listens to an answer that comes too late.
            .spawn(move || send.send((fetcher.fetch)()))
            .map_err(|_| TokenError::NoThread)?;
        match receive.recv_timeout(inner.limit) {
            Ok(Ok(token)) if token.value.trim().is_empty() || token.lifetime.is_zero() => {
                Err(TokenError::NoToken)
            }
            Ok(Ok(token)) => Ok(token),
            Ok(Err(error)) => Err(TokenError::Fetch(error.into())),
            Err(RecvTimeoutError::Timeout) => Err(TokenError::TimedOut),
            // The sender went without sending: `fetch` panicked.
            Err(RecvTimeoutError::Disconnected) => Err(TokenError::Panicked),
        }
    }

    /// Keeps the token and wakes the callers. No two locks are held at once.
    fn finish(&self, flight: &Flight, asked: Instant, answer: Result<Token, TokenError>) {
        let result = {
            let mut state = lock(&self.state);
            state.running = None;
            answer.map(|token| {
                state.token = Some(Kept {
                    value: token.value.clone(),
                    asked,
                    lifetime: token.lifetime,
                });
                token.value
            })
        };
        let wakers = {
            let mut progress = lock(&flight.0);
            progress.result = Some(result);
            std::mem::take(&mut progress.wakers)
        };
        wakers.into_iter().for_each(Waker::wake);
    }
}

impl Flight {
    fn poll(&self, cx: &mut Context<'_>) -> Poll<Result<String, TokenError>> {
        let mut progress = lock(&self.0);
        if let Some(result) = &progress.result {
            return Poll::Ready(result.clone());
        }
        if !progress.wakers.iter().any(|w| w.will_wake(cx.waker())) {
            progress.wakers.push(cx.waker().clone());
        }
        Poll::Pending
    }
}

struct Unpark(Thread);

impl Wake for Unpark {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

impl fmt::Debug for TokenCache {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenCache")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{Receiver, Sender};

    type Answer = Result<Token, Box<dyn Error + Send + Sync>>;

    fn token(value: &str, seconds: u64) -> Answer {
        Ok(Token {
            value: value.into(),
            lifetime: Duration::from_secs(seconds),
        })
    }

    /// A cache whose fetch answers only when told to.
    struct Provider {
        cache: TokenCache,
        calls: Arc<AtomicUsize>,
        answers: Sender<Answer>,
    }

    impl Provider {
        fn new() -> Self {
            Provider::with_limit(Duration::from_secs(30))
        }

        fn with_limit(limit: Duration) -> Self {
            let calls = Arc::new(AtomicUsize::new(0));
            let (answers, next): (_, Receiver<Answer>) = mpsc::channel();
            let (seen, next) = (calls.clone(), Mutex::new(next));
            let mut cache = TokenCache::new(move || {
                seen.fetch_add(1, Ordering::SeqCst);
                let next = lock(&next).recv_timeout(Duration::from_secs(10));
                next.unwrap_or_else(|_| Err("the test gave no answer".into()))
            });
            Arc::get_mut(&mut cache.inner).unwrap().limit = limit;
            Provider {
                cache,
                calls,
                answers,
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(Ordering::SeqCst)
        }

        fn answer(&self, answer: Answer) {
            self.answers.send(answer).unwrap();
        }

        /// The result at `now`, answering the fetch that starts with `answer`.
        fn at(&self, now: Instant, answer: Answer) -> Result<String, TokenError> {
            self.answer(answer);
            let result = done(self.cache.begin(now));
            self.idle();
            result
        }

        /// Waits until no request is running.
        fn idle(&self) {
            for _ in 0..1000 {
                if lock(&self.cache.inner.state).running.is_none() {
                    return;
                }
                thread::sleep(Duration::from_millis(5));
            }
            panic!("the request did not end");
        }
    }

    /// Waits for a step, with a time limit.
    fn done(step: Step) -> Result<String, TokenError> {
        let flight = match step {
            Step::Have(value) => return Ok(value),
            Step::Wait(flight) => flight,
        };
        for _ in 0..1000 {
            if let Some(result) = &lock(&flight.0).result {
                return result.clone();
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("the request did not end");
    }

    /// The token given at once, without waiting.
    fn at_once(step: Step) -> String {
        match step {
            Step::Have(value) => value,
            Step::Wait(_) => panic!("the caller had to wait"),
        }
    }

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn many_threads_cause_one_fetch() {
        let provider = Provider::new();
        let callers: Vec<_> = (0..100)
            .map(|_| {
                let cache = provider.cache.clone();
                thread::spawn(move || cache.get_blocking().unwrap())
            })
            .collect();
        thread::sleep(Duration::from_millis(100));
        provider.answer(token("one", 900));
        for caller in callers {
            assert_eq!(caller.join().unwrap(), "one");
        }
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn many_tasks_cause_one_fetch() {
        let provider = Provider::new();
        let callers: Vec<_> = (0..100)
            .map(|_| {
                let cache = provider.cache.clone();
                tokio::spawn(async move { cache.get().await.unwrap() })
            })
            .collect();
        tokio::time::sleep(Duration::from_millis(100)).await;
        provider.answer(token("one", 900));
        for caller in callers {
            assert_eq!(caller.await.unwrap(), "one");
        }
        assert_eq!(provider.calls(), 1);
    }

    #[test]
    fn renews_a_minute_early() {
        let provider = Provider::new();
        let start = Instant::now();
        assert_eq!(provider.at(start, token("old", 900)).unwrap(), "old");
        assert_eq!(at_once(provider.cache.begin(after(start, 839))), "old");
        provider.idle();
        assert_eq!(provider.calls(), 1);
        assert_eq!(at_once(provider.cache.begin(after(start, 840))), "old");
        assert_eq!(at_once(provider.cache.begin(after(start, 840))), "old");
        provider.answer(token("new", 900));
        provider.idle();
        assert_eq!(provider.calls(), 2);
        assert_eq!(at_once(provider.cache.begin(after(start, 841))), "new");
    }

    #[test]
    fn a_short_life_is_renewed_half_way() {
        let provider = Provider::new();
        let start = Instant::now();
        provider.at(start, token("old", 60)).unwrap();
        at_once(provider.cache.begin(after(start, 29)));
        provider.idle();
        assert_eq!(provider.calls(), 1);
        provider.answer(token("new", 60));
        assert_eq!(at_once(provider.cache.begin(after(start, 30))), "old");
        provider.idle();
        assert_eq!(provider.calls(), 2);

        let provider = Provider::new();
        let tiny = Ok(Token {
            value: "tiny".into(),
            lifetime: Duration::from_nanos(1),
        });
        provider.at(start, tiny).unwrap();
        assert_eq!(
            provider.at(after(start, 1), token("new", 9)).unwrap(),
            "new"
        );
    }

    #[test]
    fn a_failed_renewal_keeps_the_old_token_until_it_ends() {
        let provider = Provider::new();
        let start = Instant::now();
        provider.at(start, token("old", 900)).unwrap();
        for second in [840, 899] {
            let given = provider.at(after(start, second), Err("down".into()));
            assert_eq!(given.unwrap(), "old");
        }
        assert_eq!(provider.calls(), 3);
        let error = provider.at(after(start, 900), Err("down".into()));
        assert!(matches!(error, Err(TokenError::Fetch(_))), "{error:?}");
        assert_eq!(
            provider.at(after(start, 901), token("new", 9)).unwrap(),
            "new"
        );
    }

    #[test]
    fn a_failure_reaches_every_waiter_and_is_not_kept() {
        let provider = Provider::new();
        let now = Instant::now();
        let waiting = [provider.cache.begin(now), provider.cache.begin(now)];
        provider.answer(Err("secret-detail".into()));
        for step in waiting {
            let error = done(step).unwrap_err();
            assert_eq!(error.to_string(), "the access token request failed");
            assert_eq!(error.source().unwrap().to_string(), "secret-detail");
        }
        assert_eq!(provider.calls(), 1);
        assert_eq!(provider.at(now, token("next", 9)).unwrap(), "next");
    }

    #[test]
    fn forget_drops_only_the_token_named() {
        let provider = Provider::new();
        let now = Instant::now();
        provider.at(now, token("one", 900)).unwrap();
        provider.cache.forget("unknown");
        assert_eq!(at_once(provider.cache.begin(now)), "one");
        provider.cache.forget("one");
        assert_eq!(provider.at(now, token("two", 900)).unwrap(), "two");
        provider.cache.forget("one");
        assert_eq!(at_once(provider.cache.begin(now)), "two");
        assert_eq!(provider.calls(), 2);
    }

    #[test]
    fn forget_during_a_renewal_waits_for_it() {
        let provider = Provider::new();
        let start = Instant::now();
        provider.at(start, token("old", 900)).unwrap();
        at_once(provider.cache.begin(after(start, 840)));
        provider.cache.forget("old");
        let step = provider.cache.begin(after(start, 840));
        assert!(matches!(step, Step::Wait(_)));
        provider.answer(token("new", 900));
        assert_eq!(done(step).unwrap(), "new");
        assert_eq!(provider.calls(), 2);
    }

    #[test]
    fn an_answer_without_a_usable_token_is_an_error() {
        let provider = Provider::new();
        let start = Instant::now();
        provider.at(start, token("old", 900)).unwrap();
        for (value, seconds) in [("", 900), ("  ", 900), ("new", 0)] {
            let given = provider.at(after(start, 840), token(value, seconds));
            assert_eq!(given.unwrap(), "old");
            assert_eq!(at_once(provider.cache.begin(start)), "old");
        }
        for (value, seconds) in [("", 900), ("  ", 900), ("new", 0)] {
            let error = provider.at(after(start, 900), token(value, seconds));
            assert!(matches!(error, Err(TokenError::NoToken)), "{error:?}");
        }
    }

    #[test]
    fn the_longest_life_is_never_due() {
        let provider = Provider::new();
        let start = Instant::now();
        let forever = Ok(Token {
            value: "forever".into(),
            lifetime: Duration::MAX,
        });
        provider.at(start, forever).unwrap();
        let later = after(start, 100 * 365 * 86_400);
        assert_eq!(at_once(provider.cache.begin(later)), "forever");
        provider.idle();
        assert_eq!(provider.calls(), 1);
    }

    #[test]
    fn a_panic_is_an_error_and_the_next_call_works() {
        let calls = AtomicUsize::new(0);
        let cache = TokenCache::new(move || {
            assert!(calls.fetch_add(1, Ordering::SeqCst) > 0, "secret-detail");
            token("next", 900)
        });
        let error = cache.get_blocking().unwrap_err();
        assert!(matches!(error, TokenError::Panicked), "{error:?}");
        assert!(!format!("{error} {error:?}").contains("secret-detail"));
        assert_eq!(cache.get_blocking().unwrap(), "next");
    }

    #[test]
    fn a_fetch_that_hangs_times_out_and_its_late_answer_is_dropped() {
        let provider = Provider::with_limit(Duration::from_millis(50));
        let now = Instant::now();
        let error = done(provider.cache.begin(now)).unwrap_err();
        assert!(matches!(error, TokenError::TimedOut), "{error:?}");
        // The first fetch is still running, and takes this one.
        provider.answer(token("late", 900));
        thread::sleep(Duration::from_millis(100));
        assert!(lock(&provider.cache.inner.state).token.is_none());
        assert_eq!(provider.at(now, token("next", 900)).unwrap(), "next");
        assert_eq!(provider.calls(), 2);
    }

    #[tokio::test]
    async fn dropping_the_first_caller_does_not_stop_the_fetch() {
        let provider = Provider::new();
        let wait = tokio::time::timeout(Duration::from_millis(50), provider.cache.get());
        assert!(wait.await.is_err());
        provider.answer(token("one", 900));
        assert_eq!(provider.cache.get().await.unwrap(), "one");
        assert_eq!(provider.calls(), 1);
    }

    #[test]
    fn the_latest_waker_is_woken() {
        struct Count(AtomicUsize);
        impl Wake for Count {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::SeqCst);
            }
        }
        let provider = Provider::new();
        let first = Arc::new(Count(AtomicUsize::new(0)));
        let second = Arc::new(Count(AtomicUsize::new(0)));
        let mut get = pin!(provider.cache.get());
        for count in [&first, &second] {
            let waker = Waker::from(count.clone());
            let poll = get.as_mut().poll(&mut Context::from_waker(&waker));
            assert!(poll.is_pending());
        }
        provider.answer(token("one", 900));
        provider.idle();
        thread::sleep(Duration::from_millis(50));
        assert_eq!(second.0.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_fetch_may_use_the_runtime_that_waits() {
        let runtime = tokio::runtime::Handle::current();
        let cache = TokenCache::new(move || {
            runtime.block_on(async {
                tokio::time::sleep(Duration::from_millis(10)).await;
                token("one", 900)
            })
        });
        let got = tokio::time::timeout(Duration::from_secs(10), cache.get()).await;
        assert_eq!(got.unwrap().unwrap(), "one");
    }

    #[test]
    fn can_cross_threads() {
        fn send_and_sync<T: Send + Sync>() {}
        fn send<T: Send>(_: T) {}
        send_and_sync::<TokenCache>();
        send(TokenCache::new(|| token("one", 900)).get());
    }
}
