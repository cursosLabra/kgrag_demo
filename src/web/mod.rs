//! The web server: routes and handlers.

pub mod html;
mod people;

use crate::chat::{ChatEngine, Mode, Turn};
use crate::debug::{self, Action};
use crate::error::Error;
use crate::graph::{FamilyGraph, is_person_id};
use crate::i18n::{self, Lang, tr_dynamic};
use crate::llm::{Llm, LlmConfig, ModelSpec};
use crate::relation::Relation;
use crate::sparql_log::Target;
use crate::viz::{self, DiagramOptions};
use crate::wikidata::{Place, PlaceService};
use axum::Router;
use axum::extract::Form;
use axum::extract::{FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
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
    /// The LLM settings, for the debug page. The key never goes to a page.
    pub llm_config: Option<LlmConfig>,
    /// All the models. The first is the default: `engine` uses it.
    pub models: Vec<Model>,
}

/// One LLM that the chat and the compare page can use.
pub struct Model {
    /// For example `ollama:llama3.2:3b`. The forms send it.
    pub key: String,
    /// For example `ollama / llama3.2:3b`.
    pub name: String,
    /// The questions and the class facts go to the Internet.
    pub cloud: bool,
    /// The chat engine with this LLM. `None` if we cannot use the model.
    pub engine: Option<ChatEngine>,
    /// Why we cannot use the model, for example no API key.
    pub error: Option<String>,
    /// The settings, for the debug page.
    pub config: Option<LlmConfig>,
}

pub type AppState = Arc<App>;

impl App {
    pub fn new(graph: FamilyGraph, llm: Arc<dyn Llm>, places: Arc<dyn PlaceService>, wikidata_on: bool) -> AppState {
        App::with_models(graph, vec![(llm, false)], places, wikidata_on)
    }

    /// Make the app with more than one LLM. The tests use it. The first LLM is the default.
    /// The key of each model is its name, and `bool` tells if it is a cloud API.
    pub fn with_models(
        graph: FamilyGraph,
        llms: Vec<(Arc<dyn Llm>, bool)>,
        places: Arc<dyn PlaceService>,
        wikidata_on: bool,
    ) -> AppState {
        let (first, _) = llms.first().cloned().expect("The app needs one LLM.");
        // The tests use the word embedder: it needs no model.
        let engine =
            ChatEngine::new(graph.clone(), first, places.clone()).with_rag(Arc::new(crate::embed::WordEmbedder), None);
        let models = llms
            .into_iter()
            .map(|(llm, cloud)| Model {
                key: llm.name(),
                name: llm.name(),
                cloud,
                engine: Some(engine.with_llm(llm)),
                error: None,
                config: None,
            })
            .collect();
        Arc::new(App {
            graph,
            places,
            engine,
            wikidata_on,
            turns: Mutex::new(Vec::new()),
            chat_error: Mutex::new(None),
            llm_config: None,
            models,
        })
    }

    /// Make the app from the LLM settings. The debug page can then test the LLM API.
    /// `specs` has the main model first, then the models of `LLM_MODELS`.
    /// `embedder` and `index_file` are for the RAG method.
    pub fn from_config(
        graph: FamilyGraph,
        specs: &[ModelSpec],
        places: Arc<dyn PlaceService>,
        wikidata_on: bool,
        embedder: Arc<dyn crate::embed::Embedder>,
        index_file: Option<std::path::PathBuf>,
    ) -> AppState {
        let main = specs
            .first()
            .and_then(|s| s.config.clone().ok())
            .expect("The main LLM settings are correct.");
        let engine = ChatEngine::new(graph.clone(), main.build(), places.clone()).with_rag(embedder, index_file);
        let models = specs
            .iter()
            .map(|spec| match &spec.config {
                Ok(config) => {
                    let llm = config.build();
                    Model {
                        key: spec.key.clone(),
                        name: llm.name(),
                        cloud: config.is_cloud(),
                        engine: Some(engine.with_llm(llm)),
                        error: None,
                        config: Some(config.clone()),
                    }
                }
                Err(e) => Model {
                    key: spec.key.clone(),
                    name: spec.key.clone(),
                    cloud: false,
                    engine: None,
                    error: Some(e.clone()),
                    config: None,
                },
            })
            .collect();
        Arc::new(App {
            graph,
            places,
            engine,
            wikidata_on,
            turns: Mutex::new(Vec::new()),
            chat_error: Mutex::new(None),
            llm_config: Some(main),
            models,
        })
    }

    /// The chat engine for a model key. An unknown key, or a model with an error, gives the default.
    pub fn engine_for(&self, key: &str) -> &ChatEngine {
        self.models
            .iter()
            .find(|m| m.key == key)
            .and_then(|m| m.engine.as_ref())
            .unwrap_or(&self.engine)
    }

    /// The models for the lists of the pages.
    pub fn model_options(&self) -> Vec<html::ModelOption> {
        self.models
            .iter()
            .map(|m| html::ModelOption {
                key: m.key.clone(),
                name: m.name.clone(),
                cloud: m.cloud,
                error: m.error.clone(),
            })
            .collect()
    }
}

/// Make the router with all the pages.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(home))
        .route("/students", get(students).post(add_students))
        .merge(people::routes())
        .route("/students/{id}", get(person_page))
        .route("/students/{id}/relatives", post(add_relative))
        .route("/people/{id}", get(person_page))
        .route("/people/{id}/relatives", post(add_relative))
        .route("/people/{id}/graph", get(neighbourhood_page))
        .route("/people/{id}/graph.html", get(neighbourhood_diagram))
        .route("/students/{id}/graph", get(neighbourhood_page))
        .route("/students/{id}/graph.html", get(neighbourhood_diagram))
        .route("/people/{id}/name", post(set_name))
        .route("/people/{id}/delete", post(delete_person))
        .route("/people/{id}/merge", get(merge_preview).post(merge_person))
        .route("/people/{id}/birthplace", get(birth_place_page).post(set_birth_place))
        .route("/people/{id}/birthplace/clear", post(clear_birth_place))
        .route("/chat", get(chat_page).post(ask))
        .route("/chat/reset", post(reset_chat))
        .route("/compare", get(compare_page))
        .route("/compare/ask", post(compare_ask))
        .route("/places/suggest", get(suggest_places))
        .route("/graph", get(graph_page))
        .route("/graph.ttl", get(graph_file))
        .route("/lang/{code}", get(change_language))
        .route("/debug", get(debug_page).post(debug_send))
        .route("/rules", get(rules_page))
        .route("/rules/mappings", post(set_mappings))
        .route("/ontology.ttl", get(ontology_file))
        .route("/sparql", get(sparql_page))
        .layer(middleware::from_fn(languages))
        .with_state(state)
}

// ----- Languages -----

/// Choose the language of a request: the `lang` parameter, the cookie, or the browser.
fn negotiate(headers: &HeaderMap, query: Option<&str>) -> Lang {
    let param = query.and_then(|q| {
        q.split('&')
            .filter_map(|pair| pair.split_once('='))
            .find(|(name, _)| *name == "lang")
            .map(|(_, value)| value)
    });
    let header = |name| headers.get(name).and_then(|v: &HeaderValue| v.to_str().ok());
    i18n::negotiate(param, header(header::COOKIE), header(header::ACCEPT_LANGUAGE))
}

/// The language of a request, for the handlers.
impl<S: Send + Sync> FromRequestParts<S> for Lang {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(match parts.extensions.get::<Lang>() {
            Some(lang) => *lang,
            None => negotiate(&parts.headers, parts.uri.query()),
        })
    }
}

/// An error message that the `languages` middleware shows as a page in the right language.
#[derive(Clone)]
struct ErrorText {
    /// The English text. It can have `{name}` places for the values.
    text: String,
    values: Vec<(String, String)>,
}

impl ErrorText {
    fn render(&self, lang: Lang) -> String {
        let mut text = tr_dynamic(lang, &self.text);
        for (name, value) in &self.values {
            text = text.replace(&format!("{{{name}}}"), value);
        }
        text
    }
}

/// The middleware for languages.
/// - It chooses the language and gives it to the handlers.
/// - It adds the `Content-Language` and `Vary` headers.
/// - It shows error pages in the language of the request.
async fn languages(mut request: Request, next: Next) -> Response {
    let lang = negotiate(request.headers(), request.uri().query());
    request.extensions_mut().insert(lang);
    let mut response = next.run(request).await;
    if let Some(error) = response.extensions().get::<ErrorText>().cloned() {
        let status = response.status();
        response = (status, Html(html::error_page(lang, &error.render(lang)))).into_response();
    }
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_LANGUAGE, HeaderValue::from_static(lang.code()));
    headers.append(header::VARY, HeaderValue::from_static("Accept-Language, Cookie"));
    response
}

#[derive(Deserialize)]
struct LanguageQuery {
    back: Option<String>,
}

/// Change the language: keep it in a cookie for one year, and go back to the page.
async fn change_language(
    Path(code): Path<String>,
    Query(query): Query<LanguageQuery>,
    headers: HeaderMap,
) -> WebResult<Response> {
    let lang =
        Lang::from_code(&code).ok_or_else(|| WebError::with_values("Unknown language: {code}", &[("code", &code)]))?;
    let referer = headers
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .and_then(path_of_url);
    let back = query
        .back
        .as_deref()
        .filter(|b| is_local_path(b))
        .map(str::to_string)
        .or(referer)
        .unwrap_or_else(|| "/".to_string());
    let cookie = format!(
        "{}={}; Path=/; Max-Age=31536000; SameSite=Lax",
        i18n::COOKIE,
        lang.code()
    );
    Ok(([(header::SET_COOKIE, cookie)], Redirect::to(&back)).into_response())
}

/// `true` for a path on this server, like `/students?x=1`.
/// It stops redirects to other servers, like `//evil.example` or `https://evil.example`.
fn is_local_path(path: &str) -> bool {
    path.starts_with('/')
        && !path.starts_with("//")
        && !path.starts_with("/\\")
        && !path.chars().any(|c| c.is_control() || c == '\\')
}

/// The path of a full URL, for example `/students` for `http://localhost:3000/students`.
fn path_of_url(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let path = &rest[rest.find('/')?..];
    is_local_path(path).then(|| path.to_string())
}

// ----- Errors -----

/// An error page with the status 400.
struct WebError(ErrorText);

impl WebError {
    fn new(text: impl Into<String>) -> Self {
        WebError(ErrorText {
            text: text.into(),
            values: Vec::new(),
        })
    }

    /// An error with a text from the catalog and values for it.
    fn with_values(text: &'static str, values: &[(&str, &str)]) -> Self {
        WebError(ErrorText {
            text: text.to_string(),
            values: values.iter().map(|(n, v)| (n.to_string(), v.to_string())).collect(),
        })
    }
}

impl IntoResponse for WebError {
    fn into_response(self) -> Response {
        // The middleware makes the page in the right language. This page is only a backup.
        let mut response = (
            StatusCode::BAD_REQUEST,
            Html(html::error_page(Lang::En, &self.0.render(Lang::En))),
        )
            .into_response();
        response.extensions_mut().insert(self.0);
        response
    }
}

impl From<Error> for WebError {
    fn from(e: Error) -> Self {
        WebError::new(e.0)
    }
}

type WebResult<T> = Result<T, WebError>;

fn not_found(id: &str) -> WebError {
    WebError::with_values("There is no person with the identifier '{id}'.", &[("id", id)])
}

/// Go back to the page of a person: `/students/{id}` for a student, `/people/{id}` for a relative.
/// If the person does not exist, go to the list of students.
fn back_to(app: &App, back: &str) -> Redirect {
    match app.graph.person(back).filter(|_| is_person_id(back)) {
        Some(p) if p.is_student => Redirect::to(&format!("/students/{back}")),
        Some(_) => Redirect::to(&format!("/people/{back}")),
        None => Redirect::to("/people"),
    }
}

async fn home(State(app): State<AppState>, lang: Lang) -> WebResult<Html<String>> {
    let stats = app.graph.stats()?;
    Ok(Html(html::home(lang, &stats, &app.engine.llm.name(), app.wikidata_on)))
}

/// The old list of students. All persons are now on the page `/people`.
async fn students() -> Redirect {
    Redirect::to("/people")
}

#[derive(Deserialize)]
struct NamesForm {
    names: String,
}

async fn add_students(State(app): State<AppState>, Form(form): Form<NamesForm>) -> WebResult<Redirect> {
    app.graph.add_students(&form.names)?;
    Ok(Redirect::to("/people"))
}

/// The page of a student or of a relative.
/// From this page you can go to each relative and add more family, for example the father of the father.
async fn person_page(State(app): State<AppState>, lang: Lang, Path(id): Path<String>) -> WebResult<Html<String>> {
    let person = app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    let relatives = app.graph.relatives(&id)?;
    let people = app.graph.people_with_roles()?;
    let cards = people::person_cards(
        lang,
        &person,
        &app.graph.person_courses(&id)?,
        &app.graph.taught_courses(&id)?,
        &app.graph.courses(),
    );
    Ok(Html(html::person(lang, &person, &relatives, &people, &cards)))
}

#[derive(Deserialize)]
struct RelativeForm {
    relation: String,
    #[serde(default)]
    name: String,
    /// A person that is already in the graph. Empty for a new person.
    #[serde(default)]
    existing: String,
}

async fn add_relative(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<RelativeForm>,
) -> WebResult<Redirect> {
    let relation = Relation::from_key(&form.relation)
        .ok_or_else(|| WebError::with_values("Unknown relation '{relation}'.", &[("relation", &form.relation)]))?;
    if form.existing.is_empty() {
        app.graph.add_relative(&id, relation, Some(&form.name))?;
    } else {
        app.graph.link_relative(&id, relation, &form.existing)?;
    }
    Ok(back_to(&app, &id))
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
    Ok(back_to(&app, &form.back))
}

#[derive(Deserialize)]
struct BackForm {
    #[serde(default)]
    back: String,
}

#[derive(Deserialize)]
struct DeleteForm {
    #[serde(default)]
    back: String,
    /// `on`: also remove the family, but not other students or teachers.
    #[serde(default)]
    family: String,
}

async fn delete_person(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<DeleteForm>,
) -> WebResult<Redirect> {
    app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    if form.family == "on" {
        app.graph.remove_person_and_family(&id)?;
    } else {
        app.graph.remove_person(&id)?;
    }
    // After we remove a student, the student page does not exist.
    let back = if form.back == id { "" } else { &form.back };
    Ok(back_to(&app, back))
}

#[derive(Deserialize)]
struct MergeForm {
    other: String,
}

/// Show what a merge will change. Nothing changes yet.
async fn merge_preview(
    State(app): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
    Query(form): Query<MergeForm>,
) -> WebResult<Html<String>> {
    let person = app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    let other = app.graph.person(&form.other).ok_or_else(|| not_found(&form.other))?;
    let preview = app.graph.preview_merge(&id, &form.other)?;
    Ok(Html(html::merge_preview(lang, &person, &other, &preview)))
}

/// Two entries of the graph are the same person. The page person stays.
async fn merge_person(
    State(app): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
    Form(form): Form<MergeForm>,
) -> WebResult<Html<String>> {
    app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    app.graph.person(&form.other).ok_or_else(|| not_found(&form.other))?;
    let report = app.graph.merge_persons(&id, &form.other)?;
    let people = app.graph.people_with_roles()?;
    Ok(Html(html::merged(lang, &report, &people)))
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
    lang: Lang,
    Path(id): Path<String>,
    Query(query): Query<SearchQuery>,
) -> WebResult<Html<String>> {
    let person = app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    let text = query.q.trim();
    let search = if text.is_empty() {
        None
    } else {
        Some(app.places.search_in(text, lang).await)
    };
    let found = search.as_ref().map(|r| r.as_deref().map_err(|e| e.0.as_str()));
    Ok(Html(html::birth_place(lang, &person, &query.back, text, found)))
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
    Ok(back_to(&app, &form.back))
}

async fn clear_birth_place(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<BackForm>,
) -> WebResult<Redirect> {
    app.graph.clear_birth_place(&id)?;
    Ok(back_to(&app, &form.back))
}

/// The options of the family graph page, from the URL query.
struct GraphOptions {
    depth: usize,
    details: bool,
    /// Show also the links that the rules inferred. This is the default.
    inferred: bool,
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
            inferred: q.get("view").map(String::as_str) != Some("declared"),
            diagram: DiagramOptions::from_lookup(|key| q.get(key).cloned()),
        }
    }
}

/// The neighbourhood of a person, as Turtle, made with rudof.
fn neighbourhood_turtle(app: &App, id: &str, o: &GraphOptions) -> WebResult<String> {
    // Any person has a family graph: a student or a relative.
    app.graph.person(id).ok_or_else(|| not_found(id))?;
    let iri = format!("{}{id}", crate::graph::PERSON);
    let turtle = if o.inferred {
        app.graph.to_turtle_with_inferred()?
    } else {
        app.graph.to_turtle()?
    };
    Ok(viz::neighbourhood_turtle(&turtle, &iri, o.depth, o.details)?)
}

async fn neighbourhood_page(
    State(app): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> WebResult<Html<String>> {
    let o = GraphOptions::from_query(&q);
    let started = std::time::Instant::now();
    let turtle = neighbourhood_turtle(&app, &id, &o)?;
    let ms = started.elapsed().as_millis() as u64;
    let person = app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    Ok(Html(html::neighbourhood(
        lang,
        &person,
        &html::GraphView {
            depth: o.depth,
            details: o.details,
            inferred: o.inferred,
        },
        &o.diagram,
        &turtle,
        ms,
    )))
}

async fn neighbourhood_diagram(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<HashMap<String, String>>,
) -> WebResult<Html<String>> {
    let o = GraphOptions::from_query(&q);
    let turtle = neighbourhood_turtle(&app, &id, &o)?;
    // In the inferred view, the diagram marks the links that the rules inferred.
    let inferred = if o.inferred {
        app.graph.inferred_triples()
    } else {
        Default::default()
    };
    Ok(Html(viz::diagram_html(&turtle, &o.diagram, &inferred)?))
}

async fn chat_page(State(app): State<AppState>, lang: Lang) -> Html<String> {
    let turns = app.turns.lock().await.clone();
    let error = app.chat_error.lock().await.take();
    Html(html::chat(lang, &turns, &app.model_options(), error.as_deref()))
}

#[derive(Deserialize)]
struct AskForm {
    question: String,
    #[serde(default)]
    mode: String,
    /// "1" to check the facts of the answer (the grounding phase).
    #[serde(default)]
    ground: String,
    /// The key of the LLM. Empty for the default LLM.
    #[serde(default)]
    model: String,
}

async fn ask(State(app): State<AppState>, Form(form): Form<AskForm>) -> Redirect {
    let question = form.question.trim();
    if !question.is_empty() {
        // We do not keep the lock while the LLM works.
        let history = app.turns.lock().await.clone();
        let mode = Mode::from_key(&form.mode);
        match app
            .engine_for(&form.model)
            .ask_grounded(&history, question, mode, form.ground == "1")
            .await
        {
            Ok(turn) => app.turns.lock().await.push(turn),
            Err(e) => *app.chat_error.lock().await = Some(e.to_string()),
        }
    }
    Redirect::to("/chat")
}

async fn compare_page(State(app): State<AppState>, lang: Lang) -> Html<String> {
    Html(html::compare(lang, &app.model_options()))
}

/// Answer one question of the compare page. It has no history and it does not change the chat.
/// An error is short text, because the page shows it inside a panel.
async fn compare_ask(State(app): State<AppState>, lang: Lang, Form(form): Form<AskForm>) -> Response {
    let question = form.question.trim();
    if question.is_empty() {
        return (StatusCode::BAD_REQUEST, tr_dynamic(lang, "Write a question first.")).into_response();
    }
    let mode = Mode::from_key(&form.mode);
    match app
        .engine_for(&form.model)
        .ask_grounded(&[], question, mode, form.ground == "1")
        .await
    {
        Ok(turn) => Html(html::answer_block(lang, &turn)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, tr_dynamic(lang, &e.0)).into_response(),
    }
}

/// Place names from Wikidata for the autocomplete, as JSON.
async fn suggest_places(State(app): State<AppState>, lang: Lang, Query(query): Query<SearchQuery>) -> Response {
    let text = query.q.trim();
    if text.chars().count() < 2 {
        return axum::Json(Vec::<crate::wikidata::Candidate>::new()).into_response();
    }
    match app.places.search_in(text, lang).await {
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

#[derive(Deserialize)]
struct SparqlQuery {
    query: Option<String>,
    #[serde(default)]
    target: String,
}

/// The SPARQL page. It runs a query on the class graph or on Wikidata,
/// and shows the queries that the system ran.
async fn sparql_page(State(app): State<AppState>, lang: Lang, Query(q): Query<SparqlQuery>) -> Html<String> {
    let target = Target::from_key(&q.target);
    let query = q.query.unwrap_or_default();
    let started = std::time::Instant::now();
    let result = if query.trim().is_empty() {
        None
    } else {
        Some(match target {
            Target::Graph => app.graph.query_with(&query, true),
            Target::Declared => app.graph.query_with(&query, false),
            Target::Wikidata => app.places.sparql(&query).await,
        })
    };
    let ms = started.elapsed().as_millis() as u64;
    let shown = result
        .as_ref()
        .map(|r| r.as_ref().map(|t| (t, ms)).map_err(|e| e.0.as_str()));
    let query = if query.trim().is_empty() {
        html::DEFAULT_QUERY.to_string()
    } else {
        query
    };
    Html(html::sparql(
        lang,
        &query,
        target,
        shown,
        &app.graph.query_log().recent(),
    ))
}

/// The OWL ontology as Turtle.
async fn ontology_file() -> Response {
    (
        [(header::CONTENT_TYPE, "text/turtle; charset=utf-8")],
        crate::owl::ONTOLOGY,
    )
        .into_response()
}

async fn rules_page(State(app): State<AppState>, lang: Lang) -> WebResult<Html<String>> {
    let on = app.graph.schema_mappings();
    let mapping_rules = crate::owl::mapping_rules()?;
    Ok(Html(html::rules(
        lang,
        crate::owl::ONTOLOGY,
        crate::rules::all_rules_with(on),
        &app.graph.inferred_counts(),
        &html::MappingsView {
            on,
            rules: &mapping_rules,
        },
    )))
}

#[derive(Deserialize)]
struct MappingsForm {
    on: String,
}

/// Switch the schema.org mappings on or off.
async fn set_mappings(State(app): State<AppState>, Form(form): Form<MappingsForm>) -> WebResult<Redirect> {
    app.graph.set_schema_mappings(form.on == "on")?;
    Ok(Redirect::to("/rules#mappings"))
}

async fn graph_page(State(app): State<AppState>, lang: Lang, Query(q): Query<GraphQuery>) -> WebResult<Html<String>> {
    let turtle = app.graph.to_turtle()?;
    let html = match q.query {
        Some(query) => {
            let result = app.graph.query(&query);
            let result = result.as_ref().map_err(|e| e.0.as_str());
            html::graph(lang, &query, Some(result), &turtle)
        }
        None => html::graph(lang, html::DEFAULT_QUERY, None, &turtle),
    };
    Ok(Html(html))
}

#[derive(Deserialize)]
struct ModelQuery {
    #[serde(default)]
    model: String,
}

/// The settings of a model for the debug page: the chosen model, or the main model.
fn debug_config<'a>(app: &'a App, key: &str) -> Option<&'a LlmConfig> {
    app.models
        .iter()
        .find(|m| m.key == key)
        .and_then(|m| m.config.as_ref())
        .or(app.llm_config.as_ref())
}

async fn debug_page(State(app): State<AppState>, lang: Lang, Query(q): Query<ModelQuery>) -> Html<String> {
    Html(html::debug(
        lang,
        &app.model_options(),
        debug_config(&app, &q.model),
        None,
    ))
}

#[derive(Deserialize)]
struct DebugForm {
    #[serde(default)]
    action: String,
    #[serde(default)]
    question: String,
    #[serde(default)]
    model: String,
}

/// Send one request to the LLM API and show all the details, but not the key.
async fn debug_send(State(app): State<AppState>, lang: Lang, Form(form): Form<DebugForm>) -> Html<String> {
    let Some(config) = debug_config(&app, &form.model) else {
        return Html(html::debug(lang, &app.model_options(), None, None));
    };
    let action = if form.action == "models" {
        Action::Models
    } else {
        Action::Chat
    };
    let question = match form.question.trim() {
        "" => "Say hello in one short sentence.",
        q => q,
    };
    let call = debug::api_call(config, action, question);
    let result = debug::send(config, action, &call).await;
    Html(html::debug(
        lang,
        &app.model_options(),
        Some(config),
        Some((question, &call, &result)),
    ))
}

async fn graph_file(State(app): State<AppState>) -> WebResult<Response> {
    let turtle = app.graph.to_turtle()?;
    Ok(([(header::CONTENT_TYPE, "text/turtle; charset=utf-8")], turtle).into_response())
}
