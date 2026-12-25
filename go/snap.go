// Package latihsnap verifies and signs SNAP BI requests and callbacks, with
// the Go standard library only.
//
// The string to sign:
//
//	token request                  clientId|X-TIMESTAMP
//	transaction with a token       METHOD:path:accessToken:hash:X-TIMESTAMP (HMAC-SHA512)
//	transaction without a token    METHOD:path:hash:X-TIMESTAMP (SHA256withRSA)
//
// hash is the lowercase hex SHA-256 of the minified body. X-SIGNATURE is
// Base64. Unofficial, not related to ASPI or any bank.
package latihsnap

// Reason says why a request is refused. Reject turns it into the answer.
type Reason string

func (r Reason) Error() string { return "latihsnap: " + string(r) }

// Reasons given by Verifier and TokenVerifier.
const (
	// No X-SIGNATURE, or an empty one.
	MissingSignature Reason = "the signature is missing or empty"
	// No X-TIMESTAMP, or an empty one.
	MissingTimestamp Reason = "the timestamp is missing or empty"
	// HMAC only: no "Authorization: Bearer" token.
	MissingToken Reason = "the bearer access token is missing"
	// Token requests only.
	WrongClientID Reason = "the client ID is not the expected one"
	// Token requests only: not ISO 8601 with an offset.
	MalformedTimestamp Reason = "the timestamp is not ISO 8601 with an offset"
	// Token requests only.
	StaleTimestamp Reason = "the timestamp is more than 5 minutes from now"
	// The body ends inside a JSON string.
	MalformedBody Reason = "the body is malformed"
	BadSignature  Reason = "the signature does not match"
	// A header that is read arrived more than once.
	RepeatedHeader Reason = "a signed header is repeated"
)

// Reasons for your own checks, after the signature is right.
const (
	// HMAC only: the access token was never issued, or has ended.
	UnknownToken  Reason = "the access token is not valid"
	OrderNotFound Reason = "no such order"
	// The amount or the currency is not that of the order.
	WrongAmount Reason = "the amount is not that of the order"
	Internal    Reason = "internal error"
)
