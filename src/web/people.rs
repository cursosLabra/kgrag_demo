//! The people pages:
//! - `/people`: all persons. Add a person with a name, a gender and a course.
//! - The occupations of a person, with a Wikidata picker.

use super::html::{self, PersonRow, Picker};
use super::{AppState, SearchQuery, WebError, WebResult, back_to, not_found};
use crate::graph::local_occupation;
use crate::i18n::{Lang, tr, trf};
use crate::relation::Gender;
use crate::wikidata::{Candidate, Place};
use axum::Router;
use axum::extract::{Form, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use serde::Deserialize;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/people", get(people_page).post(add_person))
        .route("/people/{id}/gender", post(set_gender))
        .route("/people/{id}/occupation", get(occupation_page).post(add_occupation))
        .route("/people/{id}/occupation/remove", post(remove_occupation))
        .route("/people/{id}/courses", post(enroll_person))
        .route("/people/{id}/courses/{course}/remove", post(unenroll_person))
        .route("/suggest/{kind}", get(suggest))
}

#[derive(Deserialize)]
struct PeopleQuery {
    #[serde(default)]
    course: String,
}

async fn people_page(
    State(app): State<AppState>,
    lang: Lang,
    Query(query): Query<PeopleQuery>,
) -> WebResult<Html<String>> {
    let mut rows = Vec::new();
    for (person, roles) in app.graph.people_with_roles()? {
        let courses = app.graph.person_courses(&person.id)?;
        let teaches = app.graph.taught_courses(&person.id)?;
        if !query.course.is_empty() && !courses.iter().chain(&teaches).any(|c| c.id == query.course) {
            continue;
        }
        rows.push(PersonRow {
            person,
            roles,
            courses,
            teaches,
        });
    }
    Ok(Html(html::people(lang, &rows, &app.graph.courses(), &query.course)))
}

#[derive(Deserialize)]
struct NewPersonForm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    gender: String,
    #[serde(default)]
    course: String,
}

async fn add_person(State(app): State<AppState>, Form(form): Form<NewPersonForm>) -> WebResult<Redirect> {
    if form.name.trim().is_empty() {
        return Err(WebError::new("The name must not be empty."));
    }
    let id = app.graph.add_person(Some(&form.name), Gender::parse(&form.gender))?;
    if !form.course.is_empty() {
        app.graph.enroll(&id, &form.course)?;
    }
    Ok(Redirect::to(&format!("/people/{id}")))
}

#[derive(Deserialize)]
struct GenderForm {
    #[serde(default)]
    gender: String,
}

async fn set_gender(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<GenderForm>,
) -> WebResult<Redirect> {
    app.graph.set_gender(&id, Gender::parse(&form.gender))?;
    Ok(back_to(&app, &id))
}

#[derive(Deserialize)]
struct CourseForm {
    #[serde(default)]
    course: String,
}

async fn enroll_person(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<CourseForm>,
) -> WebResult<Redirect> {
    app.graph.enroll(&id, &form.course)?;
    Ok(back_to(&app, &id))
}

async fn unenroll_person(
    State(app): State<AppState>,
    Path((id, course)): Path<(String, String)>,
) -> WebResult<Redirect> {
    app.graph.unenroll(&id, &course)?;
    Ok(back_to(&app, &id))
}

async fn occupation_page(
    State(app): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
    Query(query): Query<SearchQuery>,
) -> WebResult<Html<String>> {
    let person = app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    let text = query.q.trim();
    let found = if text.is_empty() {
        None
    } else {
        Some(app.places.search_occupation(text, lang).await)
    };
    let spec = Picker {
        title: trf(lang, "Occupation of {name}", &[("name", &person.display_name())]),
        back: format!("/people/{id}"),
        action: format!("/people/{id}/occupation"),
        kind: "occupation",
        placeholder: tr(lang, "For example: engineer, teacher, nurse"),
        hint: tr(
            lang,
            "Start to type: Wikidata suggests occupations and professions. An occupation is not necessary. A person can have more than one.",
        ),
        none_found: tr(lang, "Wikidata has no occupation with this name."),
        use_it: tr(lang, "Use this occupation"),
    };
    Ok(Html(html::picker(
        lang,
        &spec,
        text,
        found.as_ref().map(|r| r.as_deref().map_err(|e| e.0.as_str())),
    )))
}

#[derive(Deserialize)]
pub(super) struct PickForm {
    qid: Option<String>,
    local: Option<String>,
}

/// Get the item that the user chose: a Wikidata item, or a local item with only a name.
pub(super) async fn picked(app: &AppState, form: PickForm, local: fn(&str) -> Place) -> WebResult<Place> {
    match (form.qid, form.local) {
        (Some(qid), _) if !qid.is_empty() => Ok(app.places.place(&qid).await?),
        (_, Some(text)) if !text.trim().is_empty() => Ok(local(&text)),
        _ => Err(WebError::new("Choose an item first.")),
    }
}

async fn add_occupation(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<PickForm>,
) -> WebResult<Redirect> {
    app.graph.person(&id).ok_or_else(|| not_found(&id))?;
    let occupation = picked(&app, form, local_occupation).await?;
    app.graph.add_occupation(&id, &occupation)?;
    Ok(back_to(&app, &id))
}

#[derive(Deserialize)]
struct IriForm {
    iri: String,
}

async fn remove_occupation(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<IriForm>,
) -> WebResult<Redirect> {
    app.graph.remove_occupation(&id, &form.iri)?;
    Ok(back_to(&app, &id))
}

/// The suggestions for the autocomplete: occupations, any item, or places.
async fn suggest(
    State(app): State<AppState>,
    lang: Lang,
    Path(kind): Path<String>,
    Query(query): Query<SearchQuery>,
) -> Response {
    let text = query.q.trim();
    if text.chars().count() < 2 {
        return axum::Json(Vec::<Candidate>::new()).into_response();
    }
    let found = match kind.as_str() {
        "occupation" => app.places.search_occupation(text, lang).await,
        "item" => app.places.search_item(text, lang).await,
        _ => app.places.search_in(text, lang).await,
    };
    match found {
        Ok(found) => axum::Json(found).into_response(),
        Err(e) => (StatusCode::BAD_GATEWAY, e.0).into_response(),
    }
}
