// SPDX-License-Identifier: Apache-2.0

package server_test

import (
	"context"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"os"
	"path/filepath"
	"reflect"
	"strings"
	"testing"
	"time"

	"github.com/Super-Solution/super-router/backends/go/contracts"
	"github.com/Super-Solution/super-router/backends/go/provider/openai"
	"github.com/Super-Solution/super-router/backends/go/router"
	"github.com/Super-Solution/super-router/backends/go/routing"
	"github.com/Super-Solution/super-router/backends/go/server"
	"github.com/Super-Solution/super-router/backends/go/store/memory"
)

func reasoningFixture(t *testing.T, edit func(*contracts.Service), providers map[string]contracts.Provider, opts ...router.Option) *fixture {
	t.Helper()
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
	edit(&service)
	store := memory.New(nil)
	ctx := context.Background()
	if _, err := store.Publish(ctx, owner, service, "", nil); err != nil {
		t.Fatal(err)
	}
	if _, err := store.Grant(ctx, owner, "customer_sale", "credit:demo", "100000", "g1", nil); err != nil {
		t.Fatal(err)
	}
	mock := router.NewMockProvider("success")
	if providers == nil {
		providers = map[string]contracts.Provider{"ok": mock}
	}
	rt, err := router.New(store, providers, digestKey, opts...)
	if err != nil {
		t.Fatal(err)
	}
	handler, err := server.Handler(server.Options{Router: rt, Store: store, Auth: server.StaticKeys([]server.Key{{Secret: "owner-key", Principal: owner}})})
	if err != nil {
		t.Fatal(err)
	}
	srv := httptest.NewServer(handler)
	t.Cleanup(srv.Close)
	return &fixture{srv, store, mock}
}

func capability(wire string, levels ...string) *contracts.ReasoningCapability {
	return &contracts.ReasoningCapability{Levels: levels, Wire: wire}
}

func TestReasoningEffortNotAcceptedIs422WithMessage(t *testing.T) {
	f := reasoningFixture(t, func(s *contracts.Service) {
		s.Offerings[0].Reasoning = capability("openai.reasoning.effort", "low", "medium", "high")
	}, nil)
	res := f.do(t, "POST", "/v1/inferences", "owner-key", "k1", strings.Replace(body, "%s", `,"reasoning":{"effort":"xhigh"}`, 1))
	if res.StatusCode != 422 {
		t.Fatalf("status %d", res.StatusCode)
	}
	e := decode(t, res)["error"].(map[string]any)
	if e["code"] != "unsupported_capability" || !strings.Contains(e["message"].(string), `"xhigh"`) {
		t.Fatalf("%v", e)
	}
	ok := f.do(t, "POST", "/v1/inferences", "owner-key", "k2", strings.Replace(body, "%s", `,"reasoning":{"effort":"high"}`, 1))
	if ok.StatusCode != 200 {
		t.Fatalf("status %d", ok.StatusCode)
	}
	unknown := f.do(t, "POST", "/v1/inferences", "owner-key", "k3", strings.Replace(body, "%s", `,"reasoning":{"effort":"max"}`, 1))
	if unknown.StatusCode != 400 || errorCode(t, unknown) != "invalid_request" {
		t.Fatalf("status %d", unknown.StatusCode)
	}
	if f.mock.Calls() != 1 {
		t.Fatalf("provider called %d times", f.mock.Calls())
	}
}

func TestReasoningWireNotServedIs422BeforeAnyCall(t *testing.T) {
	calls := 0
	upstream := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) { calls++ }))
	t.Cleanup(upstream.Close)
	p := openai.New(func() string { return "k" }, openai.WithBaseURL(upstream.URL))
	f := reasoningFixture(t, func(s *contracts.Service) {
		s.Offerings[0].Reasoning = capability("anthropic.output_config.effort", "high")
	}, map[string]contracts.Provider{"ok": p})
	res := f.do(t, "POST", "/v1/inferences", "owner-key", "k1", strings.Replace(body, "%s", `,"reasoning":{"effort":"high"}`, 1))
	if res.StatusCode != 422 || errorCode(t, res) != "unsupported_capability" {
		t.Fatalf("status %d", res.StatusCode)
	}
	if calls != 0 {
		t.Fatalf("upstream called %d times", calls)
	}
	balance := decode(t, f.do(t, "GET", "/v1/admin/balance", "owner-key", "", ""))
	if row := balance["data"].([]any)[0].(map[string]any); row["held"] != "0" {
		t.Fatalf("%v", balance)
	}
}

func TestServicesListSharedReasoningLevels(t *testing.T) {
	list := func(edit func(*contracts.Service)) map[string]any {
		f := reasoningFixture(t, edit, nil)
		out := decode(t, f.do(t, "GET", "/v1/services", "owner-key", "", ""))
		return out["data"].([]any)[0].(map[string]any)
	}
	two := func(s *contracts.Service, second *contracts.ReasoningCapability) {
		b := s.Offerings[0]
		b.ID = "b"
		b.Reasoning = second
		s.Offerings[0].Reasoning = capability("openai.reasoning.effort", "low", "medium", "high")
		s.Offerings = append(s.Offerings, b)
	}
	got := list(func(s *contracts.Service) {
		two(s, capability("anthropic.output_config.effort", "xhigh", "high", "medium"))
		off := s.Offerings[0]
		off.ID = "c"
		off.Enabled = false
		off.Reasoning = nil
		s.Offerings = append(s.Offerings, off)
	})
	if want := map[string]any{"levels": []any{"medium", "high"}}; !reflect.DeepEqual(got["reasoning"], want) {
		t.Fatalf("%v", got["reasoning"])
	}
	if got := list(func(s *contracts.Service) { two(s, nil) }); got["reasoning"] != nil {
		t.Fatalf("%v", got["reasoning"])
	}
}

func TestReasoningAndReasoningEffortAreExclusive(t *testing.T) {
	f := reasoningFixture(t, func(s *contracts.Service) {
		s.Offerings[0].Reasoning = capability("openai.reasoning.effort", "low", "medium", "high")
	}, nil)
	both := f.do(t, "POST", "/v1/inferences", "owner-key", "k1", strings.Replace(body, "%s", `,"reasoning":{"effort":"high"},"reasoning_effort":"high"`, 1))
	if both.StatusCode != 400 || errorCode(t, both) != "invalid_request" {
		t.Fatalf("status %d", both.StatusCode)
	}
	if f.mock.Calls() != 0 {
		t.Fatalf("provider called %d times", f.mock.Calls())
	}
}

// samplingMock carries the sampling controls, so the capability filter lets temperature and top_p through.
type samplingMock struct{ *router.MockProvider }

func (samplingMock) Capabilities() contracts.ProviderCapabilities {
	return contracts.ProviderCapabilities{Temperature: true, TopP: true}
}

func TestThinkingSamplingLimitsExcludeTheAnthropicWireAndFallBack(t *testing.T) {
	thinking, other := samplingMock{router.NewMockProvider("success")}, samplingMock{router.NewMockProvider("success")}
	f := reasoningFixture(t, func(s *contracts.Service) {
		second := s.Offerings[0]
		second.ID, second.Provider = "b", "other"
		second.Price.Input, second.Price.Output = "9", "9"
		second.Reasoning = capability("openai.reasoning.effort", "high")
		s.Offerings[0].Provider = "thinking"
		s.Offerings[0].Reasoning = capability("anthropic.output_config.effort", "high")
		s.Offerings = append(s.Offerings, second)
	}, map[string]contracts.Provider{"thinking": thinking, "other": other})
	for i, extra := range []string{
		`,"reasoning":{"effort":"high"},"sampling":{"temperature":0.2}`, // excluded: the other offering serves
		`,"reasoning":{"effort":"high"},"sampling":{"top_p":0.5}`,       // excluded: the other offering serves
		`,"reasoning":{"effort":"high"},"sampling":{"top_p":0.95}`,      // allowed: the cheaper thinking offering serves
		`,"sampling":{"temperature":0.2}`,                               // no effort, no thinking: not restricted
	} {
		res := f.do(t, "POST", "/v1/inferences", "owner-key", "k"+string(rune('a'+i)), strings.Replace(body, "%s", extra, 1))
		if res.StatusCode != 200 {
			t.Fatalf("%s: status %d", extra, res.StatusCode)
		}
	}
	if thinking.Calls() != 2 || other.Calls() != 2 {
		t.Fatalf("thinking %d, other %d", thinking.Calls(), other.Calls())
	}
}

func TestThinkingSamplingLimitsWithNothingLeftIs422NamingTheParameter(t *testing.T) {
	mock := samplingMock{router.NewMockProvider("success")}
	f := reasoningFixture(t, func(s *contracts.Service) {
		s.Offerings[0].Reasoning = capability("anthropic.output_config.effort", "low")
	}, map[string]contracts.Provider{"ok": mock})
	for key, c := range map[string]struct{ extra, want string }{
		"k1": {`,"reasoning":{"effort":"low"},"sampling":{"temperature":1,"top_p":0.5}`, `sampling parameter "temperature" is not supported with reasoning effort "low"`},
		"k2": {`,"reasoning":{"effort":"low"},"sampling":{"top_p":0.94}`, `sampling parameter "top_p" below 0.95 is not supported with reasoning effort "low"`},
	} {
		res := f.do(t, "POST", "/v1/inferences", "owner-key", key, strings.Replace(body, "%s", c.extra, 1))
		if res.StatusCode != 422 {
			t.Fatalf("status %d", res.StatusCode)
		}
		e := decode(t, res)["error"].(map[string]any)
		if e["code"] != "unsupported_capability" || !strings.HasPrefix(e["message"].(string), c.want) {
			t.Fatalf("%v", e)
		}
	}
	if mock.Calls() != 0 {
		t.Fatalf("provider called %d times", mock.Calls())
	}
	balance := decode(t, f.do(t, "GET", "/v1/admin/balance", "owner-key", "", ""))
	if row := balance["data"].([]any)[0].(map[string]any); row["held"] != "0" {
		t.Fatalf("%v", balance)
	}
}

func rejects(params ...string) *[]string { return &params }

func TestRejectsSkipAnOfferingWithOrWithoutAnEffort(t *testing.T) {
	strict, loose := samplingMock{router.NewMockProvider("success")}, samplingMock{router.NewMockProvider("success")}
	f := reasoningFixture(t, func(s *contracts.Service) {
		second := s.Offerings[0]
		second.ID, second.Provider = "b", "loose"
		second.Price.Input, second.Price.Output = "9", "9"
		second.Reasoning = capability("openai.reasoning.effort", "high")
		s.Offerings[0].Provider = "strict"
		s.Offerings[0].Reasoning = capability("openai.reasoning.effort", "high")
		s.Offerings[0].Rejects = rejects("temperature")
		s.Offerings = append(s.Offerings, second)
	}, map[string]contracts.Provider{"strict": strict, "loose": loose})
	for i, extra := range []string{
		`,"sampling":{"temperature":0.2}`,                               // refused: the other offering serves
		`,"reasoning":{"effort":"high"},"sampling":{"temperature":0.2}`, // with an effort too
		`,"sampling":{"top_p":0.5}`,                                     // not listed: the cheaper offering serves
		``,
	} {
		res := f.do(t, "POST", "/v1/inferences", "owner-key", "k"+string(rune('a'+i)), strings.Replace(body, "%s", extra, 1))
		if res.StatusCode != 200 {
			t.Fatalf("%s: status %d", extra, res.StatusCode)
		}
	}
	if strict.Calls() != 2 || loose.Calls() != 2 {
		t.Fatalf("strict %d, loose %d", strict.Calls(), loose.Calls())
	}
}

func TestRejectsWithNothingLeftIs422UnsupportedParameterAheadOfCapability(t *testing.T) {
	mock := samplingMock{router.NewMockProvider("success")}
	f := reasoningFixture(t, func(s *contracts.Service) {
		second := s.Offerings[0]
		second.ID = "b"
		second.Reasoning = capability("anthropic.output_config.effort", "high")
		s.Offerings[0].Reasoning = capability("anthropic.output_config.effort", "high")
		s.Offerings[0].Rejects = rejects("top_p", "temperature")
		s.Offerings = append(s.Offerings, second)
	}, map[string]contracts.Provider{"ok": mock})
	// a refuses both controls (top_p is listed first, so it is named); b conflicts with thinking.
	res := f.do(t, "POST", "/v1/inferences", "owner-key", "k1", strings.Replace(body, "%s", `,"reasoning":{"effort":"high"},"sampling":{"temperature":1,"top_p":0.5}`, 1))
	if res.StatusCode != 422 {
		t.Fatalf("status %d", res.StatusCode)
	}
	e := decode(t, res)["error"].(map[string]any)
	if e["code"] != "unsupported_parameter" || !reflect.DeepEqual(e["details"], map[string]any{"parameter": "top_p"}) || !strings.Contains(e["message"].(string), `"top_p"`) {
		t.Fatalf("%v", e)
	}
	if mock.Calls() != 0 {
		t.Fatalf("provider called %d times", mock.Calls())
	}
	// top_p 0.96 is allowed under thinking: a refuses it outright, b serves.
	ok := f.do(t, "POST", "/v1/inferences", "owner-key", "k2", strings.Replace(body, "%s", `,"reasoning":{"effort":"high"},"sampling":{"top_p":0.96}`, 1))
	if ok.StatusCode != 200 || mock.Calls() != 1 {
		t.Fatalf("status %d, calls %d", ok.StatusCode, mock.Calls())
	}
}

// toolsMock carries tools, so a forced tool choice reaches the routing filter instead of the capability refusal.
type toolsMock struct{ *router.MockProvider }

func (toolsMock) Capabilities() contracts.ProviderCapabilities {
	return contracts.ProviderCapabilities{Tools: true}
}

// withTools adds one declared tool and the given tool_choice (a JSON value) to the request input.
func withForcedTool(choice, extra string) string {
	input := `"content":"Hello"}],"tools":[{"name":"get","input_schema":{"type":"object"}}],"tool_choice":` + choice + `}`
	return strings.Replace(strings.Replace(body, `"content":"Hello"}]}`, input, 1), "%s", extra, 1)
}

func TestThinkingForcedToolChoiceExcludesTheAnthropicWireAndFallsBack(t *testing.T) {
	thinking, other := toolsMock{router.NewMockProvider("success")}, toolsMock{router.NewMockProvider("success")}
	f := reasoningFixture(t, func(s *contracts.Service) {
		second := s.Offerings[0]
		second.ID, second.Provider = "b", "other"
		second.Price.Input, second.Price.Output = "9", "9"
		second.Reasoning = capability("openai.reasoning.effort", "high")
		s.Offerings[0].Provider = "thinking"
		s.Offerings[0].Reasoning = capability("anthropic.output_config.effort", "high")
		s.Offerings = append(s.Offerings, second)
	}, map[string]contracts.Provider{"thinking": thinking, "other": other})
	effort := `,"reasoning":{"effort":"high"}`
	for i, payload := range []string{
		withForcedTool(`"required"`, effort),     // forced: the other offering serves
		withForcedTool(`{"name":"get"}`, effort), // a named tool is forced too
		withForcedTool(`"auto"`, effort),         // allowed: the cheaper thinking offering serves
		withForcedTool(`"none"`, effort),         // allowed
		withForcedTool(`"required"`, ""),         // no effort, no thinking: not restricted
	} {
		res := f.do(t, "POST", "/v1/inferences", "owner-key", "k"+string(rune('a'+i)), payload)
		if res.StatusCode != 200 {
			t.Fatalf("%s: status %d", payload, res.StatusCode)
		}
	}
	if thinking.Calls() != 3 || other.Calls() != 2 {
		t.Fatalf("thinking %d, other %d", thinking.Calls(), other.Calls())
	}
}

func TestThinkingForcedToolChoiceWithNothingLeftIs422(t *testing.T) {
	mock := toolsMock{router.NewMockProvider("success")}
	f := reasoningFixture(t, func(s *contracts.Service) {
		s.Offerings[0].Reasoning = capability("anthropic.output_config.effort", "low")
	}, map[string]contracts.Provider{"ok": mock})
	for key, choice := range map[string]string{"k1": `"required"`, "k2": `{"name":"get"}`} {
		res := f.do(t, "POST", "/v1/inferences", "owner-key", key, withForcedTool(choice, `,"reasoning":{"effort":"low"}`))
		if res.StatusCode != 422 {
			t.Fatalf("status %d", res.StatusCode)
		}
		e := decode(t, res)["error"].(map[string]any)
		if e["code"] != "unsupported_capability" || !strings.HasPrefix(e["message"].(string), `a forced tool choice is not supported with reasoning effort "low"`) {
			t.Fatalf("%v", e)
		}
	}
	if mock.Calls() != 0 {
		t.Fatalf("provider called %d times", mock.Calls())
	}
	balance := decode(t, f.do(t, "GET", "/v1/admin/balance", "owner-key", "", ""))
	if row := balance["data"].([]any)[0].(map[string]any); row["held"] != "0" {
		t.Fatalf("%v", balance)
	}
}

// A wire its provider cannot write is a configuration error that no cooldown hides: the offering is refused even while
// the health book says to leave it alone and another offering could serve.
func TestReasoningWireNotServedIs422EvenWhileTheOfferingIsCooling(t *testing.T) {
	upstream := httptest.NewServer(http.HandlerFunc(func(w http.ResponseWriter, _ *http.Request) {}))
	t.Cleanup(upstream.Close)
	unserving := openai.New(func() string { return "k" }, openai.WithBaseURL(upstream.URL))
	serving := router.NewMockProvider("success")
	book := routing.NewHealthBook(routing.HealthPolicy{RateLimitedMs: 600000, MaxMs: 600000, ProbeLeaseMs: 30000})
	book.Failed("bad/a", contracts.FailureRateLimited, time.Now().UnixMilli())
	f := reasoningFixture(t, func(s *contracts.Service) {
		second := s.Offerings[0]
		second.ID, second.Provider = "b", "ok"
		second.Reasoning = capability("openai.reasoning.effort", "high")
		s.Offerings[0].Provider = "bad"
		s.Offerings[0].Reasoning = capability("anthropic.output_config.effort", "high")
		s.Offerings = append(s.Offerings, second)
	}, map[string]contracts.Provider{"bad": unserving, "ok": serving}, router.WithHealth(book))
	res := f.do(t, "POST", "/v1/inferences", "owner-key", "k1", strings.Replace(body, "%s", `,"reasoning":{"effort":"high"}`, 1))
	if res.StatusCode != 422 || errorCode(t, res) != "unsupported_capability" {
		t.Fatalf("status %d", res.StatusCode)
	}
	if serving.Calls() != 0 {
		t.Fatalf("provider called %d times", serving.Calls())
	}
	// Without an effort the cooling offering is skipped and the other serves.
	ok := f.do(t, "POST", "/v1/inferences", "owner-key", "k2", strings.Replace(body, "%s", "", 1))
	if ok.StatusCode != 200 || serving.Calls() != 1 {
		t.Fatalf("status %d, calls %d", ok.StatusCode, serving.Calls())
	}
}
