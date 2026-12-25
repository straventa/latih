package latihsnap

import (
	"encoding/json"
	"errors"
	"fmt"
	"maps"
	"net/http"
	"strconv"
	"time"
)

// Response is a SNAP answer, ready to send.
type Response struct {
	Status int
	Header http.Header
	Body   []byte
}

// Write sends the response.
func (r Response) Write(w http.ResponseWriter) {
	maps.Copy(w.Header(), r.Header)
	w.WriteHeader(r.Status)
	// The caller has gone if this fails; the provider will send again.
	_, _ = w.Write(r.Body)
}

// Ack is the success answer of a service: "52" gives 2005200. fields are added
// to the body, such as virtualAccountData for service 25; usually nil. Answer
// success also to a repeat of a payment you already credited.
func Ack(service string, fields map[string]any) Response {
	return answer(service, http.StatusOK, 0, "Successful", fields)
}

// Reject is the answer that refuses a callback of a service. An error that is
// not a Reason is an internal error.
func Reject(service string, err error) Response {
	reason := Internal
	errors.As(err, &reason)
	status, code, message := 500, 0, "General error"
	switch reason {
	case MissingSignature, MissingTimestamp:
		status, code, message = 400, 2, "Invalid mandatory field"
	case MalformedTimestamp:
		status, code, message = 400, 1, "Invalid field format"
	case MalformedBody, RepeatedHeader:
		status, code, message = 400, 0, "Bad request"
	case BadSignature, WrongClientID, StaleTimestamp:
		status, code, message = 401, 0, "Unauthorized"
	case MissingToken, UnknownToken:
		status, code, message = 401, 1, "Invalid token"
	case OrderNotFound:
		status, code, message = 404, 1, "Transaction not found"
		// Virtual account services name the bill instead.
		if service == "24" || service == "25" {
			code, message = 12, "Invalid bill or virtual account"
		}
	case WrongAmount:
		status, code, message = 404, 13, "Invalid amount"
	}
	return answer(service, status, code, message, nil)
}

func answer(service string, status, code int, message string, fields map[string]any) Response {
	body := maps.Clone(fields)
	if body == nil {
		body = map[string]any{}
	}
	body["responseCode"] = strconv.Itoa(status) + service + fmt.Sprintf("%02d", code)
	body["responseMessage"] = message
	text, err := json.Marshal(body)
	if err != nil {
		// Only fields can hold something that is not JSON.
		return Reject(service, Internal)
	}
	header := http.Header{}
	header.Set("Content-Type", "application/json")
	header.Set("X-TIMESTAMP", Timestamp(time.Now()))
	return Response{Status: status, Header: header, Body: text}
}
