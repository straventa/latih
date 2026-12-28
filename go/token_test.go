package latihsnap

import (
	"context"
	"errors"
	"fmt"
	"sync"
	"sync/atomic"
	"testing"
	"testing/synctest"
	"time"
)

// counted gives "token-1", "token-2" and so on, each after a second.
func counted(calls *atomic.Int32, life time.Duration, fail *atomic.Bool) func(context.Context) (Token, error) {
	return func(context.Context) (Token, error) {
		n := calls.Add(1)
		time.Sleep(time.Second)
		if fail != nil && fail.Load() {
			return Token{}, errors.New("the provider is down")
		}
		return Token{Value: fmt.Sprintf("token-%d", n), ExpiresIn: life}, nil
	}
}

// many calls Get from 100 callers at once and checks that all get want.
func many(t *testing.T, c *TokenCache, want string) {
	t.Helper()
	var wait sync.WaitGroup
	for range 100 {
		wait.Go(func() {
			got, err := c.Get(t.Context())
			if got != want || (err != nil) != (want == "") {
				t.Errorf("got %q %v, want %q", got, err, want)
			}
		})
	}
	wait.Wait()
}

func TestTokenCacheAsksOnceAndRenewsEarly(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		var calls atomic.Int32
		c := NewTokenCache(counted(&calls, 15*time.Minute, nil))
		many(t, c, "token-1")
		// The lifetime counts from the request, which took a second.
		time.Sleep(14*time.Minute - 2*time.Second)
		many(t, c, "token-1")
		time.Sleep(time.Second)
		many(t, c, "token-1") // due: the old one at once, one renewal behind it
		time.Sleep(2 * time.Second)
		many(t, c, "token-2")
		if calls.Load() != 2 {
			t.Fatal(calls.Load())
		}
	})
}

func TestTokenCacheFailures(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		var calls atomic.Int32
		var fail atomic.Bool
		c := NewTokenCache(counted(&calls, 15*time.Minute, &fail))
		fail.Store(true)
		many(t, c, "")
		fail.Store(false) // a failure is not kept
		many(t, c, "token-2")

		// An early renewal that fails leaves the old token in use until it ends.
		time.Sleep(14 * time.Minute)
		fail.Store(true)
		many(t, c, "token-2")
		time.Sleep(time.Minute)
		many(t, c, "")
		if calls.Load() != 4 {
			t.Fatal(calls.Load())
		}
	})
}

func TestTokenCacheForget(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		var calls atomic.Int32
		c := NewTokenCache(counted(&calls, time.Minute, nil))
		many(t, c, "token-1")
		c.Forget("another")
		many(t, c, "token-1")
		c.Forget("token-1")
		many(t, c, "token-2")
		// A short lived token is renewed half way.
		time.Sleep(30 * time.Second)
		many(t, c, "token-2")
		time.Sleep(2 * time.Second)
		many(t, c, "token-3")
	})
}

func TestTokenCacheOneCallerLeaving(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		var calls atomic.Int32
		c := NewTokenCache(counted(&calls, time.Hour, nil))
		short, cancel := context.WithTimeout(t.Context(), time.Millisecond)
		defer cancel()
		if _, err := c.Get(short); !errors.Is(err, context.DeadlineExceeded) {
			t.Fatal(err)
		}
		many(t, c, "token-1") // the request went on
	})
}

func TestTokenCacheGivesTheOldTokenDuringARenewal(t *testing.T) {
	synctest.Test(t, func(t *testing.T) {
		var calls atomic.Int32
		c := NewTokenCache(func(ctx context.Context) (Token, error) {
			if calls.Add(1) == 1 {
				return Token{Value: "old", ExpiresIn: time.Hour}, nil
			}
			<-ctx.Done() // the provider hangs
			return Token{}, ctx.Err()
		})
		many(t, c, "old")
		time.Sleep(time.Hour - 50*time.Second)
		start := time.Now()
		gone, cancel := context.WithCancel(t.Context())
		cancel()
		for range 100 {
			if got, err := c.Get(gone); got != "old" || err != nil {
				t.Fatal(got, err)
			}
		}
		many(t, c, "old")
		if time.Since(start) != 0 {
			t.Fatal("waited", time.Since(start))
		}
		synctest.Wait()
		if calls.Load() != 2 {
			t.Fatal(calls.Load())
		}
		time.Sleep(fetchTimeout) // the renewal gives up
		many(t, c, "old")
		synctest.Wait()
		if calls.Load() != 3 {
			t.Fatal(calls.Load())
		}
		time.Sleep(fetchTimeout)
	})
}

func TestTokenCacheBadFunctions(t *testing.T) {
	for name, fetch := range map[string]func(context.Context) (Token, error){
		"panic":       func(context.Context) (Token, error) { panic("secret") },
		"no token":    func(context.Context) (Token, error) { return Token{ExpiresIn: time.Hour}, nil },
		"no lifetime": func(context.Context) (Token, error) { return Token{Value: "x"}, nil },
	} {
		if got, err := NewTokenCache(fetch).Get(t.Context()); err == nil || got != "" {
			t.Error(name, got, err)
		}
	}
}
