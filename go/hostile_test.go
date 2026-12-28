package latihsnap

import (
	"context"
	"crypto/rand"
	"crypto/rsa"
	"crypto/x509"
	"encoding/json"
	"encoding/pem"
	"errors"
	"fmt"
	"net/http"
	"net/http/httptest"
	"strings"
	"testing"
	"time"
)

const (
	testSecret = "test-client-secret-0123456789"
	testPath   = "/v1.0/qr/qr-mpm-notify"
)

var testBody = []byte(`{"originalReferenceNo":"REF-1","note":"private words"}`)

func pemText(kind string, der []byte) string {
	return string(pem.EncodeToMemory(&pem.Block{Type: kind, Bytes: der}))
}

func keyPair(t testing.TB, bits int) (private, public string) {
	t.Helper()
	key, err := rsa.GenerateKey(rand.Reader, bits)
	if err != nil {
		t.Fatal(err)
	}
	privateDER, err := x509.MarshalPKCS8PrivateKey(key)
	if err != nil {
		t.Fatal(err)
	}
	publicDER, err := x509.MarshalPKIXPublicKey(&key.PublicKey)
	if err != nil {
		t.Fatal(err)
	}
	return pemText("PRIVATE KEY", privateDER), pemText("PUBLIC KEY", publicDER)
}

func TestShortAndWrongKeysAreRefused(t *testing.T) {
	short, shortPublic := keyPair(t, 1024)
	private, public := keyPair(t, 2048)
	if _, err := ParsePrivateKey(short); err != ErrShortKey {
		t.Error(err)
	}
	if _, err := NewRSAVerifier(shortPublic, ""); err != ErrShortKey {
		t.Error(err)
	}
	if _, err := NewRSAVerifier(public, shortPublic); err != ErrShortKey {
		t.Error("next key:", err)
	}
	if _, err := NewTokenVerifier("a", shortPublic, ""); err != ErrShortKey {
		t.Error(err)
	}
	if _, err := NewRSAVerifier(private, ""); err != ErrPublicKey {
		t.Error(err)
	}
	if _, err := ParsePrivateKey(public); err != ErrPrivateKey {
		t.Error(err)
	}
	for _, text := range []string{"", "nonsense", pemText("PUBLIC KEY", []byte{1, 2})} {
		if _, err := NewRSAVerifier(text, ""); err != ErrPublicKey {
			t.Errorf("%q: %v", text, err)
		}
	}
	if _, err := NewHMACVerifier(public, ""); err != ErrSecretIsKey {
		t.Error(err)
	}
	if _, err := NewHMACVerifier(testSecret, " "); err != ErrBlankSecret {
		t.Error(err)
	}
	if _, err := SignTransactionHMAC("", Transaction{AccessToken: "t"}); err != ErrBlankSecret {
		t.Error(err)
	}
	if _, err := SignTokenRequest(nil, "a", "b"); err != ErrPrivateKey {
		t.Error(err)
	}
}

func TestSigningRefusesTheWrongForm(t *testing.T) {
	if _, err := SignTransactionHMAC(testSecret, Transaction{}); err != MissingToken {
		t.Error(err)
	}
	if _, err := SignTransactionRSA(nil, Transaction{AccessToken: "t"}); err == nil {
		t.Error("a token was accepted with RSA")
	}
	if _, err := SignTransactionHMAC(testSecret, Transaction{AccessToken: "t", Body: []byte(`{"`)}); err != MalformedBody {
		t.Error(err)
	}
}

func signedCallback(t testing.TB) (*Verifier, Callback) {
	t.Helper()
	v, err := NewHMACVerifier(testSecret, "")
	if err != nil {
		t.Fatal(err)
	}
	c, err := TestCallbackHMAC(testSecret, "access-token-1", testPath, testBody)
	if err != nil {
		t.Fatal(err)
	}
	return v, c
}

func TestHeadersIgnoreCaseAndRepeatsAreRefused(t *testing.T) {
	v, c := signedCallback(t)
	lower := http.Header{}
	for name, values := range c.Header {
		lower[strings.ToLower(name)] = values
	}
	c.Header = lower
	got, err := v.Verify(c)
	if err != nil || got.AccessToken != "access-token-1" || string(got.Body) != string(testBody) {
		t.Fatal(got, err)
	}
	for _, name := range []string{"x-signature", "x-timestamp", "authorization"} {
		for _, twice := range []func(http.Header){
			func(h http.Header) { h[name] = append(h[name], h[name][0]) },
			func(h http.Header) { h[strings.ToUpper(name)] = h[name] },
		} {
			again := c
			again.Header = c.Header.Clone()
			twice(again.Header)
			if _, err := v.Verify(again); err != RepeatedHeader {
				t.Errorf("%s: %v", name, err)
			}
		}
	}
}

func TestHostileCallbacks(t *testing.T) {
	v, good := signedCallback(t)
	with := func(name, value string) Callback {
		c := good
		c.Header = good.Header.Clone()
		c.Header.Set(name, value)
		return c
	}
	cases := map[string]struct {
		c    Callback
		want Reason
	}{
		"nothing":             {Callback{}, MissingSignature},
		"blank signature":     {with("X-SIGNATURE", "  "), MissingSignature},
		"huge signature":      {with("X-SIGNATURE", strings.Repeat("A", 1<<20)), BadSignature},
		"short signature":     {with("X-SIGNATURE", "AAAA"), BadSignature},
		"binary signature":    {with("X-SIGNATURE", "\x00\xff"), BadSignature},
		"bearer alone":        {with("Authorization", "Bearer"), MissingToken},
		"other scheme":        {with("Authorization", "Basic x"), MissingToken},
		"other token":         {with("Authorization", "Bearer x"), BadSignature},
		"other timestamp":     {with("X-TIMESTAMP", "2020-01-01T00:00:00Z"), BadSignature},
		"not a timestamp":     {with("X-TIMESTAMP", "yesterday"), MalformedTimestamp},
		"body ends in string": {Callback{Method: "POST", Path: testPath, Header: good.Header, Body: []byte(`{"a`)}, MalformedBody},
		"binary body":         {Callback{Method: "POST", Path: testPath, Header: good.Header, Body: []byte{0, 0xff}}, BadSignature},
		"empty body":          {Callback{Method: "POST", Path: testPath, Header: good.Header}, BadSignature},
		"other path":          {Callback{Method: "POST", Path: testPath + "?a=1", Header: good.Header, Body: testBody}, BadSignature},
		"other method":        {Callback{Method: "PUT", Path: testPath, Header: good.Header, Body: testBody}, BadSignature},
	}
	for name, c := range cases {
		if _, err := v.Verify(c.c); err != c.want {
			t.Errorf("%s: %v, want %v", name, err, c.want)
		}
	}
}

func TestTestCallbackRSAVerifies(t *testing.T) {
	private, public := keyPair(t, 2048)
	key, err := ParsePrivateKey(private)
	if err != nil {
		t.Fatal(err)
	}
	c, err := TestCallbackRSA(key, testPath, testBody)
	if err != nil {
		t.Fatal(err)
	}
	v, err := NewRSAVerifier(public, "")
	if err != nil {
		t.Fatal(err)
	}
	if got, err := v.Verify(c); err != nil || got.Key != CurrentKey || got.AccessToken != "" {
		t.Fatal(got, err)
	}
}

func TestTimestamps(t *testing.T) {
	at := time.Date(2026, 1, 15, 3, 0, 0, 0, time.UTC)
	if got := Timestamp(at); got != "2026-01-15T10:00:00+07:00" {
		t.Error(got)
	}
	for _, text := range []string{
		"2026-01-15T10:00:00+07:00", "2026-01-15T03:00:00Z", "2026-01-14T22:00:00-05:00",
		"2026-01-15T10:00:00.999999999999+07:00",
	} {
		if got, ok := parseTimestamp(text); !ok || got.Unix() != at.Unix() {
			t.Error(text, got, ok)
		}
	}
	for _, text := range []string{
		"", "2026-01-15", "2026-01-15T10:00:00", "2026-01-15 10:00:00+07:00",
		"2026-01-15t10:00:00+07:00", "2026-01-15T10:00:00+0700", "2026-01-15T10:00:00+07",
		"2026-01-15T10:00:00.+07:00", "2026-01-15T10:00:00,5+07:00", "2026-01-15T10:00:00+07:00 ",
		"2026-01-15T10:00:00+24:00", "2026-01-15T10:00:00+07:60", "2026-13-15T10:00:00Z",
		"2026-01-00T10:00:00Z", "2026-04-31T10:00:00Z", "2026-02-29T10:00:00Z",
		"2100-02-29T10:00:00Z", "2026-01-15T24:00:00Z", "2026-01-15T10:60:00Z",
		"2026-01-15T10:00:60Z", "2026-01-15T1:00:00Z",
	} {
		if _, ok := parseTimestamp(text); ok {
			t.Error("accepted", text)
		}
	}
}

func TestAnswers(t *testing.T) {
	cases := []struct {
		service string
		err     error
		status  int
		code    string
	}{
		{"52", BadSignature, 401, "4015200"},
		{"52", MissingSignature, 400, "4005202"},
		{"52", MalformedTimestamp, 400, "4005201"},
		{"56", RepeatedHeader, 400, "4005601"},
		{"52", UnknownToken, 401, "4015201"},
		{"56", OrderNotFound, 404, "4045601"},
		{"25", OrderNotFound, 404, "4042512"},
		{"24", OrderNotFound, 404, "4042412"},
		{"25", WrongAmount, 404, "4042513"},
		{"73", StaleTimestamp, 401, "4017300"},
		{"52", fmt.Errorf("wrapped: %w", MalformedBody), 400, "4005200"},
		{"52", errors.New("the database is down: password"), 500, "5005200"},
		{"52", nil, 500, "5005200"},
	}
	check := func(r Response, status int, code string) {
		t.Helper()
		w := httptest.NewRecorder()
		r.Write(w)
		var body map[string]any
		if err := json.Unmarshal(w.Body.Bytes(), &body); err != nil {
			t.Fatal(err)
		}
		if w.Code != status || body["responseCode"] != code || body["responseMessage"] == "" ||
			w.Header().Get("Content-Type") != "application/json" || w.Header().Get("X-TIMESTAMP") == "" {
			t.Error(w.Code, w.Body, "want", code)
		}
		if strings.Contains(w.Body.String(), "password") {
			t.Error("the error text was sent")
		}
	}
	for _, c := range cases {
		check(Reject(c.service, c.err), c.status, c.code)
	}
	check(Ack("52", nil), 200, "2005200")
	check(Ack("25", map[string]any{"virtualAccountData": map[string]any{}}), 200, "2002500")
	check(Ack("52", map[string]any{"bad": func() {}}), 500, "5005200")
}

func TestPrintingHidesSecrets(t *testing.T) {
	v, c := signedCallback(t)
	verified, err := v.Verify(c)
	if err != nil {
		t.Fatal(err)
	}
	cache := NewTokenCache(func(context.Context) (Token, error) {
		return Token{Value: "access-token-1", ExpiresIn: time.Hour}, nil
	})
	if _, err := cache.Get(t.Context()); err != nil {
		t.Fatal(err)
	}
	for _, value := range []any{
		v, *v, c, &c, verified, cache,
		Token{Value: "access-token-1"},
		Transaction{AccessToken: "access-token-1", Body: testBody},
	} {
		for _, format := range []string{"%v", "%+v", "%#v", "%s"} {
			text := fmt.Sprintf(format, value)
			// Bytes would be printed as numbers: "112 114" is "pr", "116 101" is "te".
			for _, secret := range []string{"access-token", "private words", "client-secret", "112 114", "116 101", "0x70, 0x72"} {
				if strings.Contains(text, secret) {
					t.Errorf("%T %s shows %q", value, format, secret)
				}
			}
		}
	}
}

func TestSignaturesThatAreNotCanonicalBase64AreRefused(t *testing.T) {
	// Each of these decodes to the right bytes when read loosely.
	change := map[string]func(string) string{
		"trailing bits": func(s string) string {
			const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"
			last := len(s) - len("==") - 1
			next := alphabet[strings.IndexByte(alphabet, s[last])+1]
			return s[:last] + string(next) + "=="
		},
		"line feed":       func(s string) string { return s[:4] + "\n" + s[4:] },
		"carriage return": func(s string) string { return s + "\r" },
	}
	hmacVerifier, callback := signedCallback(t)
	private, public := keyPair(t, 2048)
	key, err := ParsePrivateKey(private)
	if err != nil {
		t.Fatal(err)
	}
	tokens, err := NewTokenVerifier("client", public, "")
	if err != nil {
		t.Fatal(err)
	}
	now := time.Now()
	signature, err := SignTokenRequest(key, "client", Timestamp(now))
	if err != nil {
		t.Fatal(err)
	}
	right := callback.Header.Get("X-SIGNATURE")
	for name, edit := range change {
		callback.Header.Set("X-SIGNATURE", edit(right))
		if _, err := hmacVerifier.Verify(callback); err != BadSignature {
			t.Error("callback", name, err)
		}
		h := http.Header{}
		h.Set("X-CLIENT-KEY", "client")
		h.Set("X-TIMESTAMP", Timestamp(now))
		h.Set("X-SIGNATURE", edit(signature))
		if _, err := tokens.Verify(h, now); err != BadSignature {
			t.Error("token request", name, err)
		}
	}
}
