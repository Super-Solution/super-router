//! Reasoning effort in the request: written only where the offering's `reasoning.wire` says and only when asked for,
//! and refused without calling upstream on an offering whose wire this adapter does not serve.

use std::sync::{Arc, Mutex};

use axum::body::Bytes;
use axum::http::StatusCode;
use axum::Router;
use futures_util::StreamExt;
use serde_json::{json, Value};
use super_router_contracts::{parse_invocation, Offering, Provider, ProviderError};
use super_router_provider_anthropic::Anthropic;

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
        "id": "a", "provider": "p", "model": "m", "upstream_model": "u", "region": "test", "labels": [],
        "enabled": true, "source": "byok", "max_input_tokens": 100, "max_output_tokens": 100,
        "price": {"asset": "USD", "input": "1", "cached": "1", "cache_write": "1", "output": "1", "per": 1},
    });
    if let Some(r) = reasoning {
        o["reasoning"] = r;
    }
    serde_json::from_value(o).unwrap()
}

fn capability(wire: &str) -> Option<Value> {
    Some(json!({"levels": ["low", "medium", "high", "xhigh"], "wire": wire}))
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
    let provider = Anthropic::builder("k").base_url(base).build().unwrap();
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
    assert_eq!(Anthropic::builder("k").build().unwrap().reasoning_wires(), ["anthropic.output_config.effort"]);
}

#[tokio::test]
async fn adaptive_thinking_and_output_config_effort_never_budget_tokens() {
    let (base, seen) = recorder().await;
    let on = offering(capability("anthropic.output_config.effort"));
    first_error(&base, &invocation(json!({"reasoning": {"effort": "xhigh"}})), &on).await;
    first_error(&base, &invocation(json!({})), &on).await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0]["thinking"], json!({"type": "adaptive"}));
    assert_eq!(seen[0]["output_config"], json!({"effort": "xhigh"}));
    assert!(!seen[0].to_string().contains("budget_tokens"), "{}", seen[0]);
    assert!(seen[1].get("thinking").is_none() && seen[1].get("output_config").is_none(), "{}", seen[1]);
}

#[tokio::test]
async fn the_effort_shares_output_config_with_structured_output_next_to_the_cache_switch() {
    let (base, seen) = recorder().await;
    let schema = json!({"type": "object", "properties": {"a": {"type": "string"}}, "required": ["a"], "additionalProperties": false});
    let input = invocation(json!({
        "reasoning": {"effort": "high"},
        "cache": {"mode": "auto"},
        "response_format": {"type": "json_schema", "json_schema": {"name": "answer", "schema": schema}},
    }));
    first_error(&base, &input, &offering(capability("anthropic.output_config.effort"))).await;
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0]["output_config"], json!({"format": {"type": "json_schema", "schema": schema}, "effort": "high"}));
    assert_eq!(seen[0]["thinking"], json!({"type": "adaptive"}));
    assert_eq!(seen[0]["cache_control"], json!({"type": "ephemeral"}));
}

#[tokio::test]
async fn a_wire_it_does_not_serve_is_refused_without_calling_upstream() {
    let (base, seen) = recorder().await;
    let input = invocation(json!({"reasoning": {"effort": "low"}}));
    for on in [offering(capability("openai.reasoning.effort")), offering(None)] {
        let e = first_error(&base, &input, &on).await;
        assert_eq!((e.definitive, e.code.as_str()), (true, "unsupported_capability"));
    }
    assert!(seen.lock().unwrap().is_empty());
}
