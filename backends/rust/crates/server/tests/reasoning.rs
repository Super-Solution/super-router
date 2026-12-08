//! Reasoning effort over the HTTP API, against the in-memory store: an effort no offering accepts is 422 with a
//! message, a wire the provider does not serve is 422 before anything is reserved or called, `reasoning` and
//! `reasoning_effort` are exclusive, and `GET /v1/services` lists the levels every enabled offering shares. A port of
//! the Go `server/reasoning_test.go`.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use super_router_contracts::{parse_service, Invocation, Offering, Principal, Provider, ProviderStream};
use super_router_router::{DataStore, MockProvider, Router};
use super_router_server::{handler, Key, Options, StaticKeys};
use super_router_store_memory::MemoryStore;
use tower::ServiceExt;

const DIGEST_KEY: &str = "conformance-digest-key-0123456789abcdef";
const OPENAI: &str = r#"{"levels":["low","medium","high"],"default":"medium","wire":"openai.reasoning.effort"}"#;
const ANTHROPIC: &str = r#"{"levels":["xhigh","high","medium"],"wire":"anthropic.output_config.effort"}"#;

fn owner() -> Principal {
    Principal {
        workspace: "ws".into(),
        environment: "test".into(),
        customer: "c1".into(),
        scopes: ["invoke", "service:write", "billing:write", "billing:read", "routing:write"].map(String::from).to_vec(),
        ..Principal::default()
    }
}

/// An offering on provider `ok`; `extra` is appended to its fields (`,"reasoning":{...}`).
fn offering(id: &str, extra: &str) -> String {
    format!(
        r#"{{"id":"{id}","provider":"ok","model":"mock-model","upstream_model":"mock-model","region":"test","labels":[],"enabled":true,"source":"byok","max_input_tokens":1024,"max_output_tokens":128,"price":{{"asset":"USD","input":"1","cached":"1","cache_write":"1","output":"1","per":1}}{extra}}}"#
    )
}

fn with_reasoning(capability: &str) -> String {
    format!(r#","reasoning":{capability}"#)
}

fn invocation(extra: &str) -> String {
    format!(
        r#"{{"service":"chat","customer_id":"c1","input":{{"messages":[{{"role":"user","content":"Hi"}}]}},"limits":{{"max_output_tokens":32}}{extra}}}"#
    )
}

/// A provider that writes no reasoning wire and counts its calls.
#[derive(Default)]
struct NoWires {
    calls: AtomicU64,
}

impl Provider for NoWires {
    fn invoke(&self, input: &Invocation, offering: &Offering) -> ProviderStream {
        self.calls.fetch_add(1, Ordering::SeqCst);
        MockProvider::new("success").invoke(input, offering)
    }
}

struct Fixture {
    app: axum::Router,
    store: Arc<MemoryStore>,
}

async fn setup(provider: Arc<dyn Provider>, offerings: &[String]) -> Fixture {
    let service = parse_service(
        format!(
            r#"{{"id":"chat","version":1,"mode":"pool","regions":["test"],"price":{{"asset":"credit:demo","input":"2","cached":"1","cache_write":"2","output":"3"}},"max_attempts":2,"max_provider_cost":"10000","max_output_tokens":128,"weights":{{"cost":1,"latency":0,"reliability":0,"quality":0}},"cost_scale":"10000","latency_scale_ms":1000,"offerings":[{}]}}"#,
            offerings.join(",")
        )
        .as_bytes(),
    )
    .unwrap();
    let store = Arc::new(MemoryStore::default());
    store.publish(&owner(), &service, "", None).await.unwrap();
    store.grant(&owner(), "customer_sale", "credit:demo", "100000", "g1", None).await.unwrap();
    let providers: HashMap<String, Arc<dyn Provider>> = HashMap::from([("ok".to_string(), provider)]);
    let router = Arc::new(Router::new(store.clone(), providers, DIGEST_KEY).unwrap());
    let auth = StaticKeys::new([Key { secret: "owner-key".into(), principal: owner() }]);
    Fixture { app: handler(Options::new(router, store.clone(), Arc::new(auth))), store }
}

impl Fixture {
    async fn send(&self, method: Method, path: &str, idem: &str, payload: String) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(path).header(header::AUTHORIZATION, "Bearer owner-key");
        if !idem.is_empty() {
            req = req.header("idempotency-key", idem);
        }
        let res = self.app.clone().oneshot(req.body(Body::from(payload)).unwrap()).await.unwrap();
        let status = res.status();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&body).unwrap())
    }

    async fn infer(&self, idem: &str, extra: &str) -> (StatusCode, Value) {
        self.send(Method::POST, "/v1/inferences", idem, invocation(extra)).await
    }

    async fn services(&self) -> Value {
        let (status, body) = self.send(Method::GET, "/v1/services", "", String::new()).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        body["data"][0].clone()
    }

    async fn held(&self) -> Vec<String> {
        self.store.balance(&owner()).await.unwrap().into_iter().map(|r| r.held).collect()
    }
}

#[tokio::test]
async fn an_effort_no_offering_accepts_is_422_with_a_message() {
    let mock = Arc::new(MockProvider::new("success"));
    let f = setup(mock.clone(), &[offering("a", &with_reasoning(OPENAI))]).await;
    let (status, body) = f.infer("k1", r#","reasoning":{"effort":"xhigh"}"#).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "unsupported_capability");
    assert!(body["error"]["message"].as_str().unwrap().contains(r#""xhigh""#), "{body}");
    let (status, body) = f.infer("k2", r#","reasoning":{"effort":"high"}"#).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = f.infer("k3", r#","reasoning":{"effort":"max"}"#).await;
    assert_eq!((status, &body["error"]["code"]), (StatusCode::BAD_REQUEST, &json!("invalid_request")));
    assert_eq!(mock.calls(), 1);
}

#[tokio::test]
async fn without_an_effort_nothing_changes() {
    let mock = Arc::new(MockProvider::new("success"));
    let f = setup(mock.clone(), &[offering("a", "")]).await;
    let (status, body) = f.infer("k1", "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(body.get("message").is_none());
    assert_eq!(mock.calls(), 1);
}

#[tokio::test]
async fn a_wire_the_provider_does_not_serve_is_422_before_any_reservation() {
    let provider = Arc::new(NoWires::default());
    let f = setup(provider.clone(), &[offering("a", &with_reasoning(ANTHROPIC))]).await;
    let (status, body) = f.infer("k1", r#","reasoning":{"effort":"high"}"#).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "unsupported_capability");
    assert!(body["error"]["message"].as_str().unwrap().contains("anthropic.output_config.effort"), "{body}");
    assert_eq!(provider.calls.load(Ordering::SeqCst), 0);
    assert_eq!(f.held().await, ["0"]);
    // The same provider still serves a request without an effort.
    let (status, body) = f.infer("k2", "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
}

#[tokio::test]
async fn reasoning_and_reasoning_effort_are_exclusive() {
    let mock = Arc::new(MockProvider::new("success"));
    let f = setup(mock.clone(), &[offering("a", &with_reasoning(OPENAI))]).await;
    let (status, body) = f.infer("k1", r#","reasoning":{"effort":"high"},"reasoning_effort":"high""#).await;
    assert_eq!((status, &body["error"]["code"]), (StatusCode::BAD_REQUEST, &json!("invalid_request")));
    assert_eq!(mock.calls(), 0);
}

#[tokio::test]
async fn services_list_the_levels_every_enabled_offering_shares() {
    let disabled = offering("c", "").replace(r#""enabled":true"#, r#""enabled":false"#);
    let f = setup(
        Arc::new(MockProvider::new("success")),
        &[offering("a", &with_reasoning(OPENAI)), offering("b", &with_reasoning(ANTHROPIC)), disabled],
    )
    .await;
    assert_eq!(f.services().await["reasoning"], json!({ "levels": ["medium", "high"] }));

    let f = setup(Arc::new(MockProvider::new("success")), &[offering("a", &with_reasoning(OPENAI)), offering("b", "")]).await;
    assert!(f.services().await.get("reasoning").is_none());

    let disjoint = r#"{"levels":["minimal"],"wire":"gemini.thinking_level"}"#;
    let f =
        setup(Arc::new(MockProvider::new("success")), &[offering("a", &with_reasoning(OPENAI)), offering("b", &with_reasoning(disjoint))])
            .await;
    assert!(f.services().await.get("reasoning").is_none());
}
