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

/// Send a form. Return the status and the page.
async fn post_page(router: &Router, uri: &str, form: &str) -> (StatusCode, String) {
    let request = Request::post(uri)
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(form.to_string()))
        .unwrap();
    let response = router.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, String::from_utf8(bytes.to_vec()).unwrap())
}

/// An app with two fake LLMs: "fake" (the default) and "other".
fn two_model_app(first: &[&str], second: &[&str]) -> (kgrag_demo::web::AppState, Router) {
    let graph = FamilyGraph::in_memory().unwrap();
    let state = App::with_models(
        graph,
        vec![(FakeLlm::new(first), false), (FakeLlm::named("other", second), true)],
        Arc::new(FakeWikidata::default()),
        true,
    );
    (state.clone(), router(state))
}

#[tokio::test]
async fn the_chat_can_use_another_llm() {
    let (state, router) = two_model_app(&["From the first LLM."], &["From the other LLM."]);
    state.graph.add_student("Ana").unwrap();
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains(r#"<select id="model" name="model" data-auto="#), "{html}");
    assert!(html.contains("other (cloud)"));
    post(&router, "/chat", "question=Who+is+Ana%3F&mode=facts&model=other").await;
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains("From the other LLM."), "{html}");
    assert!(html.contains("LLM: other"));
    // An unknown key uses the default LLM.
    post(&router, "/chat", "question=Who+is+Ana%3F&mode=facts&model=nobody").await;
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains("From the first LLM."));
}

#[tokio::test]
async fn the_router_chooses_the_method_and_the_llm() {
    // "fake" is local: the fast LLM. "other" is a cloud API: the strong LLM.
    let (state, router) = two_model_app(
        &["OPEN"],
        &[
            "TITLE: Ana\nSUMMARY: Ana is a student.",
            "- [80] Ana is the only student.",
            "All the families are small.",
        ],
    );
    state.graph.add_student("Ana").unwrap();
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains(">Automatic (router)</option>"));
    assert!(html.contains("fake · router: fast"), "{html}");
    assert!(html.contains("other (cloud) · router: strong"));
    assert!(html.contains("data-auto="));
    post(
        &router,
        "/chat",
        "question=What+do+the+families+have+in+common%3F&mode=auto",
    )
    .await;
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains("All the families are small."), "{html}");
    assert!(html.contains("Method: Automatic (router) → GraphRAG (communities) · LLM: other"));
    assert!(html.contains("The fast LLM sorted the question as an open question about the class."));
    assert!(html.contains("with the strong LLM (other)"));
}

#[tokio::test]
async fn the_compare_page_can_compare_two_llms() {
    let (state, router) = two_model_app(&["Answer A."], &["Answer B."]);
    state.graph.add_student("Ana").unwrap();
    let (_, html) = get(&router, "/compare").await;
    assert!(html.contains(r#"id="lA""#) && html.contains(r#"id="lB""#));
    assert!(html.contains("Same question, other LLM"));
    let (_, a) = post_body(&router, "/compare/ask", "question=Who+is+Ana%3F&mode=facts&model=fake").await;
    let (_, b) = post_body(&router, "/compare/ask", "question=Who+is+Ana%3F&mode=facts&model=other").await;
    assert!(a.contains("Answer A.") && a.contains("LLM: fake"), "{a}");
    assert!(b.contains("Answer B.") && b.contains("LLM: other"), "{b}");
    // The compare page does not change the chat.
    assert!(state.turns.lock().await.is_empty());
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
    assert_eq!(location, "/people");
    // The old list of students goes to the list of all people.
    let response = get_with(&router, "/students", &[]).await;
    assert_eq!(response.headers()["location"], "/people");
    let (_, html) = get(&router, "/people").await;
    assert!(html.contains(">Ana</a>"));
    assert!(html.contains(">Luis</a>"));
}

#[tokio::test]
async fn names_are_escaped() {
    let (_, router) = app(&[]);
    post(&router, "/students", "names=%3Cscript%3Ealert(1)").await;
    let (_, html) = get(&router, "/people").await;
    assert!(!html.contains("<script>alert"));
    assert!(html.contains("&lt;script&gt;alert(1)"));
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
    assert!(html.contains(">Mother</a>"));
}

#[tokio::test]
async fn we_go_to_the_father_and_add_his_father() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=father&name=Juan",
    )
    .await;
    let juan = state.graph.persons_named("Juan")[0].id.clone();

    // The student page has a link to the page of the father.
    let (_, html) = get(&router, &format!("/students/{ana}")).await;
    assert!(html.contains(&format!(r#"<a href="/people/{juan}""#)), "{html}");

    // The page of the father shows the student as his child.
    let (status, html) = get(&router, &format!("/people/{juan}")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("Juan"));
    assert!(html.contains(">Child</a>"), "{html}");
    assert!(html.contains(&format!(r#"action="/people/{juan}/relatives""#)));

    // Add the father of the father. We stay on the page of the father.
    let (status, location) = post(
        &router,
        &format!("/people/{juan}/relatives"),
        "relation=father&name=Paco",
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location, format!("/people/{juan}"));
    let (_, html) = get(&router, &location).await;
    assert!(html.contains(r#"value="Paco""#));

    // For the student, Paco is the grandfather on the father side.
    let (_, html) = get(&router, &format!("/students/{ana}")).await;
    assert!(html.contains("Grandfather (father side)"));

    // We can go one more step: the father of Paco.
    let paco = state.graph.persons_named("Paco")[0].id.clone();
    post(
        &router,
        &format!("/people/{paco}/relatives"),
        "relation=father&name=Tomas",
    )
    .await;
    let (_, html) = get(&router, &format!("/people/{paco}")).await;
    assert!(html.contains(r#"value="Tomas""#));
    // The chat facts also have the new link.
    let facts = state.graph.facts_text().unwrap();
    assert!(facts.contains("OTHER FAMILY LINKS"), "{facts}");
    assert!(facts.contains("Tomas"), "{facts}");
}

#[tokio::test]
async fn the_page_of_a_relative_is_also_in_spanish() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=mother&name=Rosa",
    )
    .await;
    let rosa = state.graph.persons_named("Rosa")[0].id.clone();
    let (_, html) = get(&router, &format!("/people/{rosa}?lang=es")).await;
    assert!(html.contains(">Hijo o hija</a>"), "{html}");
    assert!(html.contains("Las relaciones de abajo son desde el punto de vista de esta persona."));
}

#[tokio::test]
async fn removing_a_relative_goes_to_the_next_relative() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=father&name=Juan",
    )
    .await;
    let juan = state.graph.persons_named("Juan")[0].id.clone();
    post(
        &router,
        &format!("/people/{juan}/relatives"),
        "relation=father&name=Paco",
    )
    .await;
    let paco = state.graph.persons_named("Paco")[0].id.clone();
    let (_, location) = post(&router, &format!("/people/{paco}/delete"), &format!("back={juan}")).await;
    assert_eq!(location, format!("/people/{juan}"));
    assert!(state.graph.person(&paco).is_none());
    let (_, html) = get(&router, &format!("/people/{paco}")).await;
    assert!(html.contains("There is no person"));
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
    let (_, html) = get(&router, "/people").await;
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
    assert_eq!(location, "/people");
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
    let (status, location) = post(&router, "/chat", "question=Who+is+in+the+class%3F&mode=sparql").await;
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
    assert!(html.contains(r#"<option value="facts" title="#));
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
async fn the_examples_are_only_in_the_language_of_the_page() {
    let (_, router) = app(&[]);
    for path in ["/chat?lang=es", "/compare?lang=es"] {
        let (_, html) = get(&router, path).await;
        assert!(html.contains("¿Quién nació en España?"), "{path}");
        assert!(!html.contains("Who was born in Spain?"), "{path}");
    }
    let (_, html) = get(&router, "/compare?lang=en").await;
    assert!(html.contains(">Who was born in Andalucía?</button>"), "{html}");
    assert!(!html.contains("¿Quién nació en Andalucía?"));
}

#[tokio::test]
async fn a_relative_can_be_a_person_of_the_graph() {
    use kgrag_demo::relation::{Gender, Kind, Relation};
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    let luis = state.graph.add_student("Luis").unwrap();
    let juan = state
        .graph
        .add_relative(&ana, Relation::new(Kind::Parent, Gender::Male), Some("Juan"))
        .unwrap();
    let (_, page) = get(&router, &format!("/students/{luis}")).await;
    assert!(page.contains(r#"<option value="">A new person</option>"#), "{page}");
    assert!(page.contains(&format!(r#"<option value="{juan}">Juan: father of Ana</option>"#)));
    let (status, _) = post_body(
        &router,
        &format!("/students/{luis}/relatives"),
        &format!("relation=father&existing={juan}"),
    )
    .await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let fathers: Vec<String> = state
        .graph
        .relatives(&luis)
        .unwrap()
        .into_iter()
        .filter(|r| r.relation.kind == Kind::Parent)
        .map(|r| r.person.id)
        .collect();
    assert_eq!(fathers, [juan]);
    // On a student page, the merge card warns that it merges the student.
    assert!(page.contains("This card merges the student Luis."));
}

#[tokio::test]
async fn two_entries_of_the_same_person_can_merge() {
    use kgrag_demo::relation::{Gender, Kind, Relation};
    let (state, router) = app(&[]);
    let father = Relation::new(Kind::Parent, Gender::Male);
    let ana = state.graph.add_student("Ana").unwrap();
    let luis = state.graph.add_student("Luis").unwrap();
    let juan = state.graph.add_relative(&ana, father, Some("Juan")).unwrap();
    let other = state.graph.add_relative(&luis, father, None).unwrap();
    // The page of Juan offers the father of Luis.
    let (_, page) = get(&router, &format!("/people/{juan}")).await;
    assert!(page.contains("Same person"), "{page}");
    assert!(
        page.contains(&format!(
            r#"<option value="{other}">(no name): father of Luis</option>"#
        )),
        "{page}"
    );
    // The button opens a preview. The graph does not change.
    let (status, preview) = get(&router, &format!("/people/{juan}/merge?other={other}")).await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert!(preview.contains("Nothing changed yet."), "{preview}");
    assert!(preview.contains("Confirm the merge"));
    assert!(state.graph.person(&other).is_some());
    let (status, html) = post_body(&router, &format!("/people/{juan}/merge"), &format!("other={other}")).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(
        html.contains(&format!("person:{other} is now the same node as person:{juan}.")),
        "{html}"
    );
    assert!(html.contains("Juan: father of Ana, father of Luis"), "{html}");
    let relatives = state.graph.relatives(&ana).unwrap();
    assert!(
        relatives
            .iter()
            .any(|r| r.person.id == luis && r.relation.kind == Kind::Sibling)
    );
    // A merge with a sibling is an error.
    let (status, html) = post_body(&router, &format!("/people/{ana}/merge"), &format!("other={luis}")).await;
    assert_ne!(status, StatusCode::OK);
    assert!(html.contains("They are different persons"), "{html}");
}

#[tokio::test]
async fn the_methods_have_short_names_and_a_help_text() {
    let (_, router) = app(&[]);
    let (_, html) = get(&router, "/chat").await;
    assert!(
        html.contains(r#"<option value="graph" selected title="The code finds the answer in the graph"#),
        "{html}"
    );
    assert!(html.contains(r#"data-help="The LLM writes a SPARQL query for the class graph."#));
    assert!(html.contains(">Graph first</option>") && html.contains(">Vector RAG</option>"));
    assert!(html.contains(r#"id="modeHelp""#));
    let (_, html) = get(&router, "/chat?lang=es").await;
    assert!(html.contains(">Primero el grafo</option>"), "{html}");
    assert!(html.contains("0 o 1 llamadas al LLM."));
}

#[tokio::test]
async fn each_answer_shows_its_method_and_its_llm() {
    let (state, router) = app(&["Ana was born in Madrid."]);
    state.graph.add_student("Ana").unwrap();
    post(&router, "/chat", "question=Where+was+Ana+born%3F&mode=facts").await;
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains("Method: All facts as text · LLM: fake"), "{html}");
}

#[tokio::test]
async fn the_graphrag_method_shows_the_communities_and_the_search() {
    let (state, router) = app(&[
        "TITLE: The family of Ana\nSUMMARY: Ana and her father Paco.",
        "Paco is the father of Ana.",
    ]);
    let ana = state.graph.add_student("Ana").unwrap();
    let father =
        kgrag_demo::relation::Relation::new(kgrag_demo::relation::Kind::Parent, kgrag_demo::relation::Gender::Male);
    state.graph.add_relative(&ana, father, Some("Paco")).unwrap();
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains(">GraphRAG (communities)</option>"));
    post(&router, "/chat", "question=Who+is+the+father+of+Ana%3F&mode=graphrag").await;
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains("Paco is the father of Ana."), "{html}");
    assert!(html.contains("Local search: the question names Ana."), "{html}");
    assert!(html.contains("The family of Ana"));
    assert!(html.contains("Louvain"));
}

#[tokio::test]
async fn the_compare_page_has_two_panels() {
    let (_, router) = app(&[]);
    let (status, html) = get(&router, "/compare").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(r#"id="qA""#) && html.contains(r#"id="qB""#));
    // A: the graph-first method. B: the LLM writes SPARQL. The page compares them.
    assert!(html.contains(r#"<option value="graph" selected title="#));
    assert!(html.contains(r#"<option value="sparql" selected title="#));
    // Each panel shows the help of its method under the list.
    assert!(html.contains(r#"id="hA""#) && html.contains(r#"id="hB""#));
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
async fn the_grounding_phase_corrects_the_answer_and_explains_the_checks() {
    use kgrag_demo::fakes::{lima, seville};
    let (state, router) = app(&[
        // 1. The fast method answers. Luis is wrong: he was born in Lima.
        "Paco and Luis were born in Andalusia.",
        // 2. The LLM lists the facts.
        r#"{"facts": [{"type": "born", "person": "Paco", "place": "Andalusia"}, {"type": "born", "person": "Luis", "place": "Andalusia"}]}"#,
        // 3. The LLM corrects the answer with the report.
        "Paco was born in Andalusia.",
        // 4. The LLM lists the facts of the new answer.
        r#"{"facts": [{"type": "born", "person": "Paco", "place": "Andalusia"}]}"#,
    ]);
    let paco = state.graph.add_student("Paco").unwrap();
    state.graph.set_birth_place(&paco, &seville()).unwrap();
    let luis = state.graph.add_student("Luis").unwrap();
    state.graph.set_birth_place(&luis, &lima()).unwrap();
    let form = "question=Who+was+born+in+Andaluc%C3%ADa%3F&mode=facts&ground=1";
    let (status, html) = post_body(&router, "/compare/ask", form).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(
        html.contains(r#"<div class="a">Paco was born in Andalusia.</div>"#),
        "{html}"
    );
    assert!(html.contains("Grounding: 1 facts: 1 verified, 0 wrong, 0 cannot check. Missing people: 0."));
    assert!(html.contains("This was the first answer"));
    assert!(html.contains("Paco and Luis were born in Andalusia."));
    // The explanation of the first check of Luis: the graph and the regions.
    assert!(html.contains("Luis was born in Lima (wd:Q2868) (kg:bornIn)."), "{html}");
    assert!(html.contains("Lima is in: Peru, South America (kg:locatedIn, from Wikidata)."));
    assert!(html.contains("declared by the class"));
    assert!(html.contains("Open the query"));
}

#[tokio::test]
async fn the_wikidata_method_shows_the_linked_ids_and_the_corrections() {
    use kgrag_demo::fakes::{lima, madrid};
    let (state, router) = app(&[
        "```sparql\nSELECT ?p WHERE { VALUES ?p { wd:Q1234567 } ?p wdt:P1082 ?n }\n```",
        "```sparql\nSELECT ?place ?population WHERE { VALUES ?place { wd:Q2807 wd:Q2868 } ?place wdt:P1082 ?population . } LIMIT 50\n```",
        "Ana and Luis.",
    ]);
    for (name, place) in [("Ana", madrid()), ("Luis", lima())] {
        let id = state.graph.add_student(name).unwrap();
        state.graph.set_birth_place(&id, &place).unwrap();
    }
    let form = "question=Who+was+born+in+a+city+with+more+than+1+million+people%3F&mode=wikidata";
    let (status, html) = post_body(&router, "/compare/ask", form).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains(r#"<div class="a">Ana and Luis.</div>"#), "{html}");
    assert!(html.contains("wd:Q2807 = Madrid. Born there: Ana."));
    assert!(html.contains("The query uses identifiers that are not in LINKED ITEMS: wd:Q1234567."));
    assert!(html.contains("3. Wikidata gave 2 rows:"));
    assert!(html.contains("/sparql?target=wikidata&amp;query="));
    // The method is in the menu of the chat page.
    let (_, chat) = get(&router, "/chat").await;
    assert!(chat.contains(r#"<option value="wikidata""#), "{chat}");
}

#[tokio::test]
async fn with_no_grounding_the_answer_is_not_checked() {
    let (state, router) = app(&["Paco."]);
    state.graph.add_student("Paco").unwrap();
    let (_, html) = post_body(&router, "/compare/ask", "question=Who%3F&mode=facts").await;
    assert!(!html.contains("Grounding:"), "{html}");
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
    assert!(html.contains("/places/suggest?lang=en&q="));
    assert!(html.contains(r#"id="pickQid""#));
}

/// Send a GET request with headers. Return the response.
async fn get_with(router: &Router, uri: &str, headers: &[(&str, &str)]) -> axum::response::Response {
    let mut request = Request::get(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    router
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

async fn text_of(response: axum::response::Response) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn the_page_language_comes_from_the_browser() {
    let (_, router) = app(&[]);
    let response = get_with(&router, "/people", &[("accept-language", "es-ES,es;q=0.9,en;q=0.8")]).await;
    assert_eq!(response.headers()["content-language"], "es");
    assert!(response.headers()["vary"].to_str().unwrap().contains("Accept-Language"));
    let html = text_of(response).await;
    assert!(html.contains(r#"<html lang="es">"#));
    assert!(html.contains("<h1>Personas</h1>"));
    // The button offers the other language.
    assert!(html.contains(r#"href="/lang/en""#));

    let response = get_with(&router, "/people", &[]).await;
    assert_eq!(response.headers()["content-language"], "en");
    assert!(text_of(response).await.contains("<h1>People</h1>"));
}

#[tokio::test]
async fn the_cookie_wins_over_the_browser_and_the_url_wins_over_the_cookie() {
    let (_, router) = app(&[]);
    let es_browser = ("accept-language", "es");
    let response = get_with(&router, "/", &[es_browser, ("cookie", "lang=en")]).await;
    assert_eq!(response.headers()["content-language"], "en");
    let response = get_with(&router, "/?lang=es", &[("cookie", "lang=en")]).await;
    assert_eq!(response.headers()["content-language"], "es");
}

#[tokio::test]
async fn the_language_button_sets_a_cookie_and_goes_back() {
    let (_, router) = app(&[]);
    let response = get_with(&router, "/lang/es?back=%2Fstudents%3Fx%3D1", &[]).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()["location"], "/students?x=1");
    let cookie = response.headers()["set-cookie"].to_str().unwrap();
    assert!(cookie.starts_with("lang=es;"), "{cookie}");
    assert!(cookie.contains("Path=/"));

    // Without `back`, we use the Referer. Without both, we go home.
    let response = get_with(&router, "/lang/en", &[("referer", "http://localhost:3000/chat")]).await;
    assert_eq!(response.headers()["location"], "/chat");
    let response = get_with(&router, "/lang/en", &[]).await;
    assert_eq!(response.headers()["location"], "/");
}

#[tokio::test]
async fn the_language_button_does_not_go_to_other_servers() {
    let (_, router) = app(&[]);
    for back in ["%2F%2Fevil.example", "https%3A%2F%2Fevil.example", "%2F%5Cevil.example"] {
        let response = get_with(&router, &format!("/lang/es?back={back}"), &[]).await;
        assert_eq!(response.headers()["location"], "/", "{back}");
    }
    let response = get_with(&router, "/lang/fr", &[]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn errors_are_in_the_language_of_the_page() {
    let (_, router) = app(&[]);
    let response = get_with(&router, "/students/p99", &[("accept-language", "es")]).await;
    assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    let html = text_of(response).await;
    assert!(html.contains("Algo salió mal"), "{html}");
    assert!(
        html.contains("No hay ninguna persona con el identificador &#39;p99&#39;."),
        "{html}"
    );
}

#[tokio::test]
async fn the_family_and_the_places_are_in_spanish() {
    use kgrag_demo::fakes::seville;
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    state.graph.set_birth_place(&ana, &seville()).unwrap();
    state
        .graph
        .add_relative(
            &ana,
            kgrag_demo::relation::Relation::from_key("grandmother-mother-side").unwrap(),
            Some("Rosa"),
        )
        .unwrap();
    let html = text_of(get_with(&router, &format!("/students/{ana}?lang=es"), &[]).await).await;
    assert!(html.contains("Sevilla (España)"), "{html}");
    assert!(html.contains("Abuela (lado de la madre)"));
    assert!(html.contains("Añadir un familiar"));
}

#[tokio::test]
async fn the_grounding_is_in_spanish_and_finds_missing_people() {
    use kgrag_demo::fakes::seville;
    let (state, router) = app(&[
        "Paco nació en Andalucía.",
        r#"{"facts": [{"type": "born", "person": "Paco", "place": "Andalucía"}]}"#,
        "Paco y Lola nacieron en Andalucía.",
        r#"{"facts": [{"type": "born", "person": "Paco", "place": "Andalucía"}, {"type": "born", "person": "Lola", "place": "Andalucía"}]}"#,
    ]);
    for name in ["Paco", "Lola"] {
        let id = state.graph.add_student(name).unwrap();
        state.graph.set_birth_place(&id, &seville()).unwrap();
    }
    let request = Request::post("/compare/ask?lang=es")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from(
            "question=%C2%BFQui%C3%A9n+naci%C3%B3+en+Andaluc%C3%ADa%3F&mode=facts&ground=1",
        ))
        .unwrap();
    let html = text_of(router.clone().oneshot(request).await.unwrap()).await;
    // The first answer forgot Lola. The fixed query of the graph-first method found her.
    assert!(html.contains("FALTA"), "{html}");
    assert!(html.contains("Lola no está en la respuesta"));
    assert!(html.contains("La consulta fija del método «primero el grafo» da: Lola, Paco."));
    assert!(html.contains("Paco y Lola nacieron en Andalucía."));
    assert!(html.contains("VERIFICADO"));
    assert!(html.contains("El LLM lista los hechos de la respuesta"));
}

/// A fake Gemini API: it accepts only the key "AIzaGOOD".
async fn fake_gemini() -> String {
    use axum::routing::{get as get_route, post as post_route};
    async fn chat(
        headers: axum::http::HeaderMap,
        axum::Json(body): axum::Json<serde_json::Value>,
    ) -> axum::response::Response {
        use axum::response::IntoResponse;
        if headers["authorization"] != "Bearer AIzaGOOD" {
            let error = serde_json::json!([{"error": {"code": 400, "message": "API key not valid. Please pass a valid API key.", "status": "INVALID_ARGUMENT"}}]);
            return (StatusCode::BAD_REQUEST, axum::Json(error)).into_response();
        }
        let question = body["messages"][0]["content"].as_str().unwrap_or("").to_string();
        axum::Json(serde_json::json!({"choices": [{"message": {"role": "assistant", "content": format!("Hola! ({question})")}}]})).into_response()
    }
    let router = Router::new()
        .route("/v1beta/openai/chat/completions", post_route(chat))
        .route(
            "/v1beta/openai/models",
            get_route(|| async { axum::Json(serde_json::json!({"data": [{"id": "models/gemini-flash-latest"}]})) }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    format!("http://{address}/v1beta/openai")
}

fn debug_app(base_url: &str, key: &str) -> Router {
    let lookup = |k: &str| match k {
        "LLM_PROVIDER" => Some("gemini".to_string()),
        "LLM_BASE_URL" => Some(base_url.to_string()),
        "GEMINI_API_KEY" => Some(key.to_string()),
        "LLM_MODELS" => Some("ollama:qwen2.5:7b, openai:gpt-x".to_string()),
        _ => None,
    };
    let config = kgrag_demo::llm::LlmConfig::from_lookup(lookup).unwrap();
    let specs = kgrag_demo::llm::model_specs(&config, lookup);
    let state = App::from_config(
        FamilyGraph::in_memory().unwrap(),
        kgrag_demo::llm::ModelList::from_specs(&specs),
        Arc::new(FakeWikidata::default()),
        true,
        Arc::new(kgrag_demo::embed::WordEmbedder),
        kgrag_demo::web::IndexFiles::default(),
    );
    router(state)
}

#[tokio::test]
async fn the_debug_page_shows_the_settings_but_not_the_key() {
    let url = fake_gemini().await;
    let router = debug_app(&url, "AIzaGOOD");
    let (status, html) = get(&router, "/debug").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("gemini-flash-latest"));
    assert!(
        html.contains("8 characters, from the variable GEMINI_API_KEY"),
        "{html}"
    );
    assert!(!html.contains("AIzaGOOD"));
}

#[tokio::test]
async fn the_debug_page_shows_each_model_of_llm_models() {
    let url = fake_gemini().await;
    let router = debug_app(&url, "AIzaGOOD");
    let (_, html) = get(&router, "/debug").await;
    assert!(
        html.contains(r#"<option value="ollama:qwen2.5:7b" title="Local model: the class data stays on this computer." data-help="Local model: the class data stays on this computer.">ollama / qwen2.5:7b · router: strong</option>"#),
        "{html}"
    );
    // The OpenAI model has no key: it is in the list, but it cannot be chosen.
    assert!(html.contains("openai:gpt-x"));
    assert!(html.contains("disabled"));
    assert!(html.contains("OPENAI_API_KEY"));
    let (_, html) = get(&router, "/debug?model=ollama%3Aqwen2.5%3A7b").await;
    assert!(html.contains("<code>qwen2.5:7b</code>"), "{html}");
    assert!(html.contains(r#"name="model" value="ollama:qwen2.5:7b""#));
}

#[tokio::test]
async fn the_debug_page_sends_a_request_and_shows_the_details() {
    let url = fake_gemini().await;
    let router = debug_app(&url, "AIzaGOOD");
    let (_, html) = post_body(&router, "/debug", "action=chat&question=Hi").await;
    assert!(html.contains("It works."), "{html}");
    assert!(html.contains("Hola! (Hi)"));
    assert!(html.contains("200 OK"));
    assert!(html.contains("Bearer [hidden]"));
    assert!(html.contains("Bearer $GEMINI_API_KEY"));
    assert!(!html.contains("AIzaGOOD"));

    let (_, html) = post_body(&router, "/debug", "action=models").await;
    assert!(html.contains("<pre>gemini-flash-latest</pre>"), "{html}");
}

#[tokio::test]
async fn the_debug_page_shows_the_error_of_the_api() {
    let url = fake_gemini().await;
    let router = debug_app(&url, "AIzaWRONG");
    let (_, html) = post_body(&router, "/debug", "action=chat&question=Hi").await;
    assert!(html.contains("400 Bad Request"), "{html}");
    assert!(html.contains("API key not valid. Please pass a valid API key. (INVALID_ARGUMENT)"));
    assert!(!html.contains("AIzaWRONG"));
    // The page also works in Spanish.
    let (_, html) = post_body(&router, "/debug?lang=es", "action=chat&question=Hi").await;
    assert!(html.contains("Falló:"));
}

#[tokio::test]
async fn the_rules_page_shows_the_rules_and_the_inferred_triples() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=aunt-mother-side&name=Eva",
    )
    .await;
    let (status, html) = get(&router, "/rules").await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("RULE { ?x kg:hasAunt ?u }"), "{html}");
    // The ontology and the rules that come from its axioms.
    assert!(html.contains("The OWL ontology"));
    assert!(html.contains("# kg:hasSibling a owl:SymmetricProperty"));
    let response = get_with(&router, "/ontology.ttl", &[]).await;
    assert_eq!(response.headers()["content-type"], "text/turtle; charset=utf-8");
    assert!(text_of(response).await.contains("owl:equivalentProperty schema:parent"));
    // The schema.org mappings: off at the start, then on.
    assert!(html.contains("Switch on the schema.org mappings"));
    assert!(html.contains("RULE { ?x schema:parent ?y } WHERE { ?x kg:hasParent ?y }"));
    let (status, location) = post(&router, "/rules/mappings", "on=on").await;
    assert_eq!((status, location.as_str()), (StatusCode::SEE_OTHER, "/rules#mappings"));
    assert!(state.graph.schema_mappings());
    let (_, html) = get(&router, "/rules").await;
    assert!(html.contains("Switch off the schema.org mappings"));
    assert!(html.contains("<code>schema:parent</code>"), "{html}");
    post(&router, "/rules/mappings", "on=off").await;
    assert!(!state.graph.schema_mappings());
    assert!(
        html.contains("<code>kg:hasAunt</code></td><td class=\"num\">1</td>"),
        "{html}"
    );
    // The link runs a SPARQL query that finds the aunt.
    let (_, html) = get(
        &router,
        "/graph?query=SELECT%20%3Fa%20WHERE%20%7B%20%3Fs%20kg%3AhasAunt%2Fkg%3Aname%20%3Fa%20%7D",
    )
    .await;
    assert!(html.contains("Eva"));
    let (_, html) = get(&router, "/rules?lang=es").await;
    assert!(html.contains("Reglas de la familia"));
}

#[tokio::test]
async fn a_relative_also_has_a_family_graph() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=father&name=Juan",
    )
    .await;
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=brother&name=Leo",
    )
    .await;
    let juan = state.graph.persons_named("Juan")[0].id.clone();
    let leo = state.graph.persons_named("Leo")[0].id.clone();

    // The page of the father links to his graph under /people.
    let (_, html) = get(&router, &format!("/people/{juan}")).await;
    assert!(html.contains(&format!(r#"href="/people/{juan}/graph""#)), "{html}");
    let (status, html) = get(&router, &format!("/people/{juan}/graph?depth=1&engine=d3")).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("Family graph of Juan"));
    assert!(html.contains(&format!(r#"src="/people/{juan}/graph.html?depth=1"#)));
    // His child, Ana, is in the graph.
    assert!(html.contains("&quot;Ana&quot;"), "{html}");
    let (status, diagram) = get(&router, &format!("/people/{juan}/graph.html?depth=1&engine=d3")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(diagram.contains("D3"));

    // The link Ana -> Leo is stored in one direction only. The graph of Leo still shows Ana.
    let (status, html) = get(&router, &format!("/people/{leo}/graph?depth=1&engine=d3")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("&quot;Ana&quot;"), "{html}");
}

#[tokio::test]
async fn the_family_graph_shows_the_inferred_links_or_only_the_declared_links() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=grandfather-father-side&name=Paco",
    )
    .await;

    // By default, the graph has the inferred links.
    let (status, html) = get(&router, &format!("/students/{ana}/graph?depth=1&engine=d3")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("http://example.org/kg#hasGrandfather"), "{html}");
    assert!(html.contains(r#"<option value="inferred" selected>Declared and inferred</option>"#));
    assert!(!html.contains("view=declared"));

    // With view=declared, the graph has only the stored links.
    let (_, html) = get(
        &router,
        &format!("/students/{ana}/graph?depth=1&engine=d3&view=declared"),
    )
    .await;
    assert!(!html.contains("http://example.org/kg#hasGrandfather"), "{html}");
    assert!(html.contains("http://example.org/kg#hasParent"));
    assert!(html.contains(r#"<option value="declared" selected>Only declared</option>"#));
    // The diagram frame keeps the choice.
    assert!(html.contains(&format!(r#"src="/students/{ana}/graph.html?depth=1&engine=d3"#)));
    assert!(html.contains("view=declared\""), "{html}");
    let (status, _) = get(&router, &format!("/students/{ana}/graph.html?depth=1&view=declared")).await;
    assert_eq!(status, StatusCode::OK);
}

/// Encode a text for a URL, for the tests.
fn enc(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn the_sparql_page_runs_a_query_on_the_inferred_or_the_declared_facts() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=grandmother-mother-side&name=Lola",
    )
    .await;
    let query = enc("SELECT ?g WHERE { ?s kg:hasGrandmother/kg:name ?g }");

    let (status, html) = get(&router, &format!("/sparql?target=graph&query={query}")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains("<td>Lola</td>"), "{html}");
    assert!(html.contains("1 results in"));

    // The stored facts have no kg:hasGrandmother. Only the rules add it.
    let (_, html) = get(&router, &format!("/sparql?target=declared&query={query}")).await;
    assert!(!html.contains("<td>Lola</td>"));
    assert!(html.contains(r#"<option value="declared" selected>"#));

    // An error is shown on the page.
    let (_, html) = get(&router, &format!("/sparql?query={}", enc("SELECT WHERE {"))).await;
    assert!(html.contains(r#"class="error""#), "{html}");
}

#[tokio::test]
async fn the_sparql_page_can_ask_wikidata() {
    let (_, router) = app(&[]);
    let query = enc("SELECT ?name WHERE { wd:Q2807 rdfs:label ?name }");
    let (_, html) = get(&router, &format!("/sparql?target=wikidata&query={query}")).await;
    assert!(html.contains("<td>Madrid</td>"), "{html}");
}

#[tokio::test]
async fn the_sparql_page_shows_the_queries_of_the_chat() {
    let llm_query = "```sparql\nSELECT ?name WHERE { ?s a kg:Student ; kg:name ?name }\n```";
    let (state, router) = app(&[llm_query, "The student is Ana."]);
    state.graph.add_student("Ana").unwrap();
    let (_, html) = get(&router, "/sparql").await;
    assert!(html.contains("The system has run no query yet."));
    post(&router, "/chat", "question=Who+is+in+the+class%3F&mode=sparql").await;

    let (_, html) = get(&router, "/sparql").await;
    assert!(html.contains("Chat: the query of the LLM"), "{html}");
    assert!(html.contains("1 results"));
    assert!(html.contains("SELECT ?name WHERE { ?s a kg:Student ; kg:name ?name }"));
    // The link opens the same query in the editor.
    let link = format!(
        "/sparql?target=graph&query={}",
        enc("SELECT ?name WHERE { ?s a kg:Student ; kg:name ?name }")
    );
    assert!(html.contains(&link), "{html}");
    let (_, html) = get(&router, "/sparql?lang=es").await;
    assert!(html.contains("Chat: la consulta del LLM"));
}

#[tokio::test]
async fn the_diagram_marks_the_inferred_links_only_in_the_inferred_view() {
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    post(
        &router,
        &format!("/students/{ana}/relatives"),
        "relation=father&name=Juan",
    )
    .await;
    let (status, html) = get(&router, &format!("/students/{ana}/graph.html?depth=1&engine=d3")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.contains(r#""lineStyle":"dashed""#), "{html}");
    assert!(html.contains(r#""color":"blue""#));
    let (_, html) = get(
        &router,
        &format!("/students/{ana}/graph.html?depth=1&engine=d3&view=declared"),
    )
    .await;
    assert!(!html.contains(r#""lineStyle":"dashed""#));
    let (_, page) = get(&router, &format!("/students/{ana}/graph")).await;
    assert!(page.contains("The inferred links are blue and dashed."));
}

#[tokio::test]
async fn the_graph_first_method_finds_the_cities_in_a_region_with_no_llm() {
    // The LLM has no replies: this question needs no LLM call.
    let (state, router) = app(&[]);
    let ana = state.graph.add_student("Ana").unwrap();
    state
        .graph
        .set_birth_place(&ana, &kgrag_demo::fakes::seville())
        .unwrap();
    let (status, html) = post_body(
        &router,
        "/compare/ask",
        "question=Who+was+born+in+Andaluc%C3%ADa%3F&mode=graph",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("People born in Andalusia: 1."), "{html}");
    assert!(html.contains("Ana (student): Seville"));
    assert!(html.contains("by the code, with no LLM call"));
    assert!(html.contains("kg:locatedIn"));
    // The page also works in Spanish.
    let (_, html) = post_body(
        &router,
        "/compare/ask?lang=es",
        "question=%C2%BFQui%C3%A9n+naci%C3%B3+en+Andaluc%C3%ADa%3F&mode=graph",
    )
    .await;
    assert!(html.contains("Personas nacidas en Andalucía: 1."), "{html}");
    assert!(html.contains("La consulta SPARQL fija"));
}

#[tokio::test]
async fn the_rag_method_shows_the_texts_that_it_found() {
    let (state, router) = app(&["Ana was born in Seville."]);
    let ana = state.graph.add_student("Ana").unwrap();
    state
        .graph
        .set_birth_place(&ana, &kgrag_demo::fakes::seville())
        .unwrap();
    let (status, html) = post_body(&router, "/compare/ask", "question=Where+was+Ana+born%3F&mode=rag").await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("Ana was born in Seville."));
    assert!(html.contains("The vector search found"));
    assert!(
        html.contains("Ana (person:p1) is a student of the course My class."),
        "{html}"
    );
    let (_, html) = get(&router, "/chat").await;
    assert!(html.contains(r#"<option value="rag" title="#));
}

#[tokio::test]
async fn we_add_a_person_with_a_gender_and_a_course() {
    let (state, router) = app(&[]);
    let (_, location) = post(&router, "/courses", "name=Knowledge+Graphs").await;
    assert_eq!(location, "/courses/c1");
    let (status, location) = post(&router, "/people", "name=Eva&gender=female&course=c1").await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    let eva = location.trim_start_matches("/people/").to_string();
    let person = state.graph.person(&eva).unwrap();
    assert_eq!(person.gender, Some(kgrag_demo::relation::Gender::Female));
    assert!(person.is_student);
    // A person with no course is not a student.
    post(&router, "/people", "name=Jose&gender=male&course=").await;
    let jose = state.graph.persons_named("Jose")[0].clone();
    assert!(!jose.is_student);
    let (_, html) = get(&router, "/people").await;
    assert!(html.contains(">Eva</a>") && html.contains(">Jose</a>"));
    assert!(html.contains(r#"<a href="/courses/c1">Knowledge Graphs</a>"#));
    // The filter shows only the people of the course.
    let (_, html) = get(&router, "/people?course=c1").await;
    assert!(html.contains(">Eva</a>") && !html.contains(">Jose</a>"));
}

#[tokio::test]
async fn a_course_has_details_a_teacher_an_institution_and_a_location() {
    let (state, router) = app(&[]);
    let c = state.graph.add_course("KG").unwrap();
    post(
        &router,
        &format!("/courses/{c}"),
        "name=Knowledge+Graphs&year=2026-2027&description=RDF",
    )
    .await;
    // A new person becomes the teacher.
    post(&router, &format!("/courses/{c}/teacher"), "existing=&name=Jose").await;
    // The institution comes from Wikidata (the fake one).
    let (_, html) = get(&router, &format!("/courses/{c}/institution?q=university")).await;
    assert!(html.contains(r#"value="Q99999""#), "{html}");
    assert!(html.contains("/suggest/item"));
    post(&router, &format!("/courses/{c}/institution"), "qid=Q99999").await;
    // The location is a place, as a birth place.
    post(&router, &format!("/courses/{c}/location"), "qid=Q2807").await;
    let course = state.graph.course(&c).unwrap();
    assert_eq!(course.name, "Knowledge Graphs");
    assert_eq!(course.year.as_deref(), Some("2026-2027"));
    assert_eq!(course.teacher.unwrap().display_name(), "Jose");
    assert_eq!(course.institution.unwrap().label, "Demo University");
    assert_eq!(course.location.unwrap().label, "Madrid");
    let (_, html) = get(&router, "/courses?lang=es").await;
    assert!(html.contains("Universidad de Demostración"), "{html}");
    // An institution can be only text.
    post(&router, &format!("/courses/{c}/institution"), "local=My+School").await;
    assert!(state.graph.course(&c).unwrap().institution.unwrap().qid().is_none());
    // Remove the course: the teacher stays.
    post(&router, &format!("/courses/{c}/delete"), "").await;
    assert!(state.graph.courses().is_empty());
    assert_eq!(state.graph.persons_named("Jose").len(), 1);
}

#[tokio::test]
async fn we_import_the_students_of_a_course_from_a_csv_table() {
    let (state, router) = app(&[]);
    let c = state.graph.add_course("Knowledge Graphs").unwrap();
    let ana = state.graph.add_person(Some("Ana"), None).unwrap();
    state.graph.enroll(&ana, &c).unwrap();
    let luis = state.graph.add_person(Some("Luis"), None).unwrap();
    // The page has the file input and the text area.
    let (_, html) = get(&router, &format!("/courses/{c}")).await;
    assert!(html.contains(r#"type="file""#) && html.contains(r#"name="csv""#));
    // Apellidos;Nombre / García;Ana María / Pérez;Luis / Ruiz;Eva
    let csv = "csv=Apellidos%3BNombre%0AGarc%C3%ADa%3BAna+Mar%C3%ADa%0AP%C3%A9rez%3BLuis%0ARuiz%3BEva";
    let (status, html) = post_page(&router, &format!("/courses/{c}/import"), csv).await;
    assert_eq!(status, StatusCode::OK, "{html}");
    assert!(html.contains("Nothing changed yet."));
    assert!(html.contains("Already in the course: do nothing"));
    assert!(html.contains("The graph has a person with this name. Is it the same person?"));
    assert!(html.contains(&format!(r#"<option value="{luis}">"#)));
    assert_eq!(state.graph.course(&c).unwrap().students, 1);
    // Confirm: skip Ana, use the Luis of the graph, add Eva.
    let form = format!("name_0=Ana&choice_0=skip&name_1=Luis&choice_1={luis}&name_2=Eva&choice_2=new");
    let (status, location) = post(&router, &format!("/courses/{c}/import/confirm"), &form).await;
    assert_eq!(status, StatusCode::SEE_OTHER);
    assert_eq!(location, format!("/courses/{c}"));
    let names: Vec<String> = state
        .graph
        .course_students(&c)
        .unwrap()
        .iter()
        .map(|p| p.display_name())
        .collect();
    assert_eq!(names, ["Ana", "Eva", "Luis"]);
    assert_eq!(state.graph.people().len(), 3);
}

#[tokio::test]
async fn a_person_gets_an_occupation_from_wikidata() {
    let (state, router) = app(&[]);
    let jose = state.graph.add_person(Some("Jose"), None).unwrap();
    let (_, html) = get(&router, &format!("/people/{jose}")).await;
    assert!(html.contains(&format!(r#"href="/people/{jose}/occupation""#)));
    let (_, json) = get(&router, "/suggest/occupation?q=engin").await;
    assert!(json.contains(r#""qid":"Q81096""#), "{json}");
    let (_, html) = get(&router, &format!("/people/{jose}/occupation?q=engineer")).await;
    assert!(html.contains(r#"value="Q81096""#));
    post(&router, &format!("/people/{jose}/occupation"), "qid=Q81096").await;
    post(&router, &format!("/people/{jose}/occupation"), "local=Beekeeper").await;
    let (_, html) = get(&router, &format!("/people/{jose}?lang=es")).await;
    assert!(html.contains("ingeniero"), "{html}");
    assert!(html.contains("Beekeeper"));
    let iri = "http%3A%2F%2Fwww.wikidata.org%2Fentity%2FQ81096";
    post(
        &router,
        &format!("/people/{jose}/occupation/remove"),
        &format!("iri={iri}"),
    )
    .await;
    assert_eq!(state.graph.person(&jose).unwrap().occupations.len(), 1);
}

#[tokio::test]
async fn a_person_can_be_enrolled_and_removed_from_a_course() {
    let (state, router) = app(&[]);
    let c = state.graph.add_course("Knowledge Graphs").unwrap();
    let eva = state.graph.add_person(Some("Eva"), None).unwrap();
    post(&router, &format!("/people/{eva}/courses"), &format!("course={c}")).await;
    assert!(state.graph.person(&eva).unwrap().is_student);
    post(&router, &format!("/people/{eva}/gender"), "gender=female").await;
    assert_eq!(
        state.graph.person(&eva).unwrap().gender,
        Some(kgrag_demo::relation::Gender::Female)
    );
    post(&router, &format!("/people/{eva}/courses/{c}/remove"), "").await;
    assert!(!state.graph.person(&eva).unwrap().is_student);
    // A person from the course page.
    post(
        &router,
        &format!("/courses/{c}/students"),
        &format!("existing={eva}&name="),
    )
    .await;
    post(&router, &format!("/courses/{c}/students"), "existing=&name=Luis").await;
    assert_eq!(state.graph.course(&c).unwrap().students, 2);
}
