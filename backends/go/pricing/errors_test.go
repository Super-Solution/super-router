package pricing

import "testing"

func TestHelp(t *testing.T) {
	message, hint := (&RouterError{Code: "insufficient_balance"}).Help()
	if message == "" || hint == "" || message == errorTable.Fallback.Message {
		t.Fatalf("known code: %q / %q", message, hint)
	}
	if message, hint = (&RouterError{Code: "not_a_real_code", Message: "own words"}).Help(); message != "own words" || hint != errorTable.Fallback.Hint {
		t.Fatalf("unknown code: %q / %q", message, hint)
	}
}
