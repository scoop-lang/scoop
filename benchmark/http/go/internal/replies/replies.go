package replies

import (
	"bytes"
	"net/http"
	"strconv"
)

const Date = "Thu, 01 Jan 2026 00:00:00 GMT"
const TextType = "text/plain; charset=utf-8"
const BinaryType = "application/octet-stream"

var Small = bytes.Repeat([]byte{'x'}, 1024)
var Large = bytes.Repeat([]byte{'x'}, 65536)
var Plaintext = []byte("Hello, World!")

type Message struct {
	Message string `json:"message"`
	ID      int    `json:"id"`
	OK      bool   `json:"ok"`
}

func Write(w http.ResponseWriter, body []byte, contentType string) {
	w.Header().Set("Date", Date)
	w.Header().Set("Content-Type", contentType)
	w.Header().Set("Content-Length", strconv.Itoa(len(body)))
	w.WriteHeader(http.StatusOK)
	_, _ = w.Write(body)
}
