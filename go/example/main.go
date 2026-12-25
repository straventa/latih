// A small app that receives the QRIS and e-wallet callbacks of Latih, with
// net/http and the latihsnap library.
//
// TEST CODE: the /latih routes make orders without a login, and the orders
// live in memory.
package main

import (
	"bytes"
	"context"
	"crypto/rand"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"log"
	"net"
	"net/http"
	"os"
	"path/filepath"
	"strconv"
	"strings"
	"sync"
	"time"

	latihsnap "github.com/straventa/latih/go"
)

const maxBody = 64 << 10

type order struct {
	Product   string
	Partner   string
	Reference string
	Amount    string
	Credits   int
}

type app struct {
	latih, clientID, clientSecret string
	hmac                          bool
	sign                          func(timestamp string) (string, error) // of our token requests
	callbacks                     *latihsnap.Verifier
	tokenRequests                 *latihsnap.TokenVerifier // the provider asking us for a token
	token                         *latihsnap.TokenCache    // our token at the provider

	mu     sync.Mutex
	orders map[string]*order    // by partner reference
	issued map[string]time.Time // tokens given to the provider, and when each ends
}

func env(name, fallback string) string {
	if value := os.Getenv(name); value != "" {
		return value
	}
	return fallback
}

func newApp() (*app, error) {
	dir := env("LATIH_DIR", ".latih")
	var failed error
	read := func(name string) string {
		text, err := os.ReadFile(filepath.Join(dir, name))
		failed = errors.Join(failed, err)
		return strings.TrimSpace(string(text))
	}
	a := &app{
		latih:        env("LATIH_URL", "http://127.0.0.1:8520"),
		clientID:     read("client_id"),
		clientSecret: read("client_secret"),
		hmac:         os.Getenv("LATIH_SIGNING") == "hmac",
		orders:       map[string]*order{},
		issued:       map[string]time.Time{},
	}
	privateKey, providerKey := read("app_private.pem"), read("provider_public.pem")
	if failed != nil {
		return nil, failed
	}
	key, err := latihsnap.ParsePrivateKey(privateKey)
	if err != nil {
		return nil, err
	}
	a.sign = func(timestamp string) (string, error) {
		return latihsnap.SignTokenRequest(key, a.clientID, timestamp)
	}
	// The developer chooses the mode. It is never read from the request.
	if a.hmac {
		a.callbacks, err = latihsnap.NewHMACVerifier(a.clientSecret, "")
	} else {
		a.callbacks, err = latihsnap.NewRSAVerifier(providerKey, "")
	}
	if err != nil {
		return nil, err
	}
	a.tokenRequests, err = latihsnap.NewTokenVerifier(a.clientID, providerKey, "")
	a.token = latihsnap.NewTokenCache(a.fetchToken)
	return a, err
}

// Calls to the provider.

type providerError struct{ code string }

func (e providerError) Error() string { return "the provider answered " + e.code }

var client = &http.Client{
	Timeout:       5 * time.Second,
	CheckRedirect: func(*http.Request, []*http.Request) error { return http.ErrUseLastResponse },
}

func (a *app) post(ctx context.Context, path string, body []byte, headers map[string]string, into any) error {
	r, err := http.NewRequestWithContext(ctx, http.MethodPost, a.latih+path, bytes.NewReader(body))
	if err != nil {
		return err
	}
	r.Header.Set("Content-Type", "application/json")
	for name, value := range headers {
		r.Header.Set(name, value)
	}
	response, err := client.Do(r)
	if err != nil {
		return err
	}
	defer response.Body.Close()
	text, err := io.ReadAll(io.LimitReader(response.Body, maxBody))
	if err != nil {
		return err
	}
	if response.StatusCode >= 300 {
		var refused struct{ ResponseCode string }
		_ = json.Unmarshal(text, &refused)
		return providerError{refused.ResponseCode}
	}
	return json.Unmarshal(text, into)
}

func (a *app) fetchToken(ctx context.Context) (latihsnap.Token, error) {
	timestamp := latihsnap.Timestamp(time.Now())
	signature, err := a.sign(timestamp)
	if err != nil {
		return latihsnap.Token{}, err
	}
	var reply struct{ AccessToken, ExpiresIn string }
	err = a.post(ctx, "/v1.0/access-token/b2b", []byte(`{"grantType":"client_credentials"}`), map[string]string{
		"X-TIMESTAMP": timestamp, "X-CLIENT-KEY": a.clientID, "X-SIGNATURE": signature,
	}, &reply)
	if err != nil {
		return latihsnap.Token{}, err
	}
	seconds, err := strconv.Atoi(reply.ExpiresIn)
	return latihsnap.Token{Value: reply.AccessToken, ExpiresIn: time.Duration(seconds) * time.Second}, err
}

// call makes a signed call. A token the provider no longer knows is replaced
// once.
func (a *app) call(ctx context.Context, path string, value, into any) error {
	body, err := json.Marshal(value)
	if err != nil {
		return err
	}
	for attempt := 1; ; attempt++ {
		token, err := a.token.Get(ctx)
		if err != nil {
			return err
		}
		t := latihsnap.Transaction{
			Method: http.MethodPost, Path: path, AccessToken: token, Body: body,
			Timestamp: latihsnap.Timestamp(time.Now()),
		}
		signature, err := latihsnap.SignTransactionHMAC(a.clientSecret, t)
		if err != nil {
			return err
		}
		err = a.post(ctx, path, body, map[string]string{
			"Authorization": "Bearer " + token, "X-TIMESTAMP": t.Timestamp, "X-SIGNATURE": signature,
			"X-PARTNER-ID": a.clientID, "X-EXTERNAL-ID": number(), "CHANNEL-ID": "95221",
		}, into)
		// 401, any service, case 01: invalid token. `latih check` forgets
		// tokens each time it starts.
		var refused providerError
		invalid := errors.As(err, &refused) && len(refused.code) == 7 &&
			strings.HasPrefix(refused.code, "401") && strings.HasSuffix(refused.code, "01")
		if !invalid || attempt > 1 {
			return err
		}
		a.token.Forget(token)
	}
}

// number is a new numeric ID of 19 digits.
func number() string {
	var random [3]byte
	_, _ = rand.Read(random[:]) // never fails
	return fmt.Sprintf("%d%06d", time.Now().UnixMilli(),
		(int(random[0])<<16|int(random[1])<<8|int(random[2]))%1_000_000)
}

// The test-only routes.

type about struct{ Product, PartnerReferenceNo string }

func (a *app) create(ctx context.Context, q about) (any, error) {
	path := map[string]string{
		"qris":    "/v1.0/qr/qr-mpm-generate",
		"ewallet": "/v1.0/debit/payment-host-to-host",
	}[q.Product]
	if path == "" {
		return nil, errors.New("this example has qris and ewallet only")
	}
	partner := "order-" + number()
	var reply struct{ ReferenceNo string }
	err := a.call(ctx, path, map[string]any{
		"partnerReferenceNo": partner,
		"amount":             map[string]string{"value": "10000.00", "currency": "IDR"},
		"merchantId":         "EXAMPLE",
	}, &reply)
	if err != nil {
		return nil, err
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	a.orders[partner] = &order{Product: q.Product, Partner: partner, Reference: reply.ReferenceNo, Amount: "10000.00"}
	return map[string]string{"partnerReferenceNo": partner, "referenceNo": reply.ReferenceNo, "amount": "10000.00"}, nil
}

// find gives a copy of an order.
func (a *app) find(partner string) (order, error) {
	a.mu.Lock()
	defer a.mu.Unlock()
	if o := a.orders[partner]; o != nil {
		return *o, nil
	}
	return order{}, errors.New("unknown order")
}

func (a *app) probe(_ context.Context, q about) (any, error) {
	o, err := a.find(q.PartnerReferenceNo)
	return map[string]int{"credits": o.Credits}, err
}

// reconcile asks the provider whether an order was paid.
func (a *app) reconcile(ctx context.Context, q about) (any, error) {
	o, err := a.find(q.PartnerReferenceNo)
	if err != nil {
		return nil, err
	}
	path, service := "/v1.0/qr/qr-mpm-query", "47"
	if o.Product == "ewallet" {
		path, service = "/v1.0/debit/status", "54"
	}
	var reply struct{ LatestTransactionStatus string }
	err = a.call(ctx, path, map[string]string{"originalReferenceNo": o.Reference, "serviceCode": service}, &reply)
	if err != nil {
		return nil, err
	}
	if reply.LatestTransactionStatus == "00" {
		a.mu.Lock()
		defer a.mu.Unlock()
		credit(a.orders[o.Partner])
	}
	return map[string]any{}, nil
}

// credit credits an order once. The caller holds the lock. A real app does
// this in one database transaction, with a unique key on the provider and
// originalReferenceNo.
func credit(o *order) {
	if o.Credits == 0 {
		o.Credits = 1
	}
}

func testRoute(run func(context.Context, about) (any, error)) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		var q about
		if err := json.NewDecoder(http.MaxBytesReader(w, r.Body, maxBody)).Decode(&q); err != nil {
			http.Error(w, "bad JSON", http.StatusBadRequest)
			return
		}
		answer, err := run(r.Context(), q)
		if err != nil {
			log.Printf("%s: %v", r.URL.Path, err)
			http.Error(w, "failed", http.StatusInternalServerError)
			return
		}
		w.Header().Set("Content-Type", "application/json")
		_ = json.NewEncoder(w).Encode(answer)
	}
}

// The callbacks.

// notify handles the callback of one service: "52" QRIS, "56" e-wallet.
func (a *app) notify(service string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		if err := a.settle(w, r); err != nil {
			log.Printf("%s refused: %v", r.URL.Path, err)
			latihsnap.Reject(service, err).Write(w)
			return
		}
		latihsnap.Ack(service, nil).Write(w)
	}
}

func (a *app) settle(w http.ResponseWriter, r *http.Request) error {
	// The raw bytes, never a parsed object.
	body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, maxBody))
	if err != nil {
		return latihsnap.MalformedBody
	}
	verified, err := a.callbacks.Verify(latihsnap.Callback{
		Method: r.Method, Path: r.RequestURI, Header: r.Header, Body: body,
	})
	if err != nil {
		return err
	}
	a.mu.Lock()
	defer a.mu.Unlock()
	// The token is looked up after the signature.
	if a.hmac && !time.Now().Before(a.issued[verified.AccessToken]) {
		return latihsnap.UnknownToken
	}
	var paid struct {
		OriginalReferenceNo        string
		OriginalPartnerReferenceNo string
		LatestTransactionStatus    string
		Amount                     struct{ Value, Currency string }
	}
	// The bytes that were signed, not the ones received.
	if json.Unmarshal(verified.Body, &paid) != nil {
		return latihsnap.MalformedBody
	}
	o := a.orders[paid.OriginalPartnerReferenceNo]
	if o == nil || o.Reference != paid.OriginalReferenceNo {
		return latihsnap.OrderNotFound
	}
	if paid.LatestTransactionStatus != "00" {
		return nil
	}
	if paid.Amount.Currency != "IDR" || paid.Amount.Value != o.Amount {
		return latihsnap.WrongAmount
	}
	// A repeat is a success that credits nothing.
	credit(o)
	return nil
}

// giveToken answers the provider's request for a token, needed for HMAC
// callbacks only.
func (a *app) giveToken(w http.ResponseWriter, r *http.Request) {
	if _, err := a.tokenRequests.Verify(r.Header, time.Now()); err != nil {
		latihsnap.Reject("73", err).Write(w)
		return
	}
	token := rand.Text()
	a.mu.Lock()
	a.issued[token] = time.Now().Add(15 * time.Minute)
	a.mu.Unlock()
	latihsnap.Ack("73", map[string]any{"accessToken": token, "tokenType": "Bearer", "expiresIn": "900"}).Write(w)
}

func (a *app) routes() http.Handler {
	mux := http.NewServeMux()
	mux.HandleFunc("POST /latih/create", testRoute(a.create))
	mux.HandleFunc("POST /latih/probe", testRoute(a.probe))
	mux.HandleFunc("POST /latih/reconcile", testRoute(a.reconcile))
	mux.HandleFunc("POST /v1.0/access-token/b2b", a.giveToken)
	mux.HandleFunc("POST /v1.0/qr/qr-mpm-notify", a.notify("52"))
	mux.HandleFunc("POST /v1.0/debit/notify", a.notify("56"))
	return mux
}

func main() {
	a, err := newApp()
	if err != nil {
		log.Fatal(err)
	}
	listener, err := net.Listen("tcp", "127.0.0.1:"+env("PORT", "3000"))
	if err != nil {
		log.Fatal(err)
	}
	log.Printf("listening on %s", listener.Addr())
	server := &http.Server{Handler: a.routes(), ReadTimeout: 10 * time.Second, WriteTimeout: 20 * time.Second}
	log.Fatal(server.Serve(listener))
}
