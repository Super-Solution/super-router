//! Runs `conformance/text.v1.json`: raw JSON text, with the spellings a file of parsed values cannot carry (escapes,
//! exponents, key case, lone surrogates).

use std::path::Path;

use serde_json::Value;
use super_router_contracts::{canonical, parse_invocation, parse_service};

#[test]
fn raw_json_text_gets_the_verdicts_of_the_reference() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../conformance/text.v1.json");
    let data: Value = serde_json::from_slice(&std::fs::read(path).expect("read text.v1.json")).expect("parse text.v1.json");
    let invocations = data["invocation"].as_array().unwrap();
    let services = data["service"].as_array().unwrap();
    assert!(invocations.len() >= 30 && services.len() >= 7);
    let mut failures = vec![];
    for c in invocations {
        let name = c["name"].as_str().unwrap();
        let want_ok = c["expect"]["ok"].as_bool().unwrap_or(false);
        match parse_invocation(c["text"].as_str().unwrap().as_bytes()) {
            Err(e) if want_ok => failures.push(format!("{name}: refused ({})", e.code)),
            Ok(_) if !want_ok => failures.push(format!("{name}: accepted")),
            Ok(i) => {
                if let Some(part) = c["expect"]["canonical_contains"].as_str() {
                    let got = canonical(&i).unwrap();
                    if !got.contains(part) {
                        failures.push(format!("{name}: canonical {got} lacks {part}"));
                    }
                }
                if let Some(t) = c["expect"]["limits.timeout_ms"].as_i64() {
                    if i.limits.timeout_ms != t {
                        failures.push(format!("{name}: timeout_ms {}", i.limits.timeout_ms));
                    }
                }
                if let Some(t) = c["expect"]["limits.max_output_tokens"].as_i64() {
                    if i.limits.max_output_tokens != t {
                        failures.push(format!("{name}: max_output_tokens {}", i.limits.max_output_tokens));
                    }
                }
            }
            Err(_) => {}
        }
    }
    for c in services {
        let name = c["name"].as_str().unwrap();
        let want_ok = c["expect"]["ok"].as_bool().unwrap_or(false);
        match (parse_service(c["text"].as_str().unwrap().as_bytes()), want_ok) {
            (Err(e), true) => failures.push(format!("{name}: refused ({})", e.code)),
            (Ok(_), false) => failures.push(format!("{name}: accepted")),
            _ => {}
        }
    }
    assert!(failures.is_empty(), "{} cases differ:\n{}", failures.len(), failures.join("\n"));
}
