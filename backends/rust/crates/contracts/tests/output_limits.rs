//! `max_output_tokens` is optional on a Service and an offering, and the default limit a call gets never exceeds
//! what the offerings take.

use std::path::Path;

use serde_json::Value;
use super_router_contracts::{parse_service, DEFAULT_OUTPUT_TOKENS, MAX_OUTPUT_TOKENS};

fn input(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/contracts.v1.json");
    let data: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let case = data["service"].as_array().unwrap().iter().find(|c| c["name"] == name).unwrap_or_else(|| panic!("no case {name}"));
    serde_json::to_vec(&case["input"]).unwrap()
}

#[test]
fn omitted_limits_mean_no_cap_of_their_own() {
    let s = parse_service(&input("output limits omitted")).unwrap();
    assert_eq!((s.max_output_tokens, s.offerings[0].max_output_tokens), (MAX_OUTPUT_TOKENS, MAX_OUTPUT_TOKENS));
    // An offering that sets none is sent a value every provider takes when the call names no limit.
    assert_eq!(s.default_output_tokens(), DEFAULT_OUTPUT_TOKENS);
}

#[test]
fn explicit_limits_lower_the_default() {
    let mut s = parse_service(&input("output limits at the ceiling")).unwrap();
    s.offerings[0].max_output_tokens = 131_072;
    assert_eq!(s.default_output_tokens(), 131_072);
    s.max_output_tokens = 4096;
    assert_eq!(s.default_output_tokens(), 4096);
    s.max_output_tokens = MAX_OUTPUT_TOKENS;
    s.offerings[0].enabled = false;
    assert_eq!(s.default_output_tokens(), MAX_OUTPUT_TOKENS);
}
