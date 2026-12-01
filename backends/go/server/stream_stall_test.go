// SPDX-License-Identifier: Apache-2.0

package server_test

import (
	"context"
	"encoding/json"
	"fmt"
	"net"
	"net/http/httptest"
	"os"
	"path/filepath"
	"strings"
	"sync/atomic"
	"syscall"
	"testing"
	"time"

	"github.com/Super-Solution/super-router/backends/go/contracts"
	"github.com/Super-Solution/super-router/backends/go/router"
	"github.com/Super-Solution/super-router/backends/go/server"
	"github.com/Super-Solution/super-router/backends/go/store/memory"
)

// flood answers with more event bytes than the socket buffers hold: control characters grow sixfold in JSON.
type flood struct{ running atomic.Int64 }

func (f *flood) Invoke(ctx context.Context, _ contracts.Invocation, _ contracts.Offering, emit func(contracts.ProviderEvent) error) error {
	f.running.Add(1)
	defer f.running.Add(-1)
	chunk := strings.Repeat("\x01", 8192)
	for i := 0; i < 100 && ctx.Err() == nil; i++ {
		if err := emit(contracts.ProviderEvent{Type: "delta", Text: chunk}); err != nil {
			return err
		}
	}
	return &contracts.ProviderError{Code: "upstream_failed"}
}

// A client that keeps the connection open but never reads must not hold the provider call for as long as it likes:
// the write that is not taken ends the stream after StreamStall.
func TestStalledReaderIsCutOff(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "conformance", "dataplane.v1.json"))
	if err != nil {
		t.Fatal(err)
	}
	var data struct {
		Services map[string]json.RawMessage `json:"services"`
	}
	if err := json.Unmarshal(raw, &data); err != nil {
		t.Fatal(err)
	}
	service, err := contracts.ParseService(data.Services["chat"])
	if err != nil {
		t.Fatal(err)
	}
	store := memory.New(nil)
	ctx := context.Background()
	if _, err := store.Publish(ctx, owner, service, "", nil); err != nil {
		t.Fatal(err)
	}
	if _, err := store.Grant(ctx, owner, "customer_sale", "credit:demo", "100000", "g1", nil); err != nil {
		t.Fatal(err)
	}
	fl := &flood{}
	rt, err := router.New(store, map[string]contracts.Provider{"ok": fl}, digestKey)
	if err != nil {
		t.Fatal(err)
	}
	handler, err := server.Handler(server.Options{
		Router: rt, Store: store, StreamStall: 500 * time.Millisecond,
		Auth: server.StaticKeys([]server.Key{{Secret: "owner-key", Principal: owner}}),
	})
	if err != nil {
		t.Fatal(err)
	}
	srv := httptest.NewServer(handler)
	t.Cleanup(srv.Close)

	// A small receive buffer, and no reads at all.
	dialer := net.Dialer{Control: func(_, _ string, c syscall.RawConn) error {
		return c.Control(func(fd uintptr) { _ = syscall.SetsockoptInt(int(fd), syscall.SOL_SOCKET, syscall.SO_RCVBUF, 4096) })
	}}
	conn, err := dialer.Dial("tcp", strings.TrimPrefix(srv.URL, "http://"))
	if err != nil {
		t.Fatal(err)
	}
	t.Cleanup(func() { conn.Close() })
	payload := fmt.Sprintf(body, `,"stream":true`)
	fmt.Fprintf(conn, "POST /v1/inferences HTTP/1.1\r\nHost: x\r\nAuthorization: Bearer owner-key\r\nIdempotency-Key: stall1\r\nContent-Type: application/json\r\nContent-Length: %d\r\n\r\n%s", len(payload), payload)

	// It is held while the client could still catch up, and let go of once it has not for StreamStall.
	deadline := time.Now().Add(5 * time.Second)
	for fl.running.Load() == 0 && time.Now().Before(deadline) {
		time.Sleep(10 * time.Millisecond)
	}
	if fl.running.Load() == 0 {
		t.Fatal("the provider never started")
	}
	for fl.running.Load() != 0 && time.Now().Before(deadline) {
		time.Sleep(20 * time.Millisecond)
	}
	if fl.running.Load() != 0 {
		t.Fatal("a client that stopped reading still holds the provider call; the stream should have been cut after StreamStall")
	}
	id := findRequest(t, &fixture{srv: srv, store: store})
	rec, _ := store.Get(ctx, owner, id)
	if rec.Billing == "released" || rec.Billing == "settled" {
		t.Fatalf("a cut stream is uncertain output, not %q", rec.Billing)
	}
}
