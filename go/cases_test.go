package latihsnap

// Cases every Latih library is tested with, beyond the shared vectors.

import (
	"context"
	"crypto"
	"crypto/ecdsa"
	"crypto/elliptic"
	"crypto/hmac"
	"crypto/rand"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/sha512"
	"crypto/x509"
	"encoding/base64"
	"encoding/hex"
	"errors"
	"hash"
	"net/http"
	"strings"
	"testing"
	"time"
)

const (
	casePath = "/notify?x=1&y=2"
	caseTime = "2026-01-15T10:00:00+07:00"
)

// mode is one way of signing with its verifier.
type mode struct {
	name     string
	verifier *Verifier
	sign     func(t *testing.T, transaction Transaction) Callback
}

func modes(t *testing.T) []mode {
	t.Helper()
	byHMAC, err := NewHMACVerifier(testSecret, "")
	if err != nil {
		t.Fatal(err)
	}
	byRSA, err := NewRSAVerifier(keyFile(t, "rsa-public.pem"), "")
	if err != nil {
		t.Fatal(err)
	}
	key, err := ParsePrivateKey(keyFile(t, "rsa-private.pem"))
	if err != nil {
		t.Fatal(err)
	}
	return []mode{
		{"hmac", byHMAC, func(t *testing.T, x Transaction) Callback {
			t.Helper()
			x.AccessToken = "tok"
			signature, err := SignTransactionHMAC(testSecret, x)
			if err != nil {
				t.Fatal(err)
			}
			return testCallback(x, signature)
		}},
		{"rsa", byRSA, func(t *testing.T, x Transaction) Callback {
			t.Helper()
			signature, err := SignTransactionRSA(key, x)
			if err != nil {
				t.Fatal(err)
			}
			return testCallback(x, signature)
		}},
	}
}

func transaction(body string) Transaction {
	return Transaction{Method: "POST", Path: casePath, Body: []byte(body), Timestamp: caseTime}
}

func refused(t *testing.T, v *Verifier, c Callback, want Reason, what string) {
	t.Helper()
	got, err := v.Verify(c)
	if err != want || got.Body != nil || got.Key != 0 || got.AccessToken != "" {
		t.Errorf("%s: %v %v, want %v", what, got, err, want)
	}
}

func TestUnicodeEscapesAndBigNumbersAreSignedByteForByte(t *testing.T) {
	small := `{"":"","name":"Budi é 漢 🎉","note":"a \"b\" \\ \u00e9 \/ {  }","amount":12345678901234567890.00,"n":1E400}`
	spaced := "{\r\n\t" + small[1:len(small)-1] + "\n} "
	for _, m := range modes(t) {
		c := m.sign(t, transaction(small))
		c.Body = []byte(spaced)
		got, err := m.verifier.Verify(c)
		if err != nil || string(got.Body) != small {
			t.Fatal(m.name, got, err)
		}
		// The same JSON value, written another way.
		for from, to := range map[string]string{
			"890.00": "890.0", `\u00e9`: "é", `\/`: "/", "1E400": "1e400", "{  }": "{ }",
		} {
			c.Body = []byte(strings.Replace(small, from, to, 1))
			refused(t, m.verifier, c, BadSignature, m.name+" "+to)
		}
	}
}

func TestEmptyAndLargeBodies(t *testing.T) {
	large := `{"a":[` + strings.Repeat("1,", 1<<18) + `1]}`
	for _, m := range modes(t) {
		c := m.sign(t, transaction(""))
		for _, body := range [][]byte{nil, {}, []byte(" \r\n")} {
			c.Body = body
			if _, err := m.verifier.Verify(c); err != nil {
				t.Errorf("%s: %q: %v", m.name, body, err)
			}
		}
		c.Body = []byte("{}")
		refused(t, m.verifier, c, BadSignature, m.name)
		c = m.sign(t, transaction(large))
		c.Body = []byte(strings.ReplaceAll(large, ",", ", "))
		got, err := m.verifier.Verify(c)
		if err != nil || string(got.Body) != large {
			t.Error(m.name, "large", err)
		}
	}
}

// The result is the caller's own copy: changing the request afterwards does not
// change what was checked.
func TestTheVerifiedBodyIsACopy(t *testing.T) {
	for _, m := range modes(t) {
		c := m.sign(t, transaction(`{"a":1}`))
		got, err := m.verifier.Verify(c)
		if err != nil {
			t.Fatal(err)
		}
		c.Body[5] = '9'
		if string(got.Body) != `{"a":1}` {
			t.Error(m.name, string(got.Body))
		}
	}
}

func TestThePathAndMethodAreSignedAsReceived(t *testing.T) {
	for _, m := range modes(t) {
		good := m.sign(t, transaction(`{"a":1}`))
		for _, path := range []string{
			"/notify", "/notify?y=2&x=1", "/notify/?x=1&y=2", "//notify?x=1&y=2",
			"/./notify?x=1&y=2", "/a/../notify?x=1&y=2", "/%6Eotify?x=1&y=2", "/NOTIFY?x=1&y=2",
			"/notify?x=1&y=2#f", "http://localhost/notify?x=1&y=2",
		} {
			c := good
			c.Path = path
			refused(t, m.verifier, c, BadSignature, m.name+" "+path)
		}
		good.Method = "post"
		refused(t, m.verifier, good, BadSignature, m.name+" method")
	}
}

func TestSignaturesOfAnotherAlgorithmAreRefused(t *testing.T) {
	all := modes(t)
	key, err := ParsePrivateKey(keyFile(t, "rsa-private.pem"))
	if err != nil {
		t.Fatal(err)
	}
	x := transaction(`{"a":1}`)
	withoutToken, err := x.StringToSign()
	if err != nil {
		t.Fatal(err)
	}
	withToken := x
	withToken.AccessToken = "tok"
	signed, err := withToken.StringToSign()
	if err != nil {
		t.Fatal(err)
	}
	mac := func(newHash func() hash.Hash, secret, s string) []byte {
		h := hmac.New(newHash, []byte(secret))
		h.Write([]byte(s))
		return h.Sum(nil)
	}
	byRSA := func(kind crypto.Hash, s string) []byte {
		h := kind.New()
		h.Write([]byte(s))
		signature, err := rsa.SignPKCS1v15(nil, key, kind, h.Sum(nil))
		if err != nil {
			t.Fatal(err)
		}
		return signature
	}
	b64 := base64.StdEncoding.EncodeToString
	for i, c := range []struct {
		mode      int
		signature string
	}{
		{0, b64(mac(sha256.New, testSecret, signed))},
		{0, hex.EncodeToString(mac(sha512.New, testSecret, signed))},
		{0, b64(byRSA(crypto.SHA256, signed))},
		{1, b64(byRSA(crypto.SHA512, withoutToken))},
		{1, b64(mac(sha512.New, keyFile(t, "rsa-public.pem"), withoutToken))},
	} {
		m := all[c.mode]
		callback := m.sign(t, x)
		callback.Header.Set("X-SIGNATURE", c.signature)
		refused(t, m.verifier, callback, BadSignature, m.name+" "+string(rune('a'+i)))
	}
}

func TestTheAuthorizationHeader(t *testing.T) {
	m := modes(t)[0]
	c := m.sign(t, transaction(`{}`))
	for _, value := range []string{"bearer tok", "BEARER  tok"} {
		c.Header.Set("Authorization", value)
		if got, err := m.verifier.Verify(c); err != nil || got.AccessToken != "tok" {
			t.Error(value, got, err)
		}
	}
	for _, value := range []string{
		"", "  ", "Bearer", "Bearer   ", "Bearertok", "Basic tok", "xBearer tok", "Basic Bearer tok", "tok", "Bearer a:tok", "Bearer :tok",
	} {
		c.Header.Set("Authorization", value)
		refused(t, m.verifier, c, MissingToken, value)
	}
	c.Header.Set("Authorization", "Bearer tok2")
	refused(t, m.verifier, c, BadSignature, "another token")
}

func tokenHeaders(t *testing.T, clientID, timestamp string) http.Header {
	t.Helper()
	key, err := ParsePrivateKey(keyFile(t, "rsa-private.pem"))
	if err != nil {
		t.Fatal(err)
	}
	signature, err := SignTokenRequest(key, clientID, timestamp)
	if err != nil {
		t.Fatal(err)
	}
	h := http.Header{}
	h.Set("X-CLIENT-KEY", clientID)
	h.Set("X-TIMESTAMP", timestamp)
	h.Set("X-SIGNATURE", signature)
	return h
}

func TestTokenRequestCases(t *testing.T) {
	v, err := NewTokenVerifier("client-1", keyFile(t, "rsa-public.pem"), "")
	if err != nil {
		t.Fatal(err)
	}
	now := time.Date(2026, 1, 15, 3, 0, 0, 0, time.UTC)
	at := func(clientID, timestamp string, want error) {
		t.Helper()
		slot, err := v.Verify(tokenHeaders(t, clientID, timestamp), now)
		if err != want || (slot == CurrentKey) != (want == nil) {
			t.Errorf("%q %q: %v %v, want %v", clientID, timestamp, slot, err, want)
		}
	}
	// The offset counts.
	for _, timestamp := range []string{
		"2026-01-15T03:00:00Z", "2026-01-14T22:00:00-05:00", "2026-01-15T08:30:00+05:30",
		"2026-01-15T10:00:00.999999999+07:00", "2026-01-15T03:05:00-00:00",
		"2026-01-15T10:04:59+07:00",
		// The last hour, minute and second, and the last offset.
		"2026-01-14T23:59:59-03:00", "2026-01-16T02:59:00+23:59", "2026-01-14T03:01:00-23:59",
	} {
		at("client-1", timestamp, nil)
	}
	// Right if the sign of the offset were read the other way.
	at("client-1", "2026-01-14T20:00:00+07:00", StaleTimestamp)
	at("client-1", "2026-01-15T08:00:00-05:00", StaleTimestamp)
	at("client-1", "2026-01-15T10:05:01+07:00", StaleTimestamp)
	for _, clientID := range []string{"CLIENT-1", "client-1 ", "client-10", "client"} {
		at(clientID, "2026-01-15T03:00:00Z", WrongClientID)
	}
	for _, name := range []string{"X-SIGNATURE", "X-TIMESTAMP", "X-CLIENT-KEY"} {
		h := tokenHeaders(t, "client-1", "2026-01-15T03:00:00Z")
		h[strings.ToLower(name)] = []string{h.Get(name)}
		if _, err := v.Verify(h, now); err != RepeatedHeader {
			t.Error(name, err)
		}
	}
}

func TestKeysThatAreJustTooShortOrOfAnotherKind(t *testing.T) {
	public := keyFile(t, "rsa-public.pem")
	shortPrivate, shortPublic := keyPair(t, 2047)
	if _, err := NewRSAVerifier(shortPublic, ""); err != ErrShortKey {
		t.Error("2047 bits:", err)
	}
	if _, err := ParsePrivateKey(shortPrivate); err != ErrShortKey {
		t.Error("2047 bits:", err)
	}
	curve, err := ecdsa.GenerateKey(elliptic.P256(), rand.Reader)
	if err != nil {
		t.Fatal(err)
	}
	curvePrivate, err := x509.MarshalPKCS8PrivateKey(curve)
	if err != nil {
		t.Fatal(err)
	}
	curvePublic, err := x509.MarshalPKIXPublicKey(&curve.PublicKey)
	if err != nil {
		t.Fatal(err)
	}
	if _, err := ParsePrivateKey(pemText("PRIVATE KEY", curvePrivate)); err != ErrPrivateKey {
		t.Error("EC:", err)
	}
	// A good current key does not excuse a bad next one.
	for name, next := range map[string]string{
		"EC":    pemText("PUBLIC KEY", curvePublic),
		"PKCS1": strings.ReplaceAll(public, "PUBLIC KEY", "RSA PUBLIC KEY"),
		"blank": " ",
	} {
		if v, err := NewRSAVerifier(public, next); err != ErrPublicKey || v != nil {
			t.Error(name, v, err)
		}
		if v, err := NewTokenVerifier("c", public, next); err != ErrPublicKey || v != nil {
			t.Error(name, v, err)
		}
	}
	// The right bytes under the wrong label.
	private := keyFile(t, "rsa-private.pem")
	if _, err := ParsePrivateKey(strings.ReplaceAll(private, "PRIVATE KEY", "RSA PRIVATE KEY")); err != ErrPrivateKey {
		t.Error("label:", err)
	}
	if ErrShortKey.Error() != "latihsnap: the RSA key is shorter than 2048 bits" {
		t.Error(ErrShortKey)
	}
}

func TestSigningHelpersReportTheirErrors(t *testing.T) {
	if c, err := TestCallbackRSA(nil, "/x", nil); err != ErrPrivateKey || c.Header != nil {
		t.Error(c, err)
	}
	if c, err := TestCallbackHMAC("", "tok", "/x", nil); err != ErrBlankSecret || c.Header != nil {
		t.Error(c, err)
	}
	key, err := ParsePrivateKey(keyFile(t, "rsa-private.pem"))
	if err != nil {
		t.Fatal(err)
	}
	if s, err := SignTransactionRSA(key, transaction(`{"`)); err != MalformedBody || s != "" {
		t.Error(s, err)
	}
	for _, token := range []string{"", "  "} {
		x := transaction("{}")
		x.AccessToken = token
		if s, err := SignTransactionHMAC(testSecret, x); err != MissingToken || s != "" {
			t.Errorf("%q: %q %v", token, s, err)
		}
	}
}

func TestFieldsDoNotReplaceTheResponseCode(t *testing.T) {
	fields := map[string]any{"a": "é", "responseCode": "x", "responseMessage": "y"}
	got := string(Ack("52", fields).Body)
	if got != `{"a":"é","responseCode":"2005200","responseMessage":"Successful"}` {
		t.Error(got)
	}
	// The caller's map is left as it was.
	if len(fields) != 3 || fields["responseCode"] != "x" {
		t.Error(fields)
	}
}

func TestAPrintedVerifierNamesItsKind(t *testing.T) {
	all := modes(t)
	for i, want := range []string{"Verifier{HMAC}", "Verifier{RSA}"} {
		if got := all[i].verifier.String(); got != want {
			t.Error(got, want)
		}
	}
}

func TestWhiteSpaceBeforeThePEMLineIsNoFault(t *testing.T) {
	if _, err := NewRSAVerifier("\n\n"+keyFile(t, "rsa-public.pem"), ""); err != nil {
		t.Error(err)
	}
}

func TestEveryRefusalHasItsMessage(t *testing.T) {
	for reason, want := range map[Reason]string{
		MissingSignature:   `{"responseCode":"4005202","responseMessage":"Invalid mandatory field"}`,
		MissingTimestamp:   `{"responseCode":"4005202","responseMessage":"Invalid mandatory field"}`,
		MalformedTimestamp: `{"responseCode":"4005201","responseMessage":"Invalid field format"}`,
		RepeatedHeader:     `{"responseCode":"4005201","responseMessage":"Invalid field format"}`,
		MalformedBody:      `{"responseCode":"4005200","responseMessage":"Bad request"}`,
		BadSignature:       `{"responseCode":"4015200","responseMessage":"Unauthorized"}`,
		WrongClientID:      `{"responseCode":"4015200","responseMessage":"Unauthorized"}`,
		StaleTimestamp:     `{"responseCode":"4015200","responseMessage":"Unauthorized"}`,
		MissingToken:       `{"responseCode":"4015201","responseMessage":"Invalid token"}`,
		UnknownToken:       `{"responseCode":"4015201","responseMessage":"Invalid token"}`,
		OrderNotFound:      `{"responseCode":"4045201","responseMessage":"Transaction not found"}`,
		WrongAmount:        `{"responseCode":"4045213","responseMessage":"Invalid amount"}`,
		Internal:           `{"responseCode":"5005200","responseMessage":"General error"}`,
	} {
		if got := string(Reject("52", reason).Body); got != want {
			t.Error(reason, got)
		}
	}
	want := `{"responseCode":"4042512","responseMessage":"Invalid bill or virtual account"}`
	if got := string(Reject("25", OrderNotFound).Body); got != want {
		t.Error(got)
	}
}

// The token function's own error reaches the caller, and a cache with nothing in
// it has nothing to forget.
func TestTokenCacheGivesTheFetchError(t *testing.T) {
	down := errors.New("down")
	cache := NewTokenCache(func(context.Context) (Token, error) { return Token{}, down })
	cache.Forget("x")
	if got, err := cache.Get(t.Context()); got != "" || !errors.Is(err, down) {
		t.Error(got, err)
	}
}

// Base64 that reads as DER, and is no key.
func TestASecretThatOnlyLooksALittleLikeAKeyIsASecret(t *testing.T) {
	for _, secret := range []string{"MAMCAQE=", "MAYCAQEEAQE=", "MAEC", "MAA=", "===="} {
		if _, err := NewHMACVerifier(secret, ""); err != nil {
			t.Error(secret, err)
		}
	}
}

func TestSigningRefusesAPublicKeyAsTheSecret(t *testing.T) {
	x := transaction("{}")
	x.AccessToken = "tok"
	if s, err := SignTransactionHMAC(keyFile(t, "rsa-public.pem"), x); err != ErrSecretIsKey || s != "" {
		t.Error(s, err)
	}
}
