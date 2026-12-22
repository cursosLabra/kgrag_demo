//! The course pages:
//! - `/courses`: all courses. A course page has details, a teacher, the students and a CSV import.
//! - The Wikidata pickers for the institution and the location of a course.

use super::html::{self, Picker};
use super::people::{PickForm, picked};
use super::{AppState, SearchQuery, WebError, WebResult, not_found};
use crate::graph::{CourseDetails, local_institution};
use crate::i18n::{Lang, tr, trf};
use crate::roster::{self, Choice};
use crate::wikidata::Place;
use axum::Router;
use axum::extract::{Form, Path, Query, State};
use axum::response::{Html, Redirect};
use axum::routing::{get, post};
use serde::Deserialize;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/courses", get(courses_page).post(add_course))
        .route("/courses/{id}", get(course_page).post(set_course_details))
        .route("/courses/{id}/delete", post(delete_course))
        .route("/courses/{id}/teacher", post(set_teacher))
        .route("/courses/{id}/students", post(enroll_in_course))
        .route("/courses/{id}/students/{person}/remove", post(unenroll_from_course))
        .route("/courses/{id}/import", post(import_preview))
        .route("/courses/{id}/import/confirm", post(import_confirm))
        .route("/courses/{id}/institution", get(institution_page).post(set_institution))
        .route("/courses/{id}/institution/clear", post(clear_institution))
        .route("/courses/{id}/location", get(location_page).post(set_location))
        .route("/courses/{id}/location/clear", post(clear_location))
}

fn no_course(id: &str) -> WebError {
    WebError::with_values("There is no course with the identifier '{id}'.", &[("id", id)])
}

async fn courses_page(State(app): State<AppState>, lang: Lang) -> Html<String> {
    Html(html::courses(lang, &app.graph.courses()))
}

#[derive(Deserialize)]
struct NameForm {
    #[serde(default)]
    name: String,
}

async fn add_course(State(app): State<AppState>, Form(form): Form<NameForm>) -> WebResult<Redirect> {
    let id = app.graph.add_course(&form.name)?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

async fn course_page(State(app): State<AppState>, lang: Lang, Path(id): Path<String>) -> WebResult<Html<String>> {
    let course = app.graph.course(&id).ok_or_else(|| no_course(&id))?;
    let students = app.graph.course_students(&id)?;
    let people = app.graph.people_with_roles()?;
    Ok(Html(html::course_html(lang, &course, &students, &people)))
}

#[derive(Deserialize)]
struct DetailsForm {
    #[serde(default)]
    name: String,
    #[serde(default)]
    year: String,
    #[serde(default)]
    description: String,
}

async fn set_course_details(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<DetailsForm>,
) -> WebResult<Redirect> {
    let details = CourseDetails {
        name: form.name,
        year: form.year,
        description: form.description,
    };
    app.graph.set_course_details(&id, &details)?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

async fn delete_course(State(app): State<AppState>, Path(id): Path<String>) -> WebResult<Redirect> {
    app.graph.remove_course(&id)?;
    Ok(Redirect::to("/courses"))
}

#[derive(Deserialize)]
struct PersonChoiceForm {
    /// A person of the graph. Empty for a new person.
    #[serde(default)]
    existing: String,
    /// The name of a new person.
    #[serde(default)]
    name: String,
}

impl PersonChoiceForm {
    /// The chosen person: an existing person, a new person, or nobody.
    fn person(&self, app: &AppState) -> WebResult<Option<String>> {
        if !self.existing.is_empty() {
            app.graph
                .person(&self.existing)
                .ok_or_else(|| not_found(&self.existing))?;
            return Ok(Some(self.existing.clone()));
        }
        if self.name.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(app.graph.add_person(Some(&self.name), None)?))
    }
}

async fn set_teacher(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<PersonChoiceForm>,
) -> WebResult<Redirect> {
    app.graph.course(&id).ok_or_else(|| no_course(&id))?;
    let teacher = form.person(&app)?;
    app.graph.set_course_teacher(&id, teacher.as_deref())?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

async fn enroll_in_course(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<PersonChoiceForm>,
) -> WebResult<Redirect> {
    app.graph.course(&id).ok_or_else(|| no_course(&id))?;
    let person = form
        .person(&app)?
        .ok_or_else(|| WebError::new("Choose a person or write a name."))?;
    app.graph.enroll(&person, &id)?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

async fn unenroll_from_course(
    State(app): State<AppState>,
    Path((id, person)): Path<(String, String)>,
) -> WebResult<Redirect> {
    app.graph.unenroll(&person, &id)?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

#[derive(Deserialize)]
struct CsvForm {
    #[serde(default)]
    csv: String,
}

async fn import_preview(
    State(app): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
    Form(form): Form<CsvForm>,
) -> WebResult<Html<String>> {
    let course = app.graph.course(&id).ok_or_else(|| no_course(&id))?;
    let rows = roster::preview(&app.graph, &id, &form.csv)?;
    if rows.is_empty() {
        return Err(WebError::new("The table has no names."));
    }
    let people = app.graph.people_with_roles()?;
    Ok(Html(html::import_html(lang, &course, &rows, &people)))
}

/// The form has the fields `name_0`, `choice_0`, `name_1`, `choice_1`, ...
/// A choice is `new`, `skip` or the identifier of a person.
async fn import_confirm(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(fields): Form<Vec<(String, String)>>,
) -> WebResult<Redirect> {
    app.graph.course(&id).ok_or_else(|| no_course(&id))?;
    let value = |key: String| fields.iter().find(|(k, _)| *k == key).map(|(_, v)| v.clone());
    let mut choices = Vec::new();
    for i in 0.. {
        let Some(choice) = value(format!("choice_{i}")) else {
            break;
        };
        let name = value(format!("name_{i}")).unwrap_or_default();
        choices.push(match choice.as_str() {
            "new" => Choice::New(name),
            "skip" => Choice::Skip,
            person => {
                app.graph.person(person).ok_or_else(|| not_found(person))?;
                Choice::Existing(person.to_string())
            }
        });
    }
    roster::import(&app.graph, &id, &choices)?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

/// The page to search the institution or the location of a course.
async fn course_picker(
    app: &AppState,
    lang: Lang,
    id: &str,
    query: &SearchQuery,
    what: &str,
) -> WebResult<Html<String>> {
    let course = app.graph.course(id).ok_or_else(|| no_course(id))?;
    let text = query.q.trim();
    let institution = what == "institution";
    let found = match (text.is_empty(), institution) {
        (true, _) => None,
        (false, true) => Some(app.places.search_item(text, lang).await),
        (false, false) => Some(app.places.search_in(text, lang).await),
    };
    let spec = if institution {
        Picker {
            title: trf(lang, "Institution of {name}", &[("name", &course.name)]),
            back: format!("/courses/{id}"),
            action: format!("/courses/{id}/institution"),
            kind: "item",
            placeholder: tr(lang, "For example: a university or a school"),
            hint: tr(
                lang,
                "Start to type: Wikidata suggests items. If Wikidata does not have the institution, keep the name as text.",
            ),
            none_found: tr(lang, "Wikidata has no item with this name."),
            use_it: tr(lang, "Use this institution"),
        }
    } else {
        Picker {
            title: trf(lang, "Location of {name}", &[("name", &course.name)]),
            back: format!("/courses/{id}"),
            action: format!("/courses/{id}/location"),
            kind: "place",
            placeholder: tr(lang, "City, town or country"),
            hint: tr(
                lang,
                "Start to type: Wikidata suggests places. We link the place to Wikidata. Then the chat can use more facts about it.",
            ),
            none_found: tr(lang, "Wikidata has no place with this name."),
            use_it: tr(lang, "Use this place"),
        }
    };
    Ok(Html(html::picker(
        lang,
        &spec,
        text,
        found.as_ref().map(|r| r.as_deref().map_err(|e| e.0.as_str())),
    )))
}

async fn institution_page(
    State(app): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
    Query(query): Query<SearchQuery>,
) -> WebResult<Html<String>> {
    course_picker(&app, lang, &id, &query, "institution").await
}

async fn location_page(
    State(app): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
    Query(query): Query<SearchQuery>,
) -> WebResult<Html<String>> {
    course_picker(&app, lang, &id, &query, "location").await
}

async fn set_institution(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<PickForm>,
) -> WebResult<Redirect> {
    app.graph.course(&id).ok_or_else(|| no_course(&id))?;
    let institution = picked(&app, form, local_institution).await?;
    app.graph.set_course_institution(&id, Some(&institution))?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

async fn clear_institution(State(app): State<AppState>, Path(id): Path<String>) -> WebResult<Redirect> {
    app.graph.set_course_institution(&id, None)?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

async fn set_location(
    State(app): State<AppState>,
    Path(id): Path<String>,
    Form(form): Form<PickForm>,
) -> WebResult<Redirect> {
    app.graph.course(&id).ok_or_else(|| no_course(&id))?;
    let place = picked(&app, form, Place::local).await?;
    app.graph.set_course_location(&id, Some(&place))?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}

async fn clear_location(State(app): State<AppState>, Path(id): Path<String>) -> WebResult<Redirect> {
    app.graph.set_course_location(&id, None)?;
    Ok(Redirect::to(&format!("/courses/{id}")))
}
