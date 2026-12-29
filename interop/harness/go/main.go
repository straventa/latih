// Verifies each callback of cases.tsv with the Go library.
// Usage: go run . <folder>
package main

import (
	"encoding/base64"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"

	latih "github.com/straventa/latih/go"
)

func read(path string) string {
	data, err := os.ReadFile(path)
	if err != nil {
		panic(err)
	}
	return strings.TrimSpace(string(data))
}

func decode(text string) []byte {
	data, err := base64.StdEncoding.DecodeString(text)
	if err != nil {
		panic(err)
	}
	return data
}

func main() {
	dir := os.Args[1]
	rsa, err := latih.NewRSAVerifier(read(filepath.Join(dir, "provider_public.pem")), "")
	if err != nil {
		panic(err)
	}
	hmac, err := latih.NewHMACVerifier(read(filepath.Join(dir, "client_secret")), "")
	if err != nil {
		panic(err)
	}
	for _, line := range strings.Split(read(filepath.Join(dir, "cases.tsv")), "\n") {
		field := strings.Split(line, "\t")
		name, mode, path := field[0], field[1], field[2]
		header := http.Header{}
		for _, h := range strings.Split(string(decode(field[3])), "\n") {
			key, value, _ := strings.Cut(h, ": ")
			header.Add(key, value)
		}
		verifier := rsa
		if mode == "hmac" {
			verifier = hmac
		}
		result := "ok"
		callback := latih.Callback{Method: "POST", Path: path, Header: header, Body: decode(field[4])}
		if _, err := verifier.Verify(callback); err != nil {
			result = "refused"
		}
		fmt.Printf("%s\t%s\n", name, result)
	}
}
