// SPDX-License-Identifier: Apache-2.0

package contracts

import (
	"bytes"
	"encoding/json"
	"reflect"
	"strings"
)

var unmarshalerType = reflect.TypeOf((*json.Unmarshaler)(nil)).Elem()

// ExactFieldNames reports whether every object key in data names a field of `into` exactly as its json tag
// spells it. encoding/json matches field names without regard to case, so a struct decode accepts
// {"MESSAGES": ...} where the reference (and a filter in front of this server that looks for "messages") sees
// an unknown key. Types that decode themselves (UnmarshalJSON) and free-form values (any, maps) are not
// walked: the former check their own keys, the latter have no field names. Call it after a decode that
// succeeded, with the same bytes and destination.
func ExactFieldNames(data []byte, into any) bool {
	dec := json.NewDecoder(bytes.NewReader(data))
	dec.UseNumber()
	var tree any
	if err := dec.Decode(&tree); err != nil {
		return true // the typed decode reports its own error
	}
	return exactKeys(tree, reflect.TypeOf(into))
}

func exactKeys(v any, t reflect.Type) bool {
	for t.Kind() == reflect.Pointer {
		t = t.Elem()
	}
	if t.Implements(unmarshalerType) || reflect.PointerTo(t).Implements(unmarshalerType) {
		return true
	}
	switch t.Kind() {
	case reflect.Struct:
		m, ok := v.(map[string]any)
		if !ok {
			return true
		}
		fields := map[string]reflect.Type{}
		collectFields(t, fields)
		for k, e := range m {
			ft, ok := fields[k]
			if !ok || !exactKeys(e, ft) {
				return false
			}
		}
	case reflect.Slice, reflect.Array:
		a, ok := v.([]any)
		if !ok {
			return true
		}
		for _, e := range a {
			if !exactKeys(e, t.Elem()) {
				return false
			}
		}
	case reflect.Map:
		m, ok := v.(map[string]any)
		if !ok {
			return true
		}
		for _, e := range m {
			if !exactKeys(e, t.Elem()) {
				return false
			}
		}
	}
	return true
}

// collectFields maps each JSON name of a struct to its field type, promoting untagged embedded structs.
func collectFields(t reflect.Type, out map[string]reflect.Type) {
	for i := 0; i < t.NumField(); i++ {
		f := t.Field(i)
		tag := f.Tag.Get("json")
		if tag == "-" {
			continue
		}
		name := strings.Split(tag, ",")[0]
		if f.Anonymous && name == "" {
			ft := f.Type
			for ft.Kind() == reflect.Pointer {
				ft = ft.Elem()
			}
			if ft.Kind() == reflect.Struct {
				collectFields(ft, out)
				continue
			}
		}
		if !f.IsExported() {
			continue
		}
		if name == "" {
			name = f.Name
		}
		out[name] = f.Type
	}
}
