//! The web server: routes and handlers.

mod chat;
mod courses;
mod family;
pub mod html;
mod knowledge;
mod llm_debug;
mod people;

use crate::error::Error;
use crate::graph::{FamilyGraph, is_person_id};
use crate::i18n::{self, Lang, tr_dynamic};
use crate::llm::debug::{self, Action};
use crate::llm::{Llm, LlmConfig, ModelList};
use crate::qa::{ChatEngine, Mode, Turn};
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
    /// The chat engine with the main LLM. `engine_for` gives it with another LLM.
    pub engine: ChatEngine,
    /// All the LLMs. The first is the main LLM.
    pub models: ModelList,
    pub wikidata_on: bool,
    /// The turns of the conversation. There is one conversation for the class.
    pub turns: Mutex<Vec<Turn>>,
    /// The last chat error, to show on the chat page.
    pub chat_error: Mutex<Option<String>>,
}

pub type AppState = Arc<App>;

/// The files of the indexes. `None` keeps an index only in memory (tests).
#[derive(Debug, Clone, Default)]
pub struct IndexFiles {
    /// The vectors of the RAG method.
    pub vectors: Option<std::path::PathBuf>,
    /// The community reports of the GraphRAG method.
    pub communities: Option<std::path::PathBuf>,
}

impl App {
    /// Make the app with one LLM. Tests use it.
    pub fn new(graph: FamilyGraph, llm: Arc<dyn Llm>, places: Arc<dyn PlaceService>, wikidata_on: bool) -> AppState {
        App::with_models(graph, vec![(llm, false)], places, wikidata_on)
    }

    /// Make the app with more than one LLM. Tests use it. The first LLM is the main LLM.
    /// `bool` tells if the LLM is a cloud API.
    pub fn with_models(
        graph: FamilyGraph,
        llms: Vec<(Arc<dyn Llm>, bool)>,
        places: Arc<dyn PlaceService>,
        wikidata_on: bool,
    ) -> AppState {
        // The tests use the word embedder: it needs no model.
        App::build(
            graph,
            ModelList::from_llms(llms),
            places,
            wikidata_on,
            Arc::new(crate::embed::WordEmbedder),
            IndexFiles::default(),
        )
    }

    /// Make the app from the LLM settings. `models` has the main model first and the router roles.
    /// `embedder` and `files.vectors` are for the RAG method, `files.communities` for GraphRAG.
    pub fn from_config(
        graph: FamilyGraph,
        models: ModelList,
        places: Arc<dyn PlaceService>,
        wikidata_on: bool,
        embedder: Arc<dyn crate::embed::Embedder>,
        files: IndexFiles,
    ) -> AppState {
        App::build(graph, models, places, wikidata_on, embedder, files)
    }

    fn build(
        graph: FamilyGraph,
        models: ModelList,
        places: Arc<dyn PlaceService>,
        wikidata_on: bool,
        embedder: Arc<dyn crate::embed::Embedder>,
        files: IndexFiles,
    ) -> AppState {
        let engine = ChatEngine::new(graph.clone(), models.main_llm(), places.clone())
            .with_rag(embedder, files.vectors)
            .with_graphrag_file(files.communities)
            .with_router(
                models.fast().llm.clone().expect("The fast model has a client."),
                models.strong().llm.clone().expect("The strong model has a client."),
            );
        Arc::new(App {
            graph,
            places,
            engine,
            models,
            wikidata_on,
            turns: Mutex::new(Vec::new()),
            chat_error: Mutex::new(None),
        })
    }

    /// The chat engine with the LLM of this key. An unknown key, or a model with an error, gives the main LLM.
    pub fn engine_for(&self, key: &str) -> ChatEngine {
        self.engine.with_llm(self.models.llm(key))
    }

    /// The models for the lists of the pages.
    pub fn model_options(&self) -> Vec<html::ModelOption> {
        let (fast, strong) = (&self.models.fast().key, &self.models.strong().key);
        self.models
            .iter()
            .map(|m| html::ModelOption {
                key: m.key.clone(),
                name: m.name.clone(),
                cloud: m.cloud,
                error: m.error.clone(),
                router: match (&m.key == fast, &m.key == strong) {
                    (true, true) => Some("router: fast and strong"),
                    (true, false) => Some("router: fast"),
                    (false, true) => Some("router: strong"),
                    (false, false) => None,
                },
            })
            .collect()
    }
}

/// Make the router with all the pages.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/", get(home))
        .merge(people::routes())
        .merge(courses::routes())
        .merge(family::routes())
        .merge(chat::routes())
        .merge(knowledge::routes())
        .merge(llm_debug::routes())
        .route("/lang/{code}", get(change_language))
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

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
    #[serde(default)]
    back: String,
}
