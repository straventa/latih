package latihsnap

import (
	"crypto/rsa"
	"crypto/x509"
	"crypto/x509/pkix"
	"encoding/asn1"
	"encoding/base64"
	"encoding/pem"
	"strings"
	"unicode"
)

// KeyError says why a key or secret cannot be used.
type KeyError string

func (e KeyError) Error() string { return "latihsnap: " + string(e) }

const (
	ErrPrivateKey  KeyError = "not an RSA private key in PKCS#8 PEM (BEGIN PRIVATE KEY)"
	ErrPublicKey   KeyError = "not an RSA public key in PEM (BEGIN PUBLIC KEY)"
	ErrShortKey    KeyError = "the RSA key is shorter than 2048 bits"
	ErrBlankSecret KeyError = "the client secret is blank"
	// A provider's public key is known to everyone, so using it as the
	// secret would let anyone sign.
	ErrSecretIsKey KeyError = "the client secret is a PEM key, not a shared secret"
)

const minKeyBits = 2048

// ParsePrivateKey reads an RSA private key of at least 2048 bits from PKCS#8
// PEM.
func ParsePrivateKey(privatePEM string) (*rsa.PrivateKey, error) {
	block, _ := pem.Decode([]byte(privatePEM))
	if block == nil || block.Type != "PRIVATE KEY" {
		return nil, ErrPrivateKey
	}
	parsed, err := x509.ParsePKCS8PrivateKey(block.Bytes)
	key, ok := parsed.(*rsa.PrivateKey)
	if err != nil || !ok {
		return nil, ErrPrivateKey
	}
	if key.N.BitLen() < minKeyBits {
		return nil, ErrShortKey
	}
	return key, nil
}

func parsePublicKey(publicPEM string) (*rsa.PublicKey, error) {
	block, _ := pem.Decode([]byte(publicPEM))
	if block == nil || block.Type != "PUBLIC KEY" {
		return nil, ErrPublicKey
	}
	parsed, err := x509.ParsePKIXPublicKey(block.Bytes)
	key, ok := parsed.(*rsa.PublicKey)
	if err != nil || !ok {
		return nil, ErrPublicKey
	}
	if key.N.BitLen() < minKeyBits {
		return nil, ErrShortKey
	}
	return key, nil
}

func checkSecret(secret string) error {
	// What is left of a pasted value without white space, quotes and a byte
	// order mark.
	clean := strings.Map(func(r rune) rune {
		if unicode.IsSpace(r) || r == '"' || r == '\'' || r == '\ufeff' {
			return -1
		}
		return r
	}, secret)
	switch {
	case clean == "":
		return ErrBlankSecret
	case strings.Contains(secret, "-----BEGIN"), isBareKey(clean):
		return ErrSecretIsKey
	}
	return nil
}

// isBareKey reports whether text is a key pasted without its PEM lines, with
// or without its base64 padding.
func isBareKey(text string) bool {
	der, err := base64.RawStdEncoding.DecodeString(strings.TrimRight(text, "="))
	if err != nil {
		return false
	}
	var public struct {
		Algorithm pkix.AlgorithmIdentifier
		Key       asn1.BitString
	}
	var private struct {
		Version   int
		Algorithm pkix.AlgorithmIdentifier
		Key       []byte
	}
	whole := func(into any) bool {
		rest, err := asn1.Unmarshal(der, into)
		return err == nil && len(rest) == 0
	}
	if whole(&public) || whole(&private) {
		return true
	}
	// The older RSA forms and a certificate give the public key away too.
	_, publicErr := x509.ParsePKCS1PublicKey(der)
	_, privateErr := x509.ParsePKCS1PrivateKey(der)
	_, certificateErr := x509.ParseCertificate(der)
	return publicErr == nil || privateErr == nil || certificateErr == nil
}
