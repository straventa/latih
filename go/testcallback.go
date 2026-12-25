package latihsnap

import (
	"crypto/rsa"
	"net/http"
	"time"
)

// TestCallbackRSA builds a POST callback signed as a provider would, for the
// tests of your handler. path is the path and query your handler receives.
func TestCallbackRSA(key *rsa.PrivateKey, path string, body []byte) (Callback, error) {
	t := Transaction{Method: http.MethodPost, Path: path, Body: body, Timestamp: Timestamp(time.Now())}
	signature, err := SignTransactionRSA(key, t)
	if err != nil {
		return Callback{}, err
	}
	return testCallback(t, signature), nil
}

// TestCallbackHMAC is TestCallbackRSA for HMAC. accessToken is one your app
// issued to the provider.
func TestCallbackHMAC(clientSecret, accessToken, path string, body []byte) (Callback, error) {
	t := Transaction{
		Method: http.MethodPost, Path: path, Body: body,
		AccessToken: accessToken, Timestamp: Timestamp(time.Now()),
	}
	signature, err := SignTransactionHMAC(clientSecret, t)
	if err != nil {
		return Callback{}, err
	}
	return testCallback(t, signature), nil
}

func testCallback(t Transaction, signature string) Callback {
	h := http.Header{}
	h.Set("Content-Type", "application/json")
	h.Set("X-TIMESTAMP", t.Timestamp)
	h.Set("X-SIGNATURE", signature)
	h.Set("X-PARTNER-ID", "test-partner")
	h.Set("X-EXTERNAL-ID", "1")
	h.Set("CHANNEL-ID", "95221")
	if t.AccessToken != "" {
		h.Set("Authorization", "Bearer "+t.AccessToken)
	}
	return Callback{Method: t.Method, Path: t.Path, Header: h, Body: t.Body}
}
