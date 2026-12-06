package main

import (
	"encoding/json"
	"fmt"
	"io"
	"net"
	"net/http"
	"os"
	"runtime"
	"strconv"
	"time"

	"scoop-http-benchmark/internal/replies"
)

func main() {
	workers, err := strconv.Atoi(os.Args[1])
	if err != nil || workers < 1 {
		panic("workers must be a positive integer")
	}
	runtime.GOMAXPROCS(workers)
	mux := http.NewServeMux()
	mux.HandleFunc("GET /plaintext", func(w http.ResponseWriter, r *http.Request) {
		replies.Write(w, replies.Plaintext, replies.TextType)
	})
	mux.HandleFunc("GET /small", func(w http.ResponseWriter, r *http.Request) {
		replies.Write(w, replies.Small, replies.BinaryType)
	})
	mux.HandleFunc("GET /large", func(w http.ResponseWriter, r *http.Request) {
		replies.Write(w, replies.Large, replies.BinaryType)
	})
	mux.HandleFunc("GET /json", func(w http.ResponseWriter, r *http.Request) {
		body, err := json.Marshal(replies.Message{Message: "Hello, World!", ID: 42, OK: true})
		if err != nil {
			http.Error(w, err.Error(), http.StatusInternalServerError)
			return
		}
		replies.Write(w, body, "application/json")
	})
	mux.HandleFunc("POST /echo", func(w http.ResponseWriter, r *http.Request) {
		body, err := io.ReadAll(http.MaxBytesReader(w, r.Body, 2097152))
		if err != nil {
			http.Error(w, err.Error(), http.StatusBadRequest)
			return
		}
		replies.Write(w, body, replies.BinaryType)
	})
	listener, err := net.Listen("tcp", "127.0.0.1:"+os.Args[2])
	if err != nil {
		panic(err)
	}
	fmt.Println("READY")
	server := &http.Server{
		Handler: mux, ReadHeaderTimeout: 10 * time.Second, IdleTimeout: 60 * time.Second,
		ReadTimeout: 30 * time.Second, WriteTimeout: 30 * time.Second,
	}
	if err := server.Serve(listener); err != nil && err != http.ErrServerClosed {
		panic(err)
	}
}
