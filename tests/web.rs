//! Tests for the web pages. They use the fake LLM and the fake Wikidata.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use kgrag_demo::fakes::{FakeLlm, FakeWikidata};
use kgrag_demo::graph::FamilyGraph;
use kgrag_demo::web::{App, AppState, router};
use std::sync::Arc;
use tower::ServiceExt;

fn app(replies: &[&str]) -> (AppState, Router) {
    let graph = FamilyGraph::in_memory().unwrap();
    let state = App::new(graph, FakeLlm::new(replies), Arc::new(FakeWikidata::default()), true);
    (state.clone(), router(state))
}

async fn get(router: &Router, uri: &str) -> (StatusCode, String) {
    let response = router
        .clone()
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// Send a form. Return the status and the `Location` header.
async fn post(router: &Router, uri: &str, form: &str) -> (StatusCode, String) {
    let request = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_string()))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let location = response
        .headers()
        .get(header::LOCATION)
        .map(|l| l.to_str().unwrap().to_string());
    (response.status(), location.unwrap_or_default())
}

#[tokio::test]
async fn the_home_page_shows_the_status() {
    let (_, router) = app(&[]);
    let (status, html) = get(&router, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Students: <b>0</b>"));
    assert!(html.contains("LLM: <b>fake</b>"));
}

#[tokio::test]
async fn we_add_students_and_see_them() {
    let (_, router) = app(&[]);
    let (status, location) = post(&router, "/students", "names=Ana%0ALuis").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location, "/students");
    let (_, html) = get(&router, "/students").await;
    assert!(html.contains(">Ana</a>"));
    assert!(html.contains(">Luis</a>"));
}

#[tokio::test]
async fn names_are_escaped() {
    let (_, router) = app(&[]);
    post(&router, "/students", "names=%3Cscript%3E").await;
    let (_, html) = get(&router, "/students").await;
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;"));
}

#[tokio::test]
async fn we_add_a_relative_on_the_student_page() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    let (status, location) = post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=grandmother-mother-side&name=Lola",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location, format!("/students/{ana}"));
    let (_, html) = get(&router, &location).await;
    assert!(html.contains("Grandmother (mother side)"));
    assert!(html.contains(r#"value="Lola""#));
    assert!(html.contains("<td>Mother</td>"));
}

#[tokio::test]
async fn a_wrong_relation_or_student_is_an_error() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    let (status, _) = post(&router, &format!("/students/{ana}/relatives"), "relation=cousin&name=X").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = get(&router, "/students/p999").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn we_find_a_birth_place_in_wikidata_and_save_it() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    let (_, html) = get(&router, &format!("/people/{ana}/birthplace?back={ana}&q=madrid")).await;
    assert!(html.contains(r#"value="Q2807""#));
    assert!(html.contains("capital of Spain"));
    let (status, _) = post(
        &router,
        &format!("/people/{ana}/birthplace"),
        &format!("qid=Q2807&back={ana}"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let (_, html) = get(&router, "/students").await;
    assert!(html.contains("Madrid (Spain)"));
}

#[tokio::test]
async fn a_birth_place_can_be_only_text() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(&router, &format!("/people/{ana}/birthplace"), "local=Villarriba&back=").await;
    assert_eq!(
        state.graph.person(&ana).unwrap().birth_place.unwrap().label,
        "Villarriba"
    );
    post(&router, &format!("/people/{ana}/birthplace/clear"), "back=").await;
    assert_eq!(state.graph.person(&ana).unwrap().birth_place, None);
}

#[tokio::test]
async fn we_remove_a_student() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    let (_, location) = post(&router, &format!("/people/{ana}/delete"), "back=").await;
    assert_eq!(location, "/students");
    assert!(state.graph.students().unwrap().is_empty());
}

#[tokio::test]
async fn a_student_name_cannot_be_empty() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    let (status, _) = post(&router, &format!("/people/{ana}/name"), "name=&back=").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_chat_shows_the_answer_and_the_steps() {
    let query = "```sparql\nSELECT ?name WHERE { ?s a kg:Student ; kg:name ?name }\n```";
    let (state, router) = app(&[query, "The student is Ana."]);
    state.graph.add_student("Ana").unwrap();
    let (status, location) = post(&router, "/chat", "question=Who+is+in+the+class%3F").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location, "/chat");
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains("Who is in the class?"));
    assert!(html.contains("The student is Ana."));
    assert!(html.contains("How I found this"));
    assert!(html.contains("<summary>Time: "));
    assert!(html.contains("LLM writes the SPARQL query"));
    assert!(html.contains("Oxigraph runs the query"));
    assert!(html.contains("kg:Student"));
    post(&router, "/chat/reset", "").await;
    let (_, html) = get(&router, "/chat").await;
    assert!(!html.contains("The student is Ana."));
}

#[tokio::test]
async fn a_chat_error_is_shown_once() {
    let (_, router) = app(&[]);
    post(&router, "/chat", "question=Hello").await;
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains("The question failed"));
    let (_, html) = get(&router, "/chat").await;
    assert!(!html.contains("The question failed"));
}

#[tokio::test]
async fn the_graph_page_runs_a_query_and_shows_turtle() {
    let (state, router) = app(&[]);
    state.graph.add_student("Ana").unwrap();
    let (_, html) = get(&router, "/graph").await;
    assert!(html.contains("kg:Student"));
    let (_, html) = get(&router, "/graph?query=SELECT+%3Fn+WHERE+%7B+%3Fs+kg%3Aname+%3Fn+%7D").await;
    assert!(html.contains("<td>Ana</td>"));
    let (_, html) = get(&router, "/graph?query=NOT+SPARQL").await;
    assert!(html.contains(r#"class="error""#));
    let (status, turtle) = get(&router, "/graph.ttl").await;
    assert_eq!(status, StatusCode::OK);
    assert!(turtle.contains("@prefix kg:"));
}

#[tokio::test]
async fn the_family_graph_page_uses_rudof() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    state
        .graph
        .add_relative(
            &ana,
            kgrag_demo::relation::Relation::from_key("father").unwrap(),
            Some("Juan"),
        )
        .unwrap();
    let (status, html) = get(&router, &format!("/students/{ana}/graph?depth=2&engine=d3")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Family graph of Ana"));
    assert!(html.contains(&format!(
        r#"src="/students/{ana}/graph.html?depth=2&engine=d3&layout=layered"#
    )));
    assert!(html.contains("&quot;Juan&quot;"));
    let (status, diagram) = get(&router, &format!("/students/{ana}/graph.html?depth=2&engine=d3")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(diagram.contains("D3"));
    let (_, radial) = get(&router, &format!("/students/{ana}/graph.html?layout=radial")).await;
    assert!(radial.contains("twopi"));
    let (status, _) = get(&router, "/students/p99/graph").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_chat_can_use_the_fast_method() {
    let (state, router) = app(&["Ana."]);
    state.graph.add_student("Ana").unwrap();
    post(&router, "/chat", "question=Who%3F&mode=facts").await;
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains("Ana."));
    assert!(html.contains("Fast method"));
    assert!(html.contains(r#"<option value="facts">"#));
}

/// Send a form. Return the status and the body.
async fn post_body(router: &Router, uri: &str, form: &str) -> (StatusCode, String) {
    let request = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_string()))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

#[tokio::test]
async fn the_compare_page_has_two_panels() {
    let (_, router) = app(&[]);
    let (status, html) = get(&router, "/compare").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(r#"id="qA""#) && html.contains(r#"id="qB""#));
    assert!(html.contains(r#"<option value="verified" selected>"#));
    assert!(html.contains(r#"href="/compare""#));
}

#[tokio::test]
async fn a_compare_answer_does_not_change_the_chat() {
    let (state, router) = app(&["Ana <b>."]);
    state.graph.add_student("Ana").unwrap();
    let (status, html) = post_body(&router, "/compare/ask", "question=Who%3F&mode=facts").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Ana &lt;b&gt;."), "{html}");
    assert!(html.contains("Fast method"));
    assert!(state.turns.lock().await.is_empty());
    let (status, _) = post_body(&router, "/compare/ask", "question=+&mode=facts").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_strict_method_shows_the_checks() {
    use kgrag_demo::fakes::{lima, seville};
    let (state, router) = app(&[
        "Paco and Luis.\nCLAIMS\nBORN | Paco | Andalusia\nBORN | Luis | Andalusia",
        "Paco.\nCLAIMS\nBORN | Paco | Andalusia",
    ]);
    let paco = state.graph.add_student("Paco").unwrap();
    state.graph.set_birth_place(&paco, &seville()).unwrap();
    let luis = state.graph.add_student("Luis").unwrap();
    state.graph.set_birth_place(&luis, &lima()).unwrap();
    let (_, html) = post_body(&router, "/compare/ask", "question=Andaluc%C3%ADa%3F&mode=verified").await;
    assert!(html.contains(r#"<div class="a">Paco.</div>"#), "{html}");
    assert!(html.contains("VERIFIED"));
    assert!(html.contains("This was the first answer"));
    assert!(html.contains("Paco and Luis."));
    assert!(html.contains("Checks: 1 verified, 0 wrong."));
}

#[tokio::test]
async fn place_names_are_suggested_as_json() {
    let (_, router) = app(&[]);
    let (status, json) = get(&router, "/places/suggest?q=madrid").await;
    assert_eq!(status, StatusCode::OK);
    let items: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(items[0]["qid"], "Q2807");
    assert_eq!(items[0]["label"], "Madrid");
    let (_, json) = get(&router, "/places/suggest?q=m").await;
    assert_eq!(json, "[]");
}

#[tokio::test]
async fn the_birth_place_page_has_the_autocomplete() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    let (_, html) = get(&router, &format!("/people/{ana}/birthplace?back={ana}")).await;
    assert!(html.contains("/places/suggest?q="));
    assert!(html.contains(r#"id="pickQid""#));
}
