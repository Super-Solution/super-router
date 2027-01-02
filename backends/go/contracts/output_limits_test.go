package contracts

import "testing"

func TestDefaultOutputTokens(t *testing.T) {
	offering := func(max int64, enabled bool) Offering { return Offering{MaxOutputTokens: max, Enabled: enabled} }
	for _, c := range []struct {
		name      string
		service   int64
		offerings []Offering
		want      int64
	}{
		{"nothing set", MaxOutputTokens, []Offering{offering(MaxOutputTokens, true)}, DefaultOutputTokens},
		{"service cap below the offering", 1000, []Offering{offering(8000, true)}, 1000},
		{"lowered to the best enabled offering", MaxOutputTokens, []Offering{offering(8000, true), offering(32000, true), offering(200000, false)}, 32000},
		{"no offering enabled", 4096, []Offering{offering(8000, false)}, 4096},
	} {
		if got := (Service{MaxOutputTokens: c.service, Offerings: c.offerings}).DefaultOutputTokens(); got != c.want {
			t.Errorf("%s: got %d, want %d", c.name, got, c.want)
		}
	}
}
