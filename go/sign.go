package latihsnap

import (
	"crypto"
	"crypto/hmac"
	"crypto/rsa"
	"crypto/sha256"
	"crypto/sha512"
	"encoding/base64"
	"fmt"
	"strings"
	"time"
)

var jakarta = time.FixedZone("WIB", 7*60*60)

// Timestamp writes t as SNAP does, in Jakarta time, for X-TIMESTAMP.
func Timestamp(t time.Time) string {
	return t.In(jakarta).Format("2006-01-02T15:04:05-07:00")
}

// Minify removes JSON white space outside strings and changes nothing else.
// Parsing and writing the JSON again could change key order, numbers or
// escapes, and so the signature. A body that ends inside a string gives
// MalformedBody.
func Minify(body []byte) ([]byte, error) {
	out := make([]byte, 0, len(body))
	inString, escaped := false, false
	for _, b := range body {
		switch {
		case inString:
			out = append(out, b)
			switch {
			case escaped:
				escaped = false
			case b == '\\':
				escaped = true
			case b == '"':
				inString = false
			}
		case b != ' ' && b != '\t' && b != '\r' && b != '\n':
			inString = b == '"'
			out = append(out, b)
		}
	}
	if inString {
		return nil, MalformedBody
	}
	return out, nil
}

// Transaction holds the signed parts of a transaction request.
type Transaction struct {
	Method string
	// Path is the relative URL with its query, for example
	// /v1.0/qr/qr-mpm-query.
	Path string
	// AccessToken is set for HMAC and empty for RSA.
	AccessToken string
	Body        []byte
	// Timestamp is the value of X-TIMESTAMP. See Timestamp.
	Timestamp string
}

// String hides the access token and the body, so that neither ends up in a log.
func (t Transaction) String() string {
	return fmt.Sprintf("Transaction{%s %s, %d body bytes}", t.Method, t.Path, len(t.Body))
}

// GoString is String.
func (t Transaction) GoString() string { return t.String() }

// StringToSign is the string the signature covers: with the access token if
// there is one, without it if not.
func (t Transaction) StringToSign() (string, error) {
	small, err := Minify(t.Body)
	if err != nil {
		return "", err
	}
	return t.signedString(small), nil
}

// signedString hashes body as it is.
func (t Transaction) signedString(body []byte) string {
	token := ""
	if t.AccessToken != "" {
		token = t.AccessToken + ":"
	}
	return fmt.Sprintf("%s:%s:%s%x:%s", t.Method, t.Path, token, sha256.Sum256(body), t.Timestamp)
}

// TokenStringToSign is the string a token request signs.
func TokenStringToSign(clientID, timestamp string) string {
	return clientID + "|" + timestamp
}

// SignTokenRequest gives the X-SIGNATURE of an access token request.
func SignTokenRequest(key *rsa.PrivateKey, clientID, timestamp string) (string, error) {
	return signRSA(key, TokenStringToSign(clientID, timestamp))
}

// SignTransactionRSA gives the X-SIGNATURE of a transaction without an access
// token.
func SignTransactionRSA(key *rsa.PrivateKey, t Transaction) (string, error) {
	if t.AccessToken != "" {
		return "", fmt.Errorf("latihsnap: an RSA transaction has no access token in its signature")
	}
	s, err := t.StringToSign()
	if err != nil {
		return "", err
	}
	return signRSA(key, s)
}

// SignTransactionHMAC gives the X-SIGNATURE of a transaction with an access
// token.
func SignTransactionHMAC(clientSecret string, t Transaction) (string, error) {
	if err := checkSecret(clientSecret); err != nil {
		return "", err
	}
	if strings.TrimSpace(t.AccessToken) == "" {
		return "", MissingToken
	}
	s, err := t.StringToSign()
	if err != nil {
		return "", err
	}
	return base64.StdEncoding.EncodeToString(hmacOf([]byte(clientSecret), s)), nil
}

func signRSA(key *rsa.PrivateKey, s string) (string, error) {
	if key == nil {
		return "", ErrPrivateKey
	}
	hash := sha256.Sum256([]byte(s))
	signature, err := rsa.SignPKCS1v15(nil, key, crypto.SHA256, hash[:])
	if err != nil {
		return "", ErrPrivateKey
	}
	return base64.StdEncoding.EncodeToString(signature), nil
}

func hmacOf(secret []byte, s string) []byte {
	mac := hmac.New(sha512.New, secret)
	mac.Write([]byte(s))
	return mac.Sum(nil)
}
