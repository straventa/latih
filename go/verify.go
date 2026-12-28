package latihsnap

import (
	"bytes"
	"crypto"
	"crypto/hmac"
	"crypto/rsa"
	"crypto/sha256"
	"encoding/base64"
	"fmt"
	"net/http"
	"regexp"
	"strings"
	"time"
)

// KeySlot says which key matched. NextKey means the sender has already changed
// keys.
type KeySlot int

const (
	CurrentKey KeySlot = iota + 1
	NextKey
)

// Callback is a transaction callback as received.
type Callback struct {
	Method string
	// Path is the relative URL with its query, exactly as received. In a
	// net/http server that is r.RequestURI.
	Path string
	// Header is looked up without regard to case. X-EXTERNAL-ID,
	// X-PARTNER-ID and CHANNEL-ID are NOT signed: anyone can change them on a
	// replay, so find duplicates by the reference in the signed body.
	Header http.Header
	// Body holds the raw bytes received, never a parsed object written again.
	Body []byte
}

// String hides the headers, which carry secrets, and the body.
func (c Callback) String() string {
	return fmt.Sprintf("Callback{%s %s, %d body bytes}", c.Method, c.Path, len(c.Body))
}

// GoString is String.
func (c Callback) GoString() string { return c.String() }

// Verified is a callback whose signature is right.
type Verified struct {
	// Body is the exact bytes the signature covers. Parse these.
	Body []byte
	Key  KeySlot
	// AccessToken is set with HMAC. The signature says nothing about whether
	// you ever issued this token: check that now, and answer UnknownToken if
	// not.
	AccessToken string
}

// String hides the body and the access token.
func (v Verified) String() string {
	return fmt.Sprintf("Verified{%d body bytes, key %d}", len(v.Body), v.Key)
}

// GoString is String.
func (v Verified) GoString() string { return v.String() }

// Verifier verifies transaction callbacks. You choose RSA or HMAC; it is never
// guessed from the request. A callback has no age limit, because a provider
// may send the same one again for hours. It is safe for concurrent use.
//
// A right signature does not name the merchant: a provider may use one key for
// all its merchants. Match originalReferenceNo in the body to the one the
// provider returned for that order, not only your own reference.
type Verifier struct {
	// One of the two is filled: the current key and perhaps the next one.
	rsa     []*rsa.PublicKey
	secrets [][]byte
}

// String hides the keys and secrets.
func (v Verifier) String() string {
	if v.secrets != nil {
		return "Verifier{HMAC}"
	}
	return "Verifier{RSA}"
}

// GoString is String.
func (v Verifier) GoString() string { return v.String() }

// NewRSAVerifier takes the sender's public keys in PEM. next is "" unless the
// keys are being changed.
func NewRSAVerifier(current, next string) (*Verifier, error) {
	keys, err := publicKeys(current, next)
	if err != nil {
		return nil, err
	}
	return &Verifier{rsa: keys}, nil
}

// NewHMACVerifier takes the client secrets. next is "" unless the secret is
// being changed.
func NewHMACVerifier(current, next string) (*Verifier, error) {
	v := &Verifier{}
	for i, secret := range []string{current, next} {
		if i == 1 && secret == "" {
			break
		}
		if err := checkSecret(secret); err != nil {
			return nil, err
		}
		v.secrets = append(v.secrets, []byte(secret))
	}
	return v, nil
}

func publicKeys(current, next string) ([]*rsa.PublicKey, error) {
	var keys []*rsa.PublicKey
	for i, text := range []string{current, next} {
		if i == 1 && text == "" {
			break
		}
		key, err := parsePublicKey(text)
		if err != nil {
			return nil, err
		}
		keys = append(keys, key)
	}
	return keys, nil
}

// Verify tries the received bytes as they are, then the minified body. The
// error is always a Reason.
func (v *Verifier) Verify(c Callback) (Verified, error) {
	signature, err := header(c.Header, "X-SIGNATURE", MissingSignature)
	if err != nil {
		return Verified{}, err
	}
	timestamp, err := header(c.Header, "X-TIMESTAMP", MissingTimestamp)
	if err != nil {
		return Verified{}, err
	}
	// A time holds ':' too, so only the strict form keeps the signed string
	// from being split another way. Its age is not limited.
	if _, ok := parseTimestamp(timestamp); !ok {
		return Verified{}, MalformedTimestamp
	}
	t := Transaction{Method: c.Method, Path: c.Path, Timestamp: timestamp}
	if v.secrets != nil {
		authorization, err := header(c.Header, "Authorization", MissingToken)
		if err != nil {
			return Verified{}, err
		}
		if t.AccessToken = bearer(authorization); t.AccessToken == "" {
			return Verified{}, MissingToken
		}
	}
	raw, err := decodeSignature(signature)
	if err != nil {
		return Verified{}, BadSignature
	}
	try := func(body []byte) (Verified, bool) {
		slot := v.matching(t.signedString(body), raw)
		if slot == 0 {
			return Verified{}, false
		}
		return Verified{Body: bytes.Clone(body), Key: slot, AccessToken: t.AccessToken}, true
	}
	if found, ok := try(c.Body); ok {
		return found, nil
	}
	small, err := Minify(c.Body)
	if err != nil {
		return Verified{}, err
	}
	if found, ok := try(small); ok {
		return found, nil
	}
	return Verified{}, BadSignature
}

// matching gives the key that made the signature, or 0.
func (v *Verifier) matching(s string, signature []byte) KeySlot {
	for i, secret := range v.secrets {
		if hmac.Equal(hmacOf(secret, s), signature) {
			return KeySlot(i + 1)
		}
	}
	return matchingRSA(v.rsa, s, signature)
}

func matchingRSA(keys []*rsa.PublicKey, s string, signature []byte) KeySlot {
	hash := sha256.Sum256([]byte(s))
	for i, key := range keys {
		if rsa.VerifyPKCS1v15(key, crypto.SHA256, hash[:], signature) == nil {
			return KeySlot(i + 1)
		}
	}
	return 0
}

// TokenVerifier verifies access token requests, which are always signed with
// RSA. It is safe for concurrent use.
type TokenVerifier struct {
	clientID string
	keys     []*rsa.PublicKey
}

// NewTokenVerifier takes the ID of the one client to accept and that client's
// public keys in PEM; next is "" unless the keys are being changed. A
// signature alone does not say whom a request was meant for, so a request with
// another X-CLIENT-KEY is refused.
func NewTokenVerifier(clientID, current, next string) (*TokenVerifier, error) {
	keys, err := publicKeys(current, next)
	if err != nil {
		return nil, err
	}
	return &TokenVerifier{clientID: clientID, keys: keys}, nil
}

const tokenMaxAge = 5 * 60 // seconds, either way

// Verify checks the headers of a token request against the time now. The error
// is always a Reason.
func (v *TokenVerifier) Verify(h http.Header, now time.Time) (KeySlot, error) {
	signature, err := header(h, "X-SIGNATURE", MissingSignature)
	if err != nil {
		return 0, err
	}
	timestamp, err := header(h, "X-TIMESTAMP", MissingTimestamp)
	if err != nil {
		return 0, err
	}
	client, err := header(h, "X-CLIENT-KEY", WrongClientID)
	if err != nil {
		return 0, err
	}
	if client != v.clientID {
		return 0, WrongClientID
	}
	sent, ok := parseTimestamp(timestamp)
	if !ok {
		return 0, MalformedTimestamp
	}
	if age := now.Unix() - sent.Unix(); age > tokenMaxAge || age < -tokenMaxAge {
		return 0, StaleTimestamp
	}
	raw, err := decodeSignature(signature)
	if err != nil {
		return 0, BadSignature
	}
	slot := matchingRSA(v.keys, TokenStringToSign(client, timestamp), raw)
	if slot == 0 {
		return 0, BadSignature
	}
	return slot, nil
}

// decodeSignature takes only the one Base64 form of the bytes: no spare bits
// and no line breaks, which the decoder would skip.
func decodeSignature(text string) ([]byte, error) {
	if strings.ContainsAny(text, "\r\n") {
		return nil, BadSignature
	}
	return base64.StdEncoding.Strict().DecodeString(text)
}

// header gives the one value of a header, whatever the case of its name.
// absent is the reason when it is not there or blank.
func header(h http.Header, name string, absent Reason) (string, error) {
	var values []string
	for key, more := range h {
		if strings.EqualFold(key, name) {
			values = append(values, more...)
		}
	}
	if len(values) > 1 {
		return "", RepeatedHeader
	}
	if len(values) == 0 || strings.TrimSpace(values[0]) == "" {
		return "", absent
	}
	return values[0], nil
}

// bearer gives the token in "Bearer <token>", or "".
func bearer(authorization string) string {
	scheme, token, _ := strings.Cut(authorization, " ")
	if !strings.EqualFold(scheme, "Bearer") {
		return ""
	}
	// With ':' in it, part of the signed path could pass for the token.
	if strings.Contains(token, ":") {
		return ""
	}
	return strings.TrimSpace(token)
}

// The fraction is left out of the groups, and so ignored.
var timestampForm = regexp.MustCompile(
	`^(\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d)(?:\.\d+)?(Z|[+-](?:[01]\d|2[0-3]):[0-5]\d)$`)

// parseTimestamp reads ISO 8601 with an offset. Dates and times that do not
// exist are refused.
func parseTimestamp(text string) (time.Time, bool) {
	parts := timestampForm.FindStringSubmatch(text)
	if parts == nil {
		return time.Time{}, false
	}
	t, err := time.Parse(time.RFC3339, parts[1]+parts[2])
	return t, err == nil
}
