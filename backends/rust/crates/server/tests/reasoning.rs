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
use std::sync::Mutex;

use super_router_contracts::{
    parse_service, FailureClass, Invocation, Offering, Principal, Provider, ProviderCapabilities, ProviderStream, REASONING_WIRES,
};
use super_router_router::{DataStore, MockProvider, Router};
use super_router_routing::{HealthBook, HealthPolicy};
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
    setup_with(HashMap::from([("ok".to_string(), provider)]), offerings, None).await
}

async fn setup_with(
    providers: HashMap<String, Arc<dyn Provider>>,
    offerings: &[String],
    health: Option<Arc<Mutex<HealthBook>>>,
) -> Fixture {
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
    let mut router = Router::new(store.clone(), providers, DIGEST_KEY).unwrap();
    if let Some(health) = health {
        router = router.with_health(health);
    }
    let router = Arc::new(router);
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

    /// Like `infer`, with one declared tool and the given `tool_choice` (a JSON value) in the input.
    async fn infer_forcing(&self, idem: &str, choice: &str, extra: &str) -> (StatusCode, Value) {
        let payload = invocation(extra).replacen(
            r#""content":"Hi"}]"#,
            &format!(r#""content":"Hi"}}],"tools":[{{"name":"get","input_schema":{{"type":"object"}}}}],"tool_choice":{choice}"#),
            1,
        );
        self.send(Method::POST, "/v1/inferences", idem, payload).await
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

/// A provider that carries the sampling controls (so the capability filter lets temperature and top_p through), serves
/// every reasoning wire and records which offering each call went to.
#[derive(Default)]
struct Sampled {
    offerings: Mutex<Vec<String>>,
}

impl Provider for Sampled {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { temperature: true, top_p: true, ..ProviderCapabilities::default() }
    }

    fn reasoning_wires(&self) -> &'static [&'static str] {
        &REASONING_WIRES
    }

    fn invoke(&self, input: &Invocation, offering: &Offering) -> ProviderStream {
        self.offerings.lock().unwrap().push(offering.id.clone());
        MockProvider::new("success").invoke(input, offering)
    }
}

#[tokio::test]
async fn thinking_sampling_limits_exclude_the_anthropic_wire_and_another_offering_serves() {
    let provider = Arc::new(Sampled::default());
    // `b` costs more, so `a` (on the thinking wire) is chosen whenever it is eligible.
    let dear = offering("b", r#","reasoning":{"levels":["high"],"wire":"openai.reasoning.effort"}"#)
        .replace(r#""input":"1""#, r#""input":"9""#)
        .replace(r#""output":"1""#, r#""output":"9""#);
    let f = setup(provider.clone(), &[offering("a", &with_reasoning(ANTHROPIC)), dear]).await;
    for (idem, extra) in [
        ("k1", r#","reasoning":{"effort":"high"},"sampling":{"temperature":0.2}"#),
        ("k2", r#","reasoning":{"effort":"high"},"sampling":{"top_p":0.5}"#),
        ("k3", r#","reasoning":{"effort":"high"},"sampling":{"top_p":0.95}"#),
        ("k4", r#","sampling":{"temperature":0.2}"#),
    ] {
        let (status, body) = f.infer(idem, extra).await;
        assert_eq!(status, StatusCode::OK, "{extra}: {body}");
    }
    assert_eq!(*provider.offerings.lock().unwrap(), ["b", "b", "a", "a"]);
}

#[tokio::test]
async fn thinking_sampling_limits_with_nothing_left_are_422_naming_the_parameter() {
    let provider = Arc::new(Sampled::default());
    let f = setup(provider.clone(), &[offering("a", &with_reasoning(ANTHROPIC))]).await;
    for (idem, extra, want) in [
        (
            "k1",
            r#","reasoning":{"effort":"medium"},"sampling":{"temperature":1,"top_p":0.5}"#,
            r#"sampling parameter "temperature" is not supported with reasoning effort "medium""#,
        ),
        (
            "k2",
            r#","reasoning":{"effort":"medium"},"sampling":{"top_p":0.94}"#,
            r#"sampling parameter "top_p" below 0.95 is not supported with reasoning effort "medium""#,
        ),
    ] {
        let (status, body) = f.infer(idem, extra).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"]["code"], "unsupported_capability");
        assert!(body["error"]["message"].as_str().unwrap().starts_with(want), "{body}");
    }
    assert!(provider.offerings.lock().unwrap().is_empty());
    assert_eq!(f.held().await, ["0"]);
}

#[tokio::test]
async fn rejects_skip_an_offering_with_or_without_an_effort() {
    let provider = Arc::new(Sampled::default());
    let strict = offering("a", &format!("{},\"rejects\":[\"temperature\"]", with_reasoning(OPENAI)));
    let dear =
        offering("b", &with_reasoning(OPENAI)).replace(r#""input":"1""#, r#""input":"9""#).replace(r#""output":"1""#, r#""output":"9""#);
    let f = setup(provider.clone(), &[strict, dear]).await;
    for (idem, extra) in [
        ("k1", r#","sampling":{"temperature":0.2}"#),
        ("k2", r#","reasoning":{"effort":"high"},"sampling":{"temperature":0.2}"#),
        ("k3", r#","sampling":{"top_p":0.5}"#),
        ("k4", ""),
    ] {
        let (status, body) = f.infer(idem, extra).await;
        assert_eq!(status, StatusCode::OK, "{extra}: {body}");
    }
    assert_eq!(*provider.offerings.lock().unwrap(), ["b", "b", "a", "a"]);
}

#[tokio::test]
async fn rejects_with_nothing_left_are_422_unsupported_parameter_ahead_of_capability() {
    let provider = Arc::new(Sampled::default());
    let strict = offering("a", &format!("{},\"rejects\":[\"top_p\",\"temperature\"]", with_reasoning(ANTHROPIC)));
    let f = setup(provider.clone(), &[strict, offering("b", &with_reasoning(ANTHROPIC))]).await;
    // `a` refuses both controls (top_p is listed first, so it is named); `b` conflicts with thinking.
    let (status, body) = f.infer("k1", r#","reasoning":{"effort":"high"},"sampling":{"temperature":1,"top_p":0.5}"#).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!((&body["error"]["code"], &body["error"]["details"]), (&json!("unsupported_parameter"), &json!({"parameter": "top_p"})));
    assert!(body["error"]["message"].as_str().unwrap().contains(r#""top_p""#), "{body}");
    assert!(provider.offerings.lock().unwrap().is_empty());
    // top_p 0.96 is allowed under thinking: `a` refuses it outright, `b` serves.
    let (status, body) = f.infer("k2", r#","reasoning":{"effort":"high"},"sampling":{"top_p":0.96}"#).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(*provider.offerings.lock().unwrap(), ["b"]);
    assert_eq!(f.held().await, ["0"]);
}

/// A provider that carries tools and records which offering each call went to.
#[derive(Default)]
struct Tooled {
    offerings: Mutex<Vec<String>>,
}

impl Provider for Tooled {
    fn capabilities(&self) -> ProviderCapabilities {
        ProviderCapabilities { tools: true, ..ProviderCapabilities::default() }
    }

    fn reasoning_wires(&self) -> &'static [&'static str] {
        &REASONING_WIRES
    }

    fn invoke(&self, input: &Invocation, offering: &Offering) -> ProviderStream {
        self.offerings.lock().unwrap().push(offering.id.clone());
        MockProvider::new("success").invoke(input, offering)
    }
}

#[tokio::test]
async fn a_forced_tool_choice_excludes_the_anthropic_wire_and_another_offering_serves() {
    let provider = Arc::new(Tooled::default());
    // `b` costs more, so `a` (on the thinking wire) is chosen whenever it is eligible.
    let dear = offering("b", r#","reasoning":{"levels":["high"],"wire":"openai.reasoning.effort"}"#)
        .replace(r#""input":"1""#, r#""input":"9""#)
        .replace(r#""output":"1""#, r#""output":"9""#);
    let f = setup(provider.clone(), &[offering("a", &with_reasoning(ANTHROPIC)), dear]).await;
    let effort = r#","reasoning":{"effort":"high"}"#;
    for (idem, choice, extra) in [
        ("k1", r#""required""#, effort),
        ("k2", r#"{"name":"get"}"#, effort),
        ("k3", r#""auto""#, effort),
        ("k4", r#""none""#, effort),
        ("k5", r#""required""#, ""),
    ] {
        let (status, body) = f.infer_forcing(idem, choice, extra).await;
        assert_eq!(status, StatusCode::OK, "{choice}{extra}: {body}");
    }
    assert_eq!(*provider.offerings.lock().unwrap(), ["b", "b", "a", "a", "a"]);
}

#[tokio::test]
async fn a_forced_tool_choice_with_nothing_left_is_422_naming_the_conflict() {
    let provider = Arc::new(Tooled::default());
    let f = setup(provider.clone(), &[offering("a", &with_reasoning(ANTHROPIC))]).await;
    for (idem, choice) in [("k1", r#""required""#), ("k2", r#"{"name":"get"}"#)] {
        let (status, body) = f.infer_forcing(idem, choice, r#","reasoning":{"effort":"medium"}"#).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(body["error"]["code"], "unsupported_capability");
        let message = body["error"]["message"].as_str().unwrap();
        assert!(message.starts_with(r#"a forced tool choice is not supported with reasoning effort "medium""#), "{body}");
    }
    assert!(provider.offerings.lock().unwrap().is_empty());
    assert_eq!(f.held().await, ["0"]);
}

/// A wire its provider cannot write is a configuration error that no cooldown hides: the offering is refused even while
/// the health book says to leave it alone and another offering could serve.
#[tokio::test]
async fn a_wire_the_provider_does_not_serve_is_422_even_while_the_offering_is_cooling() {
    let unserving = Arc::new(NoWires::default());
    let serving = Arc::new(MockProvider::new("success"));
    let book = Arc::new(Mutex::new(HealthBook::new(HealthPolicy::default())));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64;
    book.lock().unwrap().failed("bad/a", FailureClass::RateLimited, now);
    let cooling = offering("a", &with_reasoning(ANTHROPIC)).replace(r#""provider":"ok""#, r#""provider":"bad""#);
    let other = offering("b", &with_reasoning(OPENAI));
    let providers: HashMap<String, Arc<dyn Provider>> = HashMap::from([
        ("bad".to_string(), unserving.clone() as Arc<dyn Provider>),
        ("ok".to_string(), serving.clone() as Arc<dyn Provider>),
    ]);
    let f = setup_with(providers, &[cooling, other], Some(book)).await;
    let (status, body) = f.infer("k1", r#","reasoning":{"effort":"high"}"#).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "unsupported_capability");
    assert!(body["error"]["message"].as_str().unwrap().contains("anthropic.output_config.effort"), "{body}");
    assert_eq!((unserving.calls.load(Ordering::SeqCst), serving.calls()), (0, 0));
    assert_eq!(f.held().await, ["0"]);
    // Without an effort the cooling offering is skipped and the other serves.
    let (status, body) = f.infer("k2", "").await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!((unserving.calls.load(Ordering::SeqCst), serving.calls()), (0, 1));
}
