package latihsnap

import (
	"bytes"
	"net/http"
	"testing"
	"time"
)

func FuzzMinify(f *testing.F) {
	for _, c := range load(f).Minify {
		f.Add([]byte(c.Body))
	}
	f.Fuzz(func(t *testing.T, body []byte) {
		small, err := Minify(body)
		if err != nil {
			return
		}
		again, err := Minify(small)
		if err != nil || !bytes.Equal(again, small) || len(small) > len(body) {
			t.Fatalf("%q -> %q -> %q %v", body, small, again, err)
		}
	})
}

func FuzzTimestamp(f *testing.F) {
	f.Add("2026-01-15T10:00:00.5+07:00")
	f.Add("2026-02-29T24:00:00Z")
	f.Fuzz(func(t *testing.T, text string) {
		parseTimestamp(text)
	})
}

func FuzzKeys(f *testing.F) {
	for _, name := range []string{"rsa-public.pem", "rsa-private.pem", "hmac-secret.txt"} {
		f.Add(keyFile(f, name))
	}
	for _, c := range load(f).Secrets {
		f.Add(c.Secret)
	}
	f.Fuzz(func(t *testing.T, text string) {
		if _, err := parsePublicKey(text); err == nil && checkSecret(text) == nil {
			t.Fatal("a public key passed as a secret")
		}
		_, _ = ParsePrivateKey(text)
	})
}

func FuzzVerifyCallback(f *testing.F) {
	v, c := signedCallback(f)
	f.Add(c.Header.Get("X-SIGNATURE"), c.Header.Get("X-TIMESTAMP"), c.Header.Get("Authorization"), c.Body)
	f.Add("", "", "Bearer ", []byte(`{"a\`))
	f.Fuzz(func(t *testing.T, signature, timestamp, authorization string, body []byte) {
		h := http.Header{}
		h.Set("X-SIGNATURE", signature)
		h.Set("X-TIMESTAMP", timestamp)
		h.Set("Authorization", authorization)
		got, err := v.Verify(Callback{Method: "POST", Path: testPath, Header: h, Body: body})
		if err == nil {
			// Only the signed bytes can pass.
			small, _ := Minify(got.Body)
			signed, _ := Minify(testBody)
			if !bytes.Equal(small, signed) {
				t.Fatalf("accepted %q", got.Body)
			}
		} else if _, typed := err.(Reason); !typed {
			t.Fatalf("not a Reason: %v", err)
		}
	})
}

func FuzzVerifyTokenRequest(f *testing.F) {
	v, err := NewTokenVerifier("test-client", keyFile(f, "rsa-public.pem"), "")
	if err != nil {
		f.Fatal(err)
	}
	for _, c := range load(f).TokenRequests {
		if c.Timestamp != nil && c.Signature != nil {
			f.Add(c.ClientID, *c.Timestamp, *c.Signature, c.Now)
		}
	}
	f.Fuzz(func(t *testing.T, client, timestamp, signature string, now int64) {
		h := http.Header{}
		h.Set("X-CLIENT-KEY", client)
		h.Set("X-TIMESTAMP", timestamp)
		h.Set("X-SIGNATURE", signature)
		if _, err := v.Verify(h, time.Unix(now, 0)); err != nil {
			if _, typed := err.(Reason); !typed {
				t.Fatalf("not a Reason: %v", err)
			}
		}
	})
}
