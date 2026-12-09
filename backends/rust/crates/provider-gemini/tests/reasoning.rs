//! Reasoning effort in the request: `generationConfig.thinkingConfig.thinkingLevel`, written only where the offering's
//! `reasoning.wire` says and only when asked for, merged with the rest of `generationConfig`, and refused without
//! calling upstream on an offering whose wire this adapter does not serve.

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::http::StatusCode;
use axum::Router;
use futures_util::StreamExt;
use serde_json::{json, Value};
use super_router_contracts::{parse_invocation, Offering, Provider, ProviderError};
use super_router_provider_gemini::Gemini;

/// A fake upstream that records every request body and refuses it.
async fn recorder() -> (String, Arc<Mutex<Vec<Value>>>) {
    let seen: Arc<Mutex<Vec<Value>>> = Arc::default();
    let sink = seen.clone();
    let app = Router::new().fallback(move |body: Bytes| {
        let sink = sink.clone();
        async move {
            sink.lock().unwrap().push(serde_json::from_slice(&body).unwrap());
            StatusCode::BAD_REQUEST
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), seen)
}

fn offering(reasoning: Option<Value>) -> Offering {
    let mut o = json!({
        "id": "a", "provider": "p", "model": "m", "upstream_model": "gemini-test", "region": "test", "labels": [],
        "enabled": true, "source": "byok", "max_input_tokens": 100, "max_output_tokens": 100,
        "price": {"asset": "USD", "input": "1", "cached": "1", "cache_write": "1", "output": "1", "per": 1},
    });
    if let Some(r) = reasoning {
        o["reasoning"] = r;
    }
    serde_json::from_value(o).unwrap()
}

fn capability(wire: &str) -> Option<Value> {
    Some(json!({"levels": ["minimal", "low", "medium", "high", "xhigh"], "wire": wire}))
}

fn invocation(extra: Value) -> super_router_contracts::Invocation {
    let mut raw = json!({
        "service": "s", "customer_id": "c",
        "input": {"messages": [{"role": "user", "content": "hi"}]},
        "limits": {"max_output_tokens": 16},
    });
    raw.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    parse_invocation(raw.to_string().as_bytes()).unwrap()
}

async fn first_error(base: &str, input: &super_router_contracts::Invocation, offering: &Offering) -> ProviderError {
    let provider = Gemini::builder("k").base_url(base).build().unwrap();
    let mut stream = provider.invoke(input, offering);
    while let Some(item) = stream.next().await {
        if let Err(e) = item {
            return e;
        }
    }
    panic!("the stream ended without an error");
}

#[test]
fn the_adapter_serves_one_wire() {
    assert_eq!(Gemini::builder("k").build().unwrap().reasoning_wires(), ["gemini.thinking_level"]);
}

#[tokio::test]
async fn thinking_level_is_the_effort_unchanged_and_only_when_asked() {
    let (base, seen) = recorder().await;
    let on = offering(capability("gemini.thinking_level"));
    first_error(&base, &invocation(json!({"reasoning": {"effort": "xhigh"}})), &on).await;
    first_error(&base, &invocation(json!({})), &on).await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0]["generationConfig"], json!({"maxOutputTokens": 16, "thinkingConfig": {"thinkingLevel": "xhigh"}}));
    assert!(!seen[0].to_string().contains("thinkingBudget"), "{}", seen[0]);
    assert_eq!(seen[1]["generationConfig"], json!({"maxOutputTokens": 16}));
}

#[tokio::test]
async fn thinking_config_is_merged_with_structured_output_and_sampling() {
    let (base, seen) = recorder().await;
    let schema = json!({"type": "object", "properties": {"a": {"type": "string"}}, "required": ["a"], "additionalProperties": false});
    let input = invocation(json!({
        "reasoning": {"effort": "low"},
        "sampling": {"temperature": 0.5},
        "response_format": {"type": "json_schema", "json_schema": {"name": "answer", "schema": schema}},
    }));
    first_error(&base, &input, &offering(capability("gemini.thinking_level"))).await;
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen[0]["generationConfig"],
        json!({
            "maxOutputTokens": 16,
            "temperature": 0.5,
            "responseMimeType": "application/json",
            "responseJsonSchema": schema,
            "thinkingConfig": {"thinkingLevel": "low"},
        })
    );
}

#[tokio::test]
async fn a_wire_it_does_not_serve_is_refused_without_calling_upstream() {
    let (base, seen) = recorder().await;
    let input = invocation(json!({"reasoning": {"effort": "low"}}));
    for on in [offering(capability("anthropic.output_config.effort")), offering(None)] {
        let e = first_error(&base, &input, &on).await;
        assert_eq!((e.definitive, e.code.as_str()), (true, "unsupported_capability"));
    }
    assert!(seen.lock().unwrap().is_empty());
}
