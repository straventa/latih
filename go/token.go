package latihsnap

import (
	"context"
	"errors"
	"strings"
	"sync"
	"time"
)

// Token is an access token as the provider gave it.
type Token struct {
	Value     string
	ExpiresIn time.Duration
}

// String hides the value.
func (t Token) String() string { return "Token{expires in " + t.ExpiresIn.String() + "}" }

// GoString is String.
func (t Token) GoString() string { return t.String() }

const (
	refreshBefore = time.Minute
	fetchTimeout  = 30 * time.Second
)

// TokenCache keeps one access token. It asks for a new one a minute before the
// end (half way, for a token that lives under two minutes), and makes one
// request however many callers wait. It is safe for concurrent use.
type TokenCache struct {
	fetch func(context.Context) (Token, error)

	mu             sync.Mutex
	value          string
	renew, expires time.Time
	running        *flight
}

// flight is one request for a token and its result.
type flight struct {
	done  chan struct{}
	value string
	err   error
}

// NewTokenCache takes the function that asks the provider for a token. Its
// context ends after 30 seconds; pass it on to your HTTP request.
func NewTokenCache(fetch func(context.Context) (Token, error)) *TokenCache {
	return &TokenCache{fetch: fetch}
}

// String hides the token.
func (c *TokenCache) String() string { return "TokenCache{}" }

// GoString is String.
func (c *TokenCache) GoString() string { return c.String() }

// Get gives a token that has not ended. While the old token lasts it is given
// at once, also when a renewal is due: the renewal runs on its own, and if it
// fails the next Get tries again. Only a caller with no token waits. ctx ends
// only this caller's wait, not the request that others share.
func (c *TokenCache) Get(ctx context.Context) (string, error) {
	c.mu.Lock()
	now := time.Now()
	value := ""
	if c.value != "" && now.Before(c.expires) {
		value = c.value
	}
	f := c.running
	if f == nil && (value == "" || !now.Before(c.renew)) {
		f = &flight{done: make(chan struct{})}
		c.running = f
		go c.run(context.WithoutCancel(ctx), f)
	}
	c.mu.Unlock()
	if value != "" {
		return value, nil
	}
	select {
	case <-f.done:
		return f.value, f.err
	case <-ctx.Done():
		return "", ctx.Err()
	}
}

// Forget drops a token the provider no longer accepts (401, case 01), so that
// the next Get asks again. A newer token is kept.
func (c *TokenCache) Forget(token string) {
	c.mu.Lock()
	defer c.mu.Unlock()
	if c.value == token {
		c.value = ""
	}
}

func (c *TokenCache) run(ctx context.Context, f *flight) {
	ctx, cancel := context.WithTimeout(ctx, fetchTimeout)
	defer cancel()
	started := time.Now()
	token, err := c.safeFetch(ctx)
	if err == nil && (strings.TrimSpace(token.Value) == "" || token.ExpiresIn <= 0) {
		err = errors.New("latihsnap: the token function gave no token or no lifetime")
	}

	c.mu.Lock()
	defer c.mu.Unlock()
	defer close(f.done)
	c.running = nil
	// Only callers without a token wait, so a failure has no old one to give.
	if err != nil {
		f.err = err
		return
	}
	c.value = token.Value
	c.expires = started.Add(token.ExpiresIn)
	c.renew = c.expires.Add(-min(refreshBefore, token.ExpiresIn/2))
	f.value = token.Value
}

// safeFetch turns a panic into an error: it would otherwise end the program.
// The panic value is left out, as it may hold a secret.
func (c *TokenCache) safeFetch(ctx context.Context) (token Token, err error) {
	defer func() {
		if recover() != nil {
			err = errors.New("latihsnap: the token function panicked")
		}
	}()
	return c.fetch(ctx)
}
