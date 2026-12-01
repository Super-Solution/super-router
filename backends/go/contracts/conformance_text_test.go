// SPDX-License-Identifier: Apache-2.0

package contracts

import (
	"encoding/json"
	"os"
	"path/filepath"
	"strings"
	"testing"
)

// TestTextConformance runs conformance/text.v1.json: raw JSON text, with the spellings a file of parsed values
// cannot carry (escapes, exponents, key case, lone surrogates).
func TestTextConformance(t *testing.T) {
	raw, err := os.ReadFile(filepath.Join("..", "..", "..", "conformance", "text.v1.json"))
	if err != nil {
		t.Fatal(err)
	}
	var data struct {
		Invocation []textCase `json:"invocation"`
		Service    []textCase `json:"service"`
	}
	if err := json.Unmarshal(raw, &data); err != nil {
		t.Fatal(err)
	}
	if len(data.Invocation) < 30 || len(data.Service) < 7 {
		t.Fatalf("only %d invocation and %d service cases", len(data.Invocation), len(data.Service))
	}
	for _, c := range data.Invocation {
		in, err := ParseInvocation([]byte(c.Text))
		if (err == nil) != c.Expect.Ok {
			t.Errorf("%s: error %v, want ok=%v", c.Name, err, c.Expect.Ok)
			continue
		}
		if err != nil {
			continue
		}
		if c.Expect.Canonical != "" {
			if got, _ := Canonical(in); !strings.Contains(got, c.Expect.Canonical) {
				t.Errorf("%s: canonical %s lacks %s", c.Name, got, c.Expect.Canonical)
			}
		}
		if c.Expect.TimeoutMs != nil && in.Limits.TimeoutMs != *c.Expect.TimeoutMs {
			t.Errorf("%s: timeout_ms %d, want %d", c.Name, in.Limits.TimeoutMs, *c.Expect.TimeoutMs)
		}
		if c.Expect.MaxOutput != nil && in.Limits.MaxOutputTokens != *c.Expect.MaxOutput {
			t.Errorf("%s: max_output_tokens %d, want %d", c.Name, in.Limits.MaxOutputTokens, *c.Expect.MaxOutput)
		}
	}
	for _, c := range data.Service {
		if _, err := ParseService([]byte(c.Text)); (err == nil) != c.Expect.Ok {
			t.Errorf("%s: error %v, want ok=%v", c.Name, err, c.Expect.Ok)
		}
	}
}

type textCase struct {
	Name   string `json:"name"`
	Text   string `json:"text"`
	Expect struct {
		Ok        bool   `json:"ok"`
		Canonical string `json:"canonical_contains"`
		TimeoutMs *int64 `json:"limits.timeout_ms"`
		MaxOutput *int64 `json:"limits.max_output_tokens"`
	} `json:"expect"`
}

// TestInvalidUTF8IsRefused: encoding/json replaces invalid UTF-8 with U+FFFD, which would silently change the text a
// caller sent. The reference, Python and Rust refuse the body, so Go does too.
func TestInvalidUTF8IsRefused(t *testing.T) {
	body := func(content string) []byte {
		return []byte(`{"service":"chat","customer_id":"c1","input":{"messages":[{"role":"user","content":"` + content +
			`"}]},"limits":{"max_output_tokens":32,"timeout_ms":30000}}`)
	}
	if _, err := ParseInvocation(body("aéb")); err != nil {
		t.Fatalf("valid multibyte text refused: %v", err)
	}
	for name, content := range map[string]string{"lone byte": "a\xffb", "overlong": "a\xc0\xafb", "encoded surrogate": "a\xed\xa0\x80b"} {
		if _, err := ParseInvocation(body(content)); err == nil {
			t.Errorf("%s: accepted", name)
		}
	}
	if _, err := ParseInvocation(append([]byte("\xef\xbb\xbf"), body("x")...)); err == nil {
		t.Error("byte order mark: accepted")
	}
}
