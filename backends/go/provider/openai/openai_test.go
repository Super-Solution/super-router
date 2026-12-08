// SPDX-License-Identifier: Apache-2.0

package openai_test

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"net/http"
	"net/http/httptest"
	"reflect"
	"strings"
	"testing"

	"github.com/Super-Solution/super-router/backends/go/contracts"
	"github.com/Super-Solution/super-router/backends/go/internal/providertest"
	"github.com/Super-Solution/super-router/backends/go/provider/openai"
)

func invocation() contracts.Invocation {
	in := contracts.Invocation{Service: "s", CustomerID: "c", PayerMode: "developer"}
	in.Input.Messages = []contracts.Message{{Role: "user", Content: "hi"}}
	in.Limits.MaxOutputTokens = 16
	return in
}

func run(t *testing.T, handler http.HandlerFunc, key string, in contracts.Invocation) ([]contracts.ProviderEvent, error) {
	t.Helper()
	srv := httptest.NewServer(handler)
	defer srv.Close()
	p := openai.New(func() string { return key }, openai.WithBaseURL(srv.URL))
	var events []contracts.ProviderEvent
	err := p.Invoke(context.Background(), in, contracts.Offering{UpstreamModel: "gpt-test"}, func(e contracts.ProviderEvent) error {
		events = append(events, e)
		return nil
	})
	return events, err
}

func stream(frames ...string) http.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) {
		w.Header().Set("Content-Type", "text/event-stream")
		for _, f := range frames {
			fmt.Fprint(w, f)
		}
	}
}

func frame(data string) string { return "event: x\ndata: " + data + "\n\n" }

func code(err error) (definitive, retryable bool, code string) {
	var pe *contracts.ProviderError
	if !errors.As(err, &pe) {
		return false, false, fmt.Sprint(err)
	}
	return pe.Definitive, pe.Retryable, pe.Code
}

func TestStreamsTextAndNormalisesUsage(t *testing.T) {
	var got struct{ auth, body string }
	events, err := run(t, func(w http.ResponseWriter, r *http.Request) {
		b, _ := io.ReadAll(r.Body)
		got.auth, got.body = r.Header.Get("Authorization"), string(b)
		stream(
			frame(`{"type":"response.output_text.delta","delta":"Hel"}`),
			frame(`{"type":"response.output_text.delta","delta":"lo"}`),
			frame(`{"type":"response.completed","response":{"id":"resp_1","usage":{"input_tokens":100,"output_tokens":7,"input_tokens_details":{"cached_tokens":30,"cache_write_tokens":10}}}}`),
		)(w, r)
	}, "sk-test", invocation())
	if err != nil {
		t.Fatal(err)
	}
	if got.auth != "Bearer sk-test" || !strings.Contains(got.body, `"model":"gpt-test"`) || !strings.Contains(got.body, `"store":false`) || !strings.Contains(got.body, `"max_output_tokens":16`) {
		t.Fatalf("request %q %q", got.auth, got.body)
	}
	if len(events) != 4 || events[0].Text != "Hel" || events[1].Text != "lo" {
		t.Fatalf("%+v", events)
	}
	u := events[2]
	if u.Type != "usage" || u.UpstreamID != "resp_1" || !reflect.DeepEqual(u.Usage, contracts.Meters{Input: 60, Cached: 30, CacheWrite: 10, Output: 7}) {
		t.Fatalf("usage %+v", u)
	}
	if events[3].Type != "done" || events[3].Completion != "succeeded" {
		t.Fatalf("%+v", events[3])
	}
}

func TestIncompleteIsPartial(t *testing.T) {
	events, err := run(t, stream(frame(`{"type":"response.incomplete","response":{"id":"r","usage":{"input_tokens":1,"output_tokens":2}}}`)), "k", invocation())
	if err != nil || events[len(events)-1].Completion != "partial" {
		t.Fatalf("%v %+v", err, events)
	}
}

func TestFailures(t *testing.T) {
	status := func(n int) http.HandlerFunc {
		return func(w http.ResponseWriter, r *http.Request) { w.WriteHeader(n) }
	}
	task := invocation()
	task.Input.Task = &contracts.Task{Kind: "image", Prompt: "x"}
	cases := []struct {
		name              string
		handler           http.HandlerFunc
		key               string
		in                contracts.Invocation
		definitive, retry bool
		code              string
	}{
		{"rate limited", status(429), "k", invocation(), true, true, "rate_limited"},
		{"unauthorized", status(401), "k", invocation(), true, true, "credentials_rejected"},
		{"server error is unknown", status(500), "k", invocation(), false, false, "upstream_http_500"},
		{"redirect is refused", func(w http.ResponseWriter, r *http.Request) { http.Redirect(w, r, "http://127.0.0.1:1/", 302) }, "k", invocation(), false, false, "upstream_http_302"},
		{"no credentials", status(200), "", invocation(), true, false, "credentials_missing"},
		{"tasks unsupported", status(200), "k", task, true, false, "unsupported_task"},
		{"truncated stream", stream(frame(`{"type":"response.output_text.delta","delta":"a"}`)), "k", invocation(), false, false, "stream_interrupted"},
		{"unterminated frame is dropped", stream(`data: {"type":"response.completed"}`), "k", invocation(), false, false, "stream_interrupted"},
		{"bad event json", stream(frame(`not json`)), "k", invocation(), false, false, "invalid_upstream_event"},
		{"completed without usage", stream(frame(`{"type":"response.completed","response":{"id":"r"}}`)), "k", invocation(), false, false, "usage_unknown"},
		{"usage without counters is not free", stream(frame(`{"type":"response.completed","response":{"id":"r","usage":{}}}`)), "k", invocation(), false, false, "invalid_usage"},
		{"usage without output", stream(frame(`{"type":"response.completed","response":{"id":"r","usage":{"input_tokens":3}}}`)), "k", invocation(), false, false, "invalid_usage"},
		{"fractional counter", stream(frame(`{"type":"response.completed","response":{"id":"r","usage":{"input_tokens":3.5,"output_tokens":1}}}`)), "k", invocation(), false, false, "invalid_upstream_event"},
		{"negative input after cache", stream(frame(`{"type":"response.completed","response":{"id":"r","usage":{"input_tokens":1,"output_tokens":1,"input_tokens_details":{"cached_tokens":5}}}}`)), "k", invocation(), false, false, "invalid_usage"},
		{"upstream error event", stream(frame(`{"type":"error"}`)), "k", invocation(), false, false, "upstream_incomplete"},
	}
	for _, c := range cases {
		t.Run(c.name, func(t *testing.T) {
			_, err := run(t, c.handler, c.key, c.in)
			d, r, got := code(err)
			if d != c.definitive || r != c.retry || got != c.code {
				t.Fatalf("definitive=%v retryable=%v code=%s, want %v %v %s", d, r, got, c.definitive, c.retry, c.code)
			}
		})
	}
}

func TestStopsWhenTheCallerStops(t *testing.T) {
	boom := errors.New("client went away")
	srv := httptest.NewServer(stream(frame(`{"type":"response.output_text.delta","delta":"a"}`), frame(`{"type":"response.output_text.delta","delta":"b"}`)))
	defer srv.Close()
	p := openai.New(func() string { return "k" }, openai.WithBaseURL(srv.URL))
	n := 0
	err := p.Invoke(context.Background(), invocation(), contracts.Offering{}, func(contracts.ProviderEvent) error { n++; return boom })
	if err == nil || n != 1 {
		t.Fatalf("emitted %d events, err %v", n, err)
	}
	if d, _, _ := code(err); d {
		t.Fatal("a stop after output must not be definitive")
	}
}

func TestCancelledContext(t *testing.T) {
	srv := httptest.NewServer(func() http.HandlerFunc {
		return func(w http.ResponseWriter, r *http.Request) { <-r.Context().Done() }
	}())
	defer srv.Close()
	ctx, cancel := context.WithCancel(context.Background())
	cancel()
	p := openai.New(func() string { return "k" }, openai.WithBaseURL(srv.URL))
	err := p.Invoke(ctx, invocation(), contracts.Offering{}, func(contracts.ProviderEvent) error { return nil })
	if d, _, c := code(err); d || c != "transport_unknown" {
		t.Fatalf("definitive=%v code=%s", d, c)
	}
}

func TestToolsConformance(t *testing.T) {
	providertest.Run(t, "openai", func(base string) contracts.Provider {
		return openai.New(func() string { return "test-key" }, openai.WithBaseURL(base))
	})
}

func TestRefusalsConformance(t *testing.T) {
	providertest.RunRefusals(t, func(base string) contracts.Provider {
		return openai.New(func() string { return "test-key" }, openai.WithBaseURL(base))
	})
}

func TestARetryAfterOnARefusalIsCarriedInMilliseconds(t *testing.T) {
	for _, c := range []struct {
		status int
		header string
		want   int64
	}{
		{429, "12", 12_000},
		{429, "1.5", 1_500},
		{503, "30", 30_000},
		{429, "Wed, 21 Oct 2026 07:28:00 GMT", 0},
		{429, "", 0},
	} {
		handler := func(w http.ResponseWriter, r *http.Request) {
			if c.header != "" {
				w.Header().Set("Retry-After", c.header)
			}
			w.WriteHeader(c.status)
		}
		_, err := run(t, handler, "k", invocation())
		pe, ok := err.(*contracts.ProviderError)
		if !ok {
			t.Fatalf("%d %q: not a provider error: %v", c.status, c.header, err)
		}
		if pe.RetryAfterMs != c.want {
			t.Errorf("%d %q: RetryAfterMs %d, want %d", c.status, c.header, pe.RetryAfterMs, c.want)
		}
	}
}

func TestReasoningEffortIsWrittenOnlyWhenAsked(t *testing.T) {
	var bodies []map[string]any
	srv := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, r *http.Request) {
		var b map[string]any
		_ = json.NewDecoder(r.Body).Decode(&b)
		bodies = append(bodies, b)
		w.WriteHeader(400)
	}))
	defer srv.Close()
	p := openai.New(func() string { return "k" }, openai.WithBaseURL(srv.URL))
	offering := contracts.Offering{UpstreamModel: "gpt-test", Reasoning: &contracts.ReasoningCapability{Levels: []string{"high"}, Wire: "openai.reasoning.effort"}}
	in := invocation()
	in.Reasoning = &contracts.Reasoning{Effort: "high"}
	noop := func(contracts.ProviderEvent) error { return nil }
	_ = p.Invoke(context.Background(), in, offering, noop)
	_ = p.Invoke(context.Background(), invocation(), offering, noop)
	if len(bodies) != 2 || !reflect.DeepEqual(bodies[0]["reasoning"], map[string]any{"effort": "high"}) {
		t.Fatalf("%v", bodies)
	}
	if _, ok := bodies[1]["reasoning"]; ok {
		t.Fatalf("reasoning sent without being asked: %v", bodies[1])
	}
	offering.Reasoning.Wire = "anthropic.output_config.effort"
	err := p.Invoke(context.Background(), in, offering, noop)
	if d, _, c := code(err); !d || c != "unsupported_capability" || len(bodies) != 2 {
		t.Fatalf("%v", err)
	}
}
