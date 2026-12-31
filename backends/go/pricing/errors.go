package pricing

import (
	_ "embed"
	"encoding/json"
)

// errors.json is copied from conformance/errors.v1.json by scripts/export-errors.mjs.
//
//go:embed errors.json
var errorsJSON []byte

type errorText struct {
	Message string `json:"message"`
	Hint    string `json:"hint"`
}

var errorTable = func() (t struct {
	Fallback errorText            `json:"fallback"`
	Codes    map[string]errorText `json:"codes"`
}) {
	if err := json.Unmarshal(errorsJSON, &t); err != nil {
		panic("pricing: errors.json: " + err.Error())
	}
	return t
}()

// ErrorHelp is the standard message and hint of an error code.
func ErrorHelp(code string) (message, hint string) {
	text, ok := errorTable.Codes[code]
	if !ok {
		text = errorTable.Fallback
	}
	return text.Message, text.Hint
}
