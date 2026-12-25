package latihsnap

import (
	"encoding/json"
	"os"
	"testing"
)

// Every case in spec/replies.json: the answer that refuses a callback.
func TestReplyVectors(t *testing.T) {
	text, err := os.ReadFile("../spec/replies.json")
	if err != nil {
		t.Fatal(err)
	}
	var cases []struct {
		Reason, Service, ResponseCode string
		Status                        int
	}
	if err := json.Unmarshal(text, &cases); err != nil || len(cases) == 0 {
		t.Fatal(len(cases), err)
	}
	byName := map[string]Reason{
		"MissingSignature": MissingSignature, "MissingTimestamp": MissingTimestamp,
		"MalformedTimestamp": MalformedTimestamp, "RepeatedHeader": RepeatedHeader,
		"MalformedBody": MalformedBody, "BadSignature": BadSignature,
		"WrongClientId": WrongClientID, "StaleTimestamp": StaleTimestamp,
		"MissingToken": MissingToken, "InvalidToken": UnknownToken,
		"NotFound": OrderNotFound, "InvalidAmount": WrongAmount, "Internal": Internal,
	}
	for _, c := range cases {
		reason, known := byName[c.Reason]
		if !known {
			t.Fatalf("unknown reason %s", c.Reason)
		}
		got := Reject(c.Service, reason)
		var body struct{ ResponseCode string }
		if err := json.Unmarshal(got.Body, &body); err != nil {
			t.Fatal(err)
		}
		if got.Status != c.Status || body.ResponseCode != c.ResponseCode {
			t.Errorf("%s %s: %d %s", c.Reason, c.Service, got.Status, body.ResponseCode)
		}
	}
}
