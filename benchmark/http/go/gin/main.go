package main

import (
	"fmt"
	"net"
	"net/http"
	"os"
	"runtime"
	"strconv"
	"time"

	"github.com/gin-gonic/gin"
	"scoop-http-benchmark/internal/replies"
)

func main() {
	workers, err := strconv.Atoi(os.Args[1])
	if err != nil || workers < 1 {
		panic("workers must be a positive integer")
	}
	runtime.GOMAXPROCS(workers)
	gin.SetMode(gin.ReleaseMode)
	router := gin.New()
	data := func(body []byte, contentType string) gin.HandlerFunc {
		return func(c *gin.Context) {
			c.Header("Date", replies.Date)
			c.Header("Content-Length", strconv.Itoa(len(body)))
			c.Data(http.StatusOK, contentType, body)
		}
	}
	for _, route := range []struct {
		path     string
		body     []byte
		typeName string
	}{
		{"/plaintext", replies.Plaintext, replies.TextType},
		{"/small", replies.Small, replies.BinaryType},
		{"/large", replies.Large, replies.BinaryType},
	} {
		router.GET(route.path, data(route.body, route.typeName))
		router.HEAD(route.path, data(route.body, route.typeName))
	}
	router.GET("/json", func(c *gin.Context) {
		c.Header("Date", replies.Date)
		c.Header("Content-Type", "application/json")
		c.JSON(http.StatusOK, replies.Message{Message: "Hello, World!", ID: 42, OK: true})
	})
	router.POST("/echo", func(c *gin.Context) {
		c.Request.Body = http.MaxBytesReader(c.Writer, c.Request.Body, 2097152)
		body, err := c.GetRawData()
		if err != nil {
			c.String(http.StatusBadRequest, "%s", err.Error())
			return
		}
		data(body, replies.BinaryType)(c)
	})
	listener, err := net.Listen("tcp", "127.0.0.1:"+os.Args[2])
	if err != nil {
		panic(err)
	}
	fmt.Println("READY")
	server := &http.Server{
		Handler: router, ReadHeaderTimeout: 10 * time.Second, IdleTimeout: 60 * time.Second,
		ReadTimeout: 30 * time.Second, WriteTimeout: 30 * time.Second,
	}
	if err := server.Serve(listener); err != nil && err != http.ErrServerClosed {
		panic(err)
	}
}
