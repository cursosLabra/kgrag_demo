//! The web server: routes and handlers.

pub mod html;

use crate::chat::{ChatEngine, Mode, Turn};
use crate::error::Error;
use crate::graph::{FamilyGraph, is_person_id};
use crate::llm::Llm;
use crate::relation::Relation;
use crate::viz::{self, DiagramOptions};
use crate::wikidata::{Place, PlaceService};
use axum::Router;
use axum::extract::{Form, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::Mutex;

/// The shared state of the web server.
pub struct App {
    pub graph: FamilyGraph,
    pub places: Arc<dyn PlaceService>,
    pub engine: ChatEngine,
    pub wikidata_on: bool,
    /// The turns of the conversation. There is one conversation for the class.
    pub turns: Mutex<Vec<Turn>>,
    /// The last chat error, to show on the chat page.
    pub chat_error: Mutex<Option<String>>,
}

pub type AppState = Arc<App>;

impl App {
    pub fn new(graph: FamilyGraph, llm: Arc<dyn Llm>, places: Arc<dyn PlaceService>, wikidata_on: bool) -> AppState {
        let engine = ChatEngine::new(graph.clone(), llm, places.clone());
        Arc::new(App {
            graph,
            places,
            engine,
            wikidata_on,
            turns: Mutex::new(Vec::new()),
            chat_error: Mutex::new(None),
        })
    }
}

/// Make the router with all the pages.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/students", get(students).post(add_students))
        .route("/students/{id}", get(student))
        .route("/students/{id}/relatives", post(add_relative))
        .route("/students/{id}/graph", get(neighbourhood_page))
        .route("/students/{id}/graph.html", get(neighbourhood_diagram))
        .route("/people/{id}/name", post(set_name))
        .route("/people/{id}/delete", post(delete_person))
        .route("/people/{id}/birthplace", get(birth_place_page).post(set_birth_place))
        .route("/people/{id}/birthplace/clear", post(clear_birth_place))
        .route("/chat", get(chat_page).post(ask))
        .route("/chat/reset", post(reset_chat))
        .route("/compare", get(compare_page))
        .route("/compare/ask", post(compare_ask))
        .route("/places/suggest", get(suggest_places))
        .route("/graph", get(graph_page))
        .route("/graph.ttl", get(graph_file))
        .with_state(state)
}

/// An error page with the status 400.
struct WebError(Error);

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        (StatusCode::BAD_REQUEST, Html(html::error_page(&self.0.0))).into_response()
    }
}

impl From<Error> for WebError {
    fn from(e: Error) -> Self {
        WebError(e)
    }
}

type WebResult<T> = Result<T, WebError>;

fn not_found(id: &str) -> WebError {
    WebError(Error::new(format!("There is no person with the identifier '{id}'.")))
}

/// Go back to the student page, or to the list if `back` is not a student.
fn back_to(back: &str) -> Redirect {
    if is_person_id(back) {
        Redirect::to(&format!("/students/{back}"))
    } else {
        Redirect::to("/students")
    }
}

async fn home(State(app): State<AppState>) -> WebResult<Html<String>> {
    let stats = app.graph.stats()?;
    Ok(Html(html::home(&stats, &app.engine.llm.name(), app.wikidata_on)))
}

async fn students(State(app): State<AppState>) -> WebResult<Html<String>> {
    Ok(Html(html::students(&app.graph.students()?)))
}

#[derive(Deserialize)]
struct NamesForm {
    names: String,
}

async fn add_students(State(app): State<AppState>, Form(form): Form<NamesForm>) -> WebResult<Redirect> {
    app.graph.add_students(&form.names)?;
    Ok(Redirect::to("/students"))
}

async fn student(State(app): State<AppState>, Path(id): Path<String>) -> WebResult<Html<String>> {
    let person = app
        .graph
        .person(&id)
        .filter(|p| p.is_student)
        .ok_or_else(|| not_found(&id))?;
    let relatives = app.graph.relatives(&id)?;
    Ok(Html(html::student(&person, &relatives)))
}

#[derive(Deserialize)]
struct RelativeForm {
    relation: String,
    #[serde(default)]
    name: String,
}

async fn add_relative(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<RelativeForm>,
) -> WebResult<Redirect> {
    let relation = Relation::from_key(&form.relation)
        .ok_or_else(|| Error::new(format!("Unknown relation '{}'.", form.relation)))?;
    app.graph.add_relative(&id, relation, Some(&form.name))?;
    Ok(back_to(&id))
}

#[derive(Deserialize)]
struct NameForm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    back: String,
}

async fn set_name(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<NameForm>,
) -> WebResult<Redirect> {
    let person = app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    if person.is_student && form.name.trim().is_empty() {
        return Err(Error::new("A student must have a first name.").into());
    }
    app.graph.set_name(&id, &form.name)?;
    Ok(back_to(&form.back))
}

#[derive(Deserialize)]
struct BackForm {
    #[serde(default)]
    back: String,
}

async fn delete_person(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<BackForm>,
) -> WebResult<Redirect> {
    app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    app.graph.remove_person(&id)?;
    // After we remove a student, the student page does not exist.
    let back = if form.back == id { "" } else { &form.back };
    Ok(back_to(back))
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    back: String,
}

async fn birth_place_page(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<SearchQuery>,
) -> WebResult<Html<String>> {
    let person = app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    let text = query.q.trim();
    let search = if text.is_empty() {
        None
    } else {
        Some(app.places.search(text).await)
    };
    let found = search.as_ref().map(|r| r.as_deref().map_err(|e| e.0.as_str()));
    Ok(Html(html::birth_place(&person, &query.back, text, found)))
}

#[derive(Deserialize)]
struct PlaceForm {
    qid: Option<String>,
    local: Option<String>,
    #[serde(default)]
    back: String,
}

async fn set_birth_place(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<PlaceForm>,
) -> WebResult<Redirect> {
    let place = match (form.qid, form.local) {
        (Some(qid), _) => app.places.place(&qid).await?,
        (None, Some(text)) if !text.trim().is_empty() => Place::local(&text),
        _ => return Err(Error::new("Choose a place first.").into()),
    };
    app.graph.set_birth_place(&id, &place)?;
    Ok(back_to(&form.back))
}

async fn clear_birth_place(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<BackForm>,
) -> WebResult<Redirect> {
    app.graph.clear_birth_place(&id)?;
    Ok(back_to(&form.back))
}

/// The options of the family graph page, from the URL query.
struct GraphOptions {
    depth: usize,
    details: bool,
    diagram: DiagramOptions,
}

impl GraphOptions {
    fn from_query(q: &HashMap<String, String>) -> Self {
        GraphOptions {
            depth: q
                .get("depth")
                .and_then(|d| d.parse().ok())
                .unwrap_or(viz::DEFAULT_DEPTH)
                .clamp(1, viz::MAX_DEPTH),
            details: q.contains_key("details"),
            diagram: DiagramOptions::from_lookup(|key| q.get(key).cloned()),
        }
    }
}

/// The neighbourhood of a student, as Turtle, made with rudof.
fn neighbourhood_turtle(app: &App, id: &str, o: &GraphOptions) -> WebResult<String> {
    app.graph
        .person(id)
        .filter(|p| p.is_student)
        .ok_or_else(|| not_found(id))?;
    let iri = format!("{}{id}", crate::graph::PERSON);
    Ok(viz::neighbourhood_turtle(
        &app.graph.to_turtle()?,
        &iri,
        o.depth,
        o.details,
    )?)
}

async fn neighbourhood_page(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> WebResult<Html<String>> {
    let o = GraphOptions::from_query(&q);
    let started = std::time::Instant::now();
    let turtle = neighbourhood_turtle(&app, &id, &o)?;
    let ms = started.elapsed().as_millis() as u64;
    let person = app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    Ok(Html(html::neighbourhood(
        &person, o.depth, o.details, &o.diagram, &turtle, ms,
    )))
}

async fn neighbourhood_diagram(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> WebResult<Html<String>> {
    let o = GraphOptions::from_query(&q);
    let turtle = neighbourhood_turtle(&app, &id, &o)?;
    Ok(Html(viz::diagram_html(&turtle, &o.diagram)?))
}

async fn chat_page(State(app): State<AppState>) -> Html<String> {
    let turns = app.turns.lock().await.clone();
    let error = app.chat_error.lock().await.take();
    Html(html::chat(&turns, &app.engine.llm.name(), error.as_deref()))
}

#[derive(Deserialize)]
struct AskForm {
    question: String,
    #[serde(default)]
    mode: String,
}

async fn ask(State(app): State<AppState>, Form(form): Form<AskForm>) -> Redirect {
    let question = form.question.trim();
    if !question.is_empty() {
        // We do not keep the lock while the LLM works.
        let history = app.turns.lock().await.clone();
        let mode = Mode::from_key(&form.mode);
        match app.engine.ask_with(&history, question, mode).await {
            Ok(turn) => app.turns.lock().await.push(turn),
            Err(e) => *app.chat_error.lock().await = Some(format!("The question failed: {e}")),
        }
    }
    Redirect::to("/chat")
}

async fn compare_page(State(app): State<AppState>) -> Html<String> {
    Html(html::compare(&app.engine.llm.name()))
}

/// Answer one question of the compare page. It has no history and it does not change the chat.
async fn compare_ask(State(app): State<AppState>, Form(form): Form<AskForm>) -> WebResult<Html<String>> {
    let question = form.question.trim();
    if question.is_empty() {
        return Err(Error::new("Write a question first.").into());
    }
    let turn = app.engine.ask_with(&[], question, Mode::from_key(&form.mode)).await?;
    Ok(Html(html::answer_block(&turn)))
}

/// Place names from Wikidata for the autocomplete, as JSON.
async fn suggest_places(State(app): State<AppState>, Query(query): Query<SearchQuery>) -> Response {
    let text = query.q.trim();
    if text.chars().count() < 2 {
        return axum::Json(Vec::<crate::wikidata::Candidate>::new()).into_response();
    }
    match app.places.search(text).await {
        Ok(found) => axum::Json(found).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, e.0).into_response(),
    }
}

async fn reset_chat(State(app): State<AppState>) -> Redirect {
    app.turns.lock().await.clear();
    Redirect::to("/chat")
}

#[derive(Deserialize)]
struct GraphQuery {
    query: Option<String>,
}

async fn graph_page(State(app): State<AppState>, Query(q): Query<GraphQuery>) -> WebResult<Html<String>> {
    let turtle = app.graph.to_turtle()?;
    let html = match q.query {
        Some(query) => {
            let result = app.graph.query(&query);
            let result = result.as_ref().map_err(|e| e.0.as_str());
            html::graph(&query, Some(result), &turtle)
        }
        None => html::graph(html::DEFAULT_QUERY, None, &turtle),
    };
    Ok(Html(html))
}

async fn graph_file(State(app): State<AppState>) -> WebResult<Response> {
    let turtle = app.graph.to_turtle()?;
    Ok(([(header::CONTENT_TYPE, "text/turtle; charset=utf-8")], turtle).into_response())
}
