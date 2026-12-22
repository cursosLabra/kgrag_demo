//! Tests for the HTTP clients (Ollama, OpenAI-compatible, Wikidata).
//! Each test starts a small fake server on this computer.
//! Thus the tests do not need the Internet.

use axum::Json;
use axum::Router;
use axum::extract::Query;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use kgrag_demo::llm::{Anthropic, Llm, Message, Ollama, OpenAiCompatible};
use kgrag_demo::wikidata::{PlaceService, WikidataClient};
use serde_json::{Value, json};
use std::collections::HashMap;

/// Start a server with the router. Return its address, like `http://127.0.0.1:1234`.
async fn serve(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}")
}

#[tokio::test]
async fn the_ollama_client_calls_api_chat() {
    let router = Router::new().route(
        "/api/chat",
        post(|Json(body): Json<Value>| async move {
            let question = body["messages"][0]["content"].as_str().unwrap().to_string();
            Json(json!({"message": {"role": "assistant", "content": format!("echo: {question}")}}))
        }),
    );
    let url = serve(router).await;
    let llm = Ollama::new(&url, "llama3.2");
    let answer = llm.chat(&[Message::user("hola")]).await.unwrap().text;
    assert_eq!(answer, "echo: hola");
}

#[tokio::test]
async fn the_ollama_client_tells_when_ollama_is_not_running() {
    let llm = Ollama::new("http://127.0.0.1:1", "llama3.2");
    let error = llm.chat(&[Message::user("hola")]).await.unwrap_err();
    assert!(error.0.contains("Is Ollama running?"), "{error}");
}

#[tokio::test]
async fn the_openai_client_sends_the_key() {
    let router = Router::new().route(
        "/v1/chat/completions",
        post(|headers: HeaderMap, Json(body): Json<Value>| async move {
            let auth = headers
                .get("authorization")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .to_string();
            let model = body["model"].as_str().unwrap_or("").to_string();
            Json(json!({"choices": [{"message": {"role": "assistant", "content": format!("{auth} {model}")}}]}))
        }),
    );
    let url = serve(router).await;
    let llm = OpenAiCompatible::new(&format!("{url}/v1"), "small", Some("k123".into()));
    let answer = llm.chat(&[Message::user("hi")]).await.unwrap().text;
    assert_eq!(answer, "Bearer k123 small");
}

#[tokio::test]
async fn the_wikidata_client_finds_a_place_and_its_country() {
    let router = Router::new().route(
        "/w/api.php",
        get(|Query(q): Query<HashMap<String, String>>| async move {
            match (q["action"].as_str(), q.get("ids").map(String::as_str)) {
                ("wbsearchentities", _) => Json(json!({"search": [
                    {"id": "Q2807", "label": "Madrid", "description": "capital of Spain"}
                ]})),
                ("wbgetentities", Some("Q2807")) => Json(json!({"entities": {"Q2807": {
                    "labels": {"en": {"value": "Madrid"}},
                    "claims": {"P17": [{"mainsnak": {"datavalue": {"value": {"id": "Q29"}}}}]}
                }}})),
                ("wbgetentities", Some("Q29")) => Json(json!({"entities": {"Q29": {
                    "labels": {"en": {"value": "Spain"}, "es": {"value": "España"}}
                }}})),
                _ => Json(json!({})),
            }
        }),
    );
    let url = serve(router).await;
    let client = WikidataClient::with_api(&format!("{url}/w/api.php"));
    let found = client.search("Madrid").await.unwrap();
    assert_eq!(found[0].qid, "Q2807");
    let place = client.place("Q2807").await.unwrap();
    assert_eq!(place.display_name(), "Madrid (Spain)");
    assert_eq!(place.country.unwrap().label_es.as_deref(), Some("España"));
    assert!(client.place("bad").await.is_err());
}

#[tokio::test]
async fn the_wikidata_client_gets_the_regions_with_sparql() {
    let router = Router::new().route(
        "/sparql",
        get(|Query(q): Query<HashMap<String, String>>, headers: HeaderMap| async move {
            assert!(q["query"].contains("VALUES ?place { wd:Q8717 }"));
            assert_eq!(headers["accept"], "application/sparql-results+json");
            let iri = |q: &str| json!({"value": format!("http://www.wikidata.org/entity/{q}")});
            Json(json!({"results": {"bindings": [
                {"child": iri("Q8717"), "parent": iri("Q5783"), "en": {"value": "Andalusia"}, "es": {"value": "Andalucía"}},
                {"child": iri("Q5783"), "parent": iri("Q29"), "en": {"value": "Spain"}}
            ]}}))
        }),
    );
    let url = serve(router).await;
    let client = WikidataClient::with_api(&format!("{url}/w/api.php")).with_sparql(&format!("{url}/sparql"));
    let h = client.hierarchy(&["Q8717".to_string()]).await.unwrap();
    assert_eq!(h.ancestors("Q8717"), ["Q5783", "Q29"]);
    assert_eq!(h.places["Q5783"].label_es.as_deref(), Some("Andalucía"));
    // With no valid identifier, we do not call the server.
    assert!(client.hierarchy(&["bad".to_string()]).await.unwrap().links.is_empty());
}

#[tokio::test]
async fn the_anthropic_client_calls_v1_messages() {
    let router = Router::new().route(
        "/v1/messages",
        post(|headers: HeaderMap, Json(body): Json<Value>| async move {
            let header = |name: &str| {
                headers
                    .get(name)
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string()
            };
            let text = format!(
                "{} {} {} {}",
                header("x-api-key"),
                header("anthropic-version"),
                body["system"][0]["text"].as_str().unwrap_or(""),
                body["messages"][0]["content"].as_str().unwrap_or("")
            );
            Json(json!({"content": [{"type": "text", "text": text}], "usage": {"input_tokens": 3, "output_tokens": 4}}))
        }),
    );
    let url = serve(router).await;
    let llm = Anthropic::new(&url, "claude-x", Some("k9".into()));
    let reply = llm.chat(&[Message::system("sys"), Message::user("hi")]).await.unwrap();
    assert_eq!(reply.text, "k9 2023-06-01 sys hi");
    assert_eq!(reply.usage.output_tokens, Some(4));
}

#[tokio::test]
async fn an_http_error_shows_the_status_and_the_message() {
    let router = Router::new().route(
        "/v1beta/openai/chat/completions",
        post(|| async {
            (
                axum::http::StatusCode::BAD_REQUEST,
                Json(json!([{"error": {"code": 400, "message": "API key not valid. Please pass a valid API key.", "status": "INVALID_ARGUMENT"}}])),
            )
        }),
    );
    let url = serve(router).await;
    let llm = OpenAiCompatible::new(&format!("{url}/v1beta/openai"), "gemini-x", Some("bad".into()));
    let error = llm.chat(&[Message::user("hi")]).await.unwrap_err();
    assert_eq!(
        error.0,
        "The LLM API answered HTTP 400 Bad Request: API key not valid. Please pass a valid API key. (INVALID_ARGUMENT)"
    );
}

/// A fake Wikidata API that counts the requests.
/// After `limit` requests, it answers "429 Too Many Requests".
async fn counting_wikidata(limit: usize) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let log = seen.clone();
    let router = Router::new().route(
        "/w/api.php",
        get(move |headers: HeaderMap| {
            let log = log.clone();
            async move {
                let agent = headers["user-agent"].to_str().unwrap().to_string();
                let count = {
                    let mut log = log.lock().unwrap();
                    log.push(agent);
                    log.len()
                };
                if count > limit {
                    return (StatusCode::TOO_MANY_REQUESTS, [("retry-after", "30")], "slow down").into_response();
                }
                Json(json!({"search": [{"id": "Q8717", "label": "Sevilla", "description": "city in Spain"}]}))
                    .into_response()
            }
        }),
    );
    (serve(router).await, seen)
}

#[tokio::test]
async fn the_wikidata_client_sends_the_contact_and_uses_a_cache() {
    let (url, seen) = counting_wikidata(10).await;
    let client = WikidataClient::with_api(&format!("{url}/w/api.php")).with_contact(Some("https://example.org/demo"));
    for text in ["Sevilla", "sevilla", "Sevilla "] {
        assert_eq!(client.search(text).await.unwrap()[0].qid, "Q8717");
    }
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1, "the same search must use the cache");
    assert!(
        seen[0].contains("(https://example.org/demo; teaching demo)"),
        "{}",
        seen[0]
    );
}

#[tokio::test]
async fn the_wikidata_client_waits_after_too_many_requests() {
    let (url, seen) = counting_wikidata(1).await;
    let client = WikidataClient::with_api(&format!("{url}/w/api.php"));
    client.search("Lima").await.unwrap();
    let error = client.search("Quito").await.unwrap_err();
    assert!(
        error.0.contains("too many requests (HTTP 429). Wait 30 s"),
        "{}",
        error.0
    );
    // During the pause, the client does not send requests.
    let error = client.search("Cusco").await.unwrap_err();
    assert!(error.0.contains("HTTP 429"));
    assert_eq!(seen.lock().unwrap().len(), 2);
    // Answers in the cache still work.
    assert!(client.search("Lima").await.is_ok());
}

#[tokio::test]
async fn the_wikidata_client_sends_one_request_at_a_time() {
    let active = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let most = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (a, m) = (active.clone(), most.clone());
    let router = Router::new().route(
        "/w/api.php",
        get(move || {
            let (a, m) = (a.clone(), m.clone());
            async move {
                use std::sync::atomic::Ordering::SeqCst;
                let now = a.fetch_add(1, SeqCst) + 1;
                m.fetch_max(now, SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                a.fetch_sub(1, SeqCst);
                Json(json!({"search": []}))
            }
        }),
    );
    let url = serve(router).await;
    let client = WikidataClient::with_api(&format!("{url}/w/api.php"));
    let searches = ["a1", "b2", "c3", "d4"].map(|t| client.search(t));
    futures::future::join_all(searches).await;
    assert_eq!(most.load(std::sync::atomic::Ordering::SeqCst), 1);
}
