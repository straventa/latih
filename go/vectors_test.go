package latihsnap

import (
	"crypto/sha256"
	"encoding/base64"
	"encoding/hex"
	"encoding/json"
	"errors"
	"fmt"
	"net/http"
	"os"
	"testing"
	"time"
)

type signedCase struct {
	Kind        string
	Method      string
	Path        string
	Body        string
	ClientID    string `json:"client_id"`
	AccessToken string `json:"access_token"`
	Timestamp   string
}

func (c signedCase) stringToSign() (string, error) {
	if c.Kind == "token" {
		return TokenStringToSign(c.ClientID, c.Timestamp), nil
	}
	return Transaction{
		Method: c.Method, Path: c.Path, AccessToken: c.AccessToken,
		Body: []byte(c.Body), Timestamp: c.Timestamp,
	}.StringToSign()
}

type vectors struct {
	Minify []struct {
		Name, Body       string
		Minified, SHA256 *string
	}
	Signatures []struct {
		signedCase
		Name         string
		StringToSign string `json:"string_to_sign"`
		SignedWith   string `json:"signed_with"`
		SignedString string `json:"signed_string"`
		Signature    string
		Valid        bool
	}
	TokenRequests []struct {
		Name             string
		ClientID         string  `json:"client_id"`
		ExpectedClientID *string `json:"expected_client_id"`
		Timestamp        *string
		Now              int64
		HasNext          bool `json:"has_next"`
		Signature        *string
		Expect           string
	} `json:"token_requests"`
	Callbacks []struct {
		Name, Mode, Method, Path, Body, Expect string
		HasNext                                bool `json:"has_next"`
		Timestamp, Authorization, Signature    *string
		MatchedBody                            *string `json:"matched_body"`
	}
	Explain []struct {
		signedCase
		Name, Key, Signature, Encoding, Expect string
		SignedWith                             *string `json:"signed_with"`
		SignedString                           *string `json:"signed_string"`
	}
	Secrets []struct{ Name, Secret, Expect string }
}

func load(t testing.TB) vectors {
	t.Helper()
	text, err := os.ReadFile("../spec/vectors.json")
	if err != nil {
		t.Fatal(err)
	}
	var v vectors
	if err := json.Unmarshal(text, &v); err != nil {
		t.Fatal(err)
	}
	// An empty section would pass without testing anything.
	for i, n := range []int{len(v.Minify), len(v.Signatures), len(v.TokenRequests),
		len(v.Callbacks), len(v.Explain), len(v.Secrets)} {
		if n == 0 {
			t.Fatalf("section %d is empty", i)
		}
	}
	return v
}

func keyFile(t testing.TB, name string) string {
	t.Helper()
	text, err := os.ReadFile("../spec/keys/" + name)
	if err != nil {
		t.Fatal(err)
	}
	return string(text)
}

// sign signs s with the test key named signer, as a vector says it was.
func sign(t *testing.T, signer, s string) []byte {
	t.Helper()
	if len(signer) >= 4 && signer[:4] == "hmac" {
		return hmacOf([]byte(keyFile(t, signer+"-secret.txt")), s)
	}
	key, err := ParsePrivateKey(keyFile(t, signer+"-private.pem"))
	if err != nil {
		t.Fatal(err)
	}
	text, err := signRSA(key, s)
	if err != nil {
		t.Fatal(err)
	}
	raw, _ := base64.StdEncoding.DecodeString(text)
	return raw
}

// verifier holds the current test key of a kind, "hmac" or "rsa".
func verifier(t *testing.T, mode string, hasNext bool) *Verifier {
	t.Helper()
	var v *Verifier
	var err error
	next := ""
	switch mode {
	case "hmac":
		if hasNext {
			next = keyFile(t, "hmac-next-secret.txt")
		}
		v, err = NewHMACVerifier(keyFile(t, "hmac-secret.txt"), next)
	case "rsa":
		if hasNext {
			next = keyFile(t, "rsa-next-public.pem")
		}
		v, err = NewRSAVerifier(keyFile(t, "rsa-public.pem"), next)
	default:
		t.Fatalf("unknown mode %q", mode)
	}
	if err != nil {
		t.Fatal(err)
	}
	return v
}

var slots = map[KeySlot]string{CurrentKey: "Current", NextKey: "Next"}

var reasons = map[Reason]string{
	MissingSignature:   "MissingSignature",
	MissingTimestamp:   "MissingTimestamp",
	MissingToken:       "MissingToken",
	WrongClientID:      "WrongClientId",
	MalformedTimestamp: "MalformedTimestamp",
	StaleTimestamp:     "StaleTimestamp",
	MalformedBody:      "MalformedBody",
	BadSignature:       "BadSignature",
}

func outcome(slot KeySlot, err error) string {
	var reason Reason
	if errors.As(err, &reason) {
		return reasons[reason]
	}
	return slots[slot]
}

func headers(values map[string]*string) http.Header {
	h := http.Header{}
	for name, value := range values {
		if value != nil {
			h.Set(name, *value)
		}
	}
	return h
}

func TestMinifyVectors(t *testing.T) {
	for _, c := range load(t).Minify {
		small, err := Minify([]byte(c.Body))
		if c.Minified == nil {
			if !errors.Is(err, MalformedBody) {
				t.Errorf("%s: %v", c.Name, err)
			}
			continue
		}
		hash := sha256.Sum256(small)
		if err != nil || string(small) != *c.Minified || hex.EncodeToString(hash[:]) != *c.SHA256 {
			t.Errorf("%s: %q %v", c.Name, small, err)
		}
	}
}

func TestSignatureVectors(t *testing.T) {
	for _, c := range load(t).Signatures {
		s, err := c.stringToSign()
		if err != nil || s != c.StringToSign {
			t.Errorf("%s: string %q %v", c.Name, s, err)
		}
		if got := base64.StdEncoding.EncodeToString(sign(t, c.SignedWith, c.SignedString)); got != c.Signature {
			t.Errorf("%s: the signature of the signed string differs", c.Name)
		}
		mode := "rsa"
		if c.Kind == "symmetric" {
			mode = "hmac"
		}
		raw, err := base64.StdEncoding.DecodeString(c.Signature)
		if err != nil {
			t.Fatal(err)
		}
		if found := verifier(t, mode, false).matching(s, raw) != 0; found != c.Valid {
			t.Errorf("%s: valid = %v", c.Name, found)
		}

		// The public signing functions give the same answer.
		var ours string
		switch c.Kind {
		case "symmetric":
			ours, err = SignTransactionHMAC(keyFile(t, "hmac-secret.txt"), Transaction{
				Method: c.Method, Path: c.Path, AccessToken: c.AccessToken,
				Body: []byte(c.Body), Timestamp: c.Timestamp,
			})
		default:
			key, keyErr := ParsePrivateKey(keyFile(t, "rsa-private.pem"))
			if keyErr != nil {
				t.Fatal(keyErr)
			}
			if c.Kind == "token" {
				ours, err = SignTokenRequest(key, c.ClientID, c.Timestamp)
			} else {
				ours, err = SignTransactionRSA(key, Transaction{
					Method: c.Method, Path: c.Path, Body: []byte(c.Body), Timestamp: c.Timestamp,
				})
			}
		}
		if err != nil || (ours == c.Signature) != c.Valid {
			t.Errorf("%s: signing: %v", c.Name, err)
		}
	}
}

func TestTokenRequestVectors(t *testing.T) {
	for _, c := range load(t).TokenRequests {
		expected := c.ClientID
		if c.ExpectedClientID != nil {
			expected = *c.ExpectedClientID
		}
		next := ""
		if c.HasNext {
			next = keyFile(t, "rsa-next-public.pem")
		}
		v, err := NewTokenVerifier(expected, keyFile(t, "rsa-public.pem"), next)
		if err != nil {
			t.Fatal(err)
		}
		h := headers(map[string]*string{
			"X-CLIENT-KEY": &c.ClientID, "X-TIMESTAMP": c.Timestamp, "X-SIGNATURE": c.Signature,
		})
		slot, err := v.Verify(h, time.Unix(c.Now, 0))
		if got := outcome(slot, err); got != c.Expect {
			t.Errorf("%s: %s, want %s", c.Name, got, c.Expect)
		}
	}
}

func TestCallbackVectors(t *testing.T) {
	for _, c := range load(t).Callbacks {
		got, err := verifier(t, c.Mode, c.HasNext).Verify(Callback{
			Method: c.Method, Path: c.Path, Body: []byte(c.Body),
			Header: headers(map[string]*string{
				"X-TIMESTAMP": c.Timestamp, "X-SIGNATURE": c.Signature, "Authorization": c.Authorization,
			}),
		})
		if found := outcome(got.Key, err); found != c.Expect {
			t.Errorf("%s: %s, want %s", c.Name, found, c.Expect)
		}
		want := ""
		if c.MatchedBody != nil {
			want = *c.MatchedBody
		}
		if string(got.Body) != want {
			t.Errorf("%s: matched body %q", c.Name, got.Body)
		}
	}
}

// Naming the mistake in a wrong signature is not an operation of this library.
// What these vectors say about it: only the string of the standard matches, and
// only the "Valid" cases carry its signature in Base64.
func TestExplainVectors(t *testing.T) {
	for _, c := range load(t).Explain {
		if c.SignedWith != nil {
			raw := sign(t, *c.SignedWith, *c.SignedString)
			want := base64.StdEncoding.EncodeToString(raw)
			if c.Encoding == "hex" {
				want = hex.EncodeToString(raw)
			}
			if c.Signature != want {
				t.Errorf("%s: the signature of the signed string differs", c.Name)
			}
		}
		s, err := c.stringToSign()
		if c.Expect == "MalformedBody" {
			if !errors.Is(err, MalformedBody) {
				t.Errorf("%s: %v", c.Name, err)
			}
			continue
		}
		if err != nil {
			t.Fatalf("%s: %v", c.Name, err)
		}
		raw, err := base64.StdEncoding.DecodeString(c.Signature)
		valid := err == nil && verifier(t, c.Key, false).matching(s, raw) != 0
		if valid != (c.Expect == "Valid") {
			t.Errorf("%s: valid = %v, want %s", c.Name, valid, c.Expect)
		}
	}
}

func TestSecretVectors(t *testing.T) {
	names := map[error]string{nil: "Ok", ErrBlankSecret: "BlankSecret", ErrSecretIsKey: "SecretIsPem"}
	for _, c := range load(t).Secrets {
		_, err := NewHMACVerifier(c.Secret, "")
		if got := names[err]; got != c.Expect {
			t.Errorf("%s: %v, want %s", c.Name, fmt.Sprint(err), c.Expect)
		}
	}
}
