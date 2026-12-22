//! The pages for people and courses:
//! - `/people`: all persons. Add a person with a name, a gender and a course.
//! - `/courses`: all courses. A course page has details, a teacher, the students and a CSV import.
//! - The Wikidata pickers for occupations, institutions and locations.

use super::html::{self, esc, page};
use super::{AppState, SearchQuery, WebError, WebResult, back_to, not_found};
use crate::graph::{Course, CourseDetails, Person, PersonWithRoles, local_institution, local_occupation};
use crate::i18n::{Lang, tr, tr_dynamic, trf};
use crate::relation::Gender;
use crate::roster::{self, Choice, RosterRow};
use crate::wikidata::{Candidate, Place};
use axum::Router;
use axum::extract::{Form, Path, Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use serde::Deserialize;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/people", get(people_page).post(add_person))
        .route("/people/{id}/gender", post(set_gender))
        .route("/people/{id}/occupation", get(occupation_page).post(add_occupation))
        .route("/people/{id}/occupation/remove", post(remove_occupation))
        .route("/people/{id}/courses", post(enroll_person))
        .route("/people/{id}/courses/{course}/remove", post(unenroll_person))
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
        .route("/suggest/{kind}", get(suggest))
}

fn no_course(id: &str) -> WebError {
    WebError::with_values("There is no course with the identifier '{id}'.", &[("id", id)])
}

// ----- People -----

/// One row of the people page.
pub struct PersonRow {
    pub person: Person,
    pub roles: Vec<(crate::relation::Relation, String)>,
    pub courses: Vec<Course>,
    pub teaches: Vec<Course>,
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
    Ok(Html(people(lang, &rows, &app.graph.courses(), &query.course)))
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

// ----- Occupations -----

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
    Ok(Html(picker(
        lang,
        &spec,
        text,
        found.as_ref().map(|r| r.as_deref().map_err(|e| e.0.as_str())),
    )))
}

#[derive(Deserialize)]
struct PickForm {
    qid: Option<String>,
    local: Option<String>,
}

/// Get the item that the user chose: a Wikidata item, or a local item with only a name.
async fn picked(app: &AppState, form: PickForm, local: fn(&str) -> Place) -> WebResult<Place> {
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

// ----- Courses -----

async fn courses_page(State(app): State<AppState>, lang: Lang) -> Html<String> {
    Html(courses(lang, &app.graph.courses()))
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
    Ok(Html(course_html(lang, &course, &students, &people)))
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
    Ok(Html(import_html(lang, &course, &rows, &people)))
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
    Ok(Html(picker(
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

// ----- HTML -----

/// The name of an item in the language of the page, with a link to Wikidata.
fn item_text(lang: Lang, item: &Place) -> String {
    let name = esc(&item.display_name_in(lang));
    match item.qid() {
        Some(qid) => {
            format!(r#"{name} <a class="src" href="https://www.wikidata.org/wiki/{qid}" target="_blank">{qid}</a>"#)
        }
        None => name,
    }
}

fn course_links(courses: &[Course]) -> String {
    courses
        .iter()
        .map(|c| format!(r#"<a href="/courses/{}">{}</a>"#, c.id, esc(&c.name)))
        .collect::<Vec<_>>()
        .join(", ")
}

fn gender_options(lang: Lang, selected: Option<Gender>) -> String {
    let option = |value: &str, label: &str, on: bool| {
        format!(
            r#"<option value="{value}"{}>{}</option>"#,
            if on { " selected" } else { "" },
            esc(label)
        )
    };
    option("", tr(lang, "Gender: not given"), selected.is_none())
        + &option("female", tr(lang, "Female"), selected == Some(Gender::Female))
        + &option("male", tr(lang, "Male"), selected == Some(Gender::Male))
}

fn course_options(lang: Lang, courses: &[Course], first: &str, selected: &str) -> String {
    let mut out = format!(r#"<option value="">{}</option>"#, esc(&tr_dynamic(lang, first)));
    for c in courses {
        out += &format!(
            r#"<option value="{id}"{sel}>{name}</option>"#,
            id = c.id,
            sel = if c.id == selected { " selected" } else { "" },
            name = esc(&c.name)
        );
    }
    out
}

fn people_options(lang: Lang, people: &[PersonWithRoles], skip: &[&str]) -> String {
    people
        .iter()
        .filter(|(p, _)| !skip.contains(&p.id.as_str()))
        .map(|(p, roles)| {
            format!(
                r#"<option value="{}">{}</option>"#,
                p.id,
                esc(&html::person_with_roles(lang, p, roles))
            )
        })
        .collect()
}

pub fn people(lang: Lang, rows: &[PersonRow], all_courses: &[Course], filter: &str) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut body = String::new();
    for row in rows {
        let p = &row.person;
        let roles = html::person_with_roles(lang, p, &row.roles);
        let roles = roles.split_once(": ").map(|(_, r)| r.to_string()).unwrap_or_default();
        let mut courses = course_links(&row.courses);
        if !row.teaches.is_empty() {
            courses += &format!(
                r#" <span class="muted">{}: {}</span>"#,
                t("teaches"),
                course_links(&row.teaches)
            );
        }
        body += &format!(
            r#"<tr><td><a href="/people/{id}">{name}</a></td><td>{gender}</td><td>{courses}</td><td>{occupations}</td><td>{place}</td><td class="muted">{roles}</td></tr>"#,
            id = p.id,
            name = esc(&tr_dynamic(lang, &p.display_name())),
            gender = match p.gender {
                Some(Gender::Female) => t("Female"),
                Some(Gender::Male) => t("Male"),
                None => "",
            },
            occupations = p
                .occupations
                .iter()
                .map(|o| item_text(lang, o))
                .collect::<Vec<_>>()
                .join(", "),
            place = p
                .birth_place
                .as_ref()
                .map(|b| esc(&b.display_name_in(lang)))
                .unwrap_or_default(),
            roles = esc(&roles),
        );
    }
    if rows.is_empty() {
        body = format!(
            r#"<tr><td colspan="6" class="muted">{}</td></tr>"#,
            t("There are no people. Add a person below, or import the students of a course.")
        );
    }
    page(
        lang,
        t("People"),
        &format!(
            r#"<h1>{people}</h1>
<form class="row" method="get" action="/people"><select name="course" onchange="this.form.submit()">{filter}</select><noscript><button>{show}</button></noscript></form>
<div class="card scroll"><table><tr><th>{first}</th><th>{gender}</th><th>{courses}</th><th>{occupation}</th><th>{birth}</th><th>{family}</th></tr>{body}</table></div>
<div class="card"><h2>{add_person}</h2>
<form class="row" method="post" action="/people">
<input name="name" placeholder="{first}" required>
<select name="gender">{genders}</select>
<select name="course">{course_list}</select>
<button>{add}</button></form>
<p class="muted">{note}</p>
<p class="muted">{import_note} <a href="/courses">{courses}</a></p></div>"#,
            people = t("People"),
            filter = course_options(lang, all_courses, "All people", filter),
            show = t("Show"),
            first = t("First name"),
            gender = t("Gender"),
            courses = t("Courses"),
            occupation = t("Occupation"),
            birth = t("Birth place"),
            family = t("Family"),
            add_person = t("Add a person"),
            genders = gender_options(lang, None),
            course_list = course_options(lang, all_courses, "No course", ""),
            add = t("Add"),
            note = t(
                "Write only the first name. A person in a course is a student. The family, the occupation and the birth place go on the page of the person."
            ),
            import_note = t("To import the students of a course from a CSV table, open the course."),
        ),
    )
}

/// The cards about a person: gender, occupations and courses. The person page shows them.
pub fn person_cards(lang: Lang, person: &Person, courses: &[Course], teaches: &[Course], all: &[Course]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let id = &person.id;
    let occupations: String = person
        .occupations
        .iter()
        .map(|o| {
            format!(
                r#"<li>{text} <form class="inline" method="post" action="/people/{id}/occupation/remove"><input type="hidden" name="iri" value="{iri}"><button class="plain">{remove}</button></form></li>"#,
                text = item_text(lang, o),
                iri = esc(&o.iri),
                remove = t("Remove"),
            )
        })
        .collect();
    let enrolled: String = courses
        .iter()
        .map(|c| {
            format!(
                r#"<li><a href="/courses/{cid}">{name}</a> <form class="inline" method="post" action="/people/{id}/courses/{cid}/remove"><button class="plain">{remove}</button></form></li>"#,
                cid = c.id,
                name = esc(&c.name),
                remove = t("Remove from the course"),
            )
        })
        .collect();
    let others: Vec<Course> = all
        .iter()
        .filter(|c| !courses.iter().any(|e| e.id == c.id))
        .cloned()
        .collect();
    let enroll = if others.is_empty() {
        format!(
            r#"<p class="muted">{} <a href="/courses">{}</a></p>"#,
            t("There is no other course."),
            t("Courses")
        )
    } else {
        format!(
            r#"<form class="row" method="post" action="/people/{id}/courses"><select name="course" required>{options}</select><button>{enroll}</button></form>"#,
            options = course_options(lang, &others, "Choose a course", ""),
            enroll = t("Enroll"),
        )
    };
    let teaches = if teaches.is_empty() {
        String::new()
    } else {
        format!("<p>{}: {}</p>", t("Teaches"), course_links(teaches))
    };
    format!(
        r#"<div class="card"><h2>{about}</h2>
<form class="row" method="post" action="/people/{id}/gender"><select name="gender">{genders}</select><button class="plain">{save}</button></form>
<p>{occupation_t}:</p><ul>{occupations}</ul>
<p><a href="/people/{id}/occupation">{add_occupation}</a> <span class="muted">{optional}</span></p></div>
<div class="card"><h2>{courses_t}</h2>
<ul>{enrolled}</ul>{none}{enroll}{teaches}</div>"#,
        about = t("About this person"),
        genders = gender_options(lang, person.gender),
        save = t("Save"),
        occupation_t = t("Occupation"),
        add_occupation = t("Add an occupation (Wikidata)"),
        optional = t("(optional)"),
        courses_t = t("Courses"),
        none = if courses.is_empty() {
            format!(
                r#"<p class="muted">{}</p>"#,
                t("This person is not enrolled in a course.")
            )
        } else {
            String::new()
        },
    )
}

pub fn courses(lang: Lang, list: &[Course]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut rows = String::new();
    for c in list {
        rows += &format!(
            r#"<tr><td><a href="/courses/{id}">{name}</a></td><td>{year}</td><td>{institution}</td><td>{location}</td><td>{teacher}</td><td class="num">{n}</td></tr>"#,
            id = c.id,
            name = esc(&c.name),
            year = esc(c.year.as_deref().unwrap_or("")),
            institution = c.institution.as_ref().map(|i| item_text(lang, i)).unwrap_or_default(),
            location = c
                .location
                .as_ref()
                .map(|l| esc(&l.display_name_in(lang)))
                .unwrap_or_default(),
            teacher = c
                .teacher
                .as_ref()
                .map(|p| format!(r#"<a href="/people/{}">{}</a>"#, p.id, esc(&p.display_name())))
                .unwrap_or_default(),
            n = c.students,
        );
    }
    if list.is_empty() {
        rows = format!(
            r#"<tr><td colspan="6" class="muted">{}</td></tr>"#,
            t("There are no courses.")
        );
    }
    page(
        lang,
        t("Courses"),
        &format!(
            r#"<h1>{courses}</h1>
<div class="card scroll"><table><tr><th>{course}</th><th>{year}</th><th>{institution}</th><th>{location}</th><th>{teacher}</th><th>{students}</th></tr>{rows}</table></div>
<div class="card"><h2>{add_course}</h2>
<form class="row" method="post" action="/courses"><input name="name" placeholder="{course_name}" required><button>{add}</button></form></div>"#,
            courses = t("Courses"),
            course = t("Course"),
            year = t("Year"),
            institution = t("Institution"),
            location = t("Location"),
            teacher = t("Teacher"),
            students = t("Students"),
            add_course = t("Add a course"),
            course_name = t("Name of the course"),
            add = t("Add"),
        ),
    )
}

pub fn course_html(lang: Lang, course: &Course, students: &[Person], people: &[PersonWithRoles]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let id = &course.id;
    let mut rows = String::new();
    for s in students {
        rows += &format!(
            r#"<tr><td><a href="/people/{pid}">{name}</a></td><td>{place}</td><td>{occupations}</td>
<td><form class="inline" method="post" action="/courses/{id}/students/{pid}/remove"><button class="plain">{remove}</button></form></td></tr>"#,
            pid = s.id,
            name = esc(&s.display_name()),
            place = s
                .birth_place
                .as_ref()
                .map(|b| esc(&b.display_name_in(lang)))
                .unwrap_or_default(),
            occupations = s
                .occupations
                .iter()
                .map(|o| item_text(lang, o))
                .collect::<Vec<_>>()
                .join(", "),
            remove = t("Remove from the course"),
        );
    }
    if students.is_empty() {
        rows = format!(
            r#"<tr><td colspan="4" class="muted">{}</td></tr>"#,
            t("No students yet. Add them below or import a CSV table.")
        );
    }
    let enrolled: Vec<&str> = students.iter().map(|s| s.id.as_str()).collect();
    let item_line = |label: &str, item: &Option<Place>, path: &str| {
        let value = item
            .as_ref()
            .map(|i| item_text(lang, i))
            .unwrap_or_else(|| format!(r#"<span class="muted">{}</span>"#, t("not given")));
        let clear = if item.is_some() {
            format!(
                r#" <form class="inline" method="post" action="/courses/{id}/{path}/clear"><button class="plain">{}</button></form>"#,
                t("Remove")
            )
        } else {
            String::new()
        };
        format!(
            r#"<p>{label}: {value} <a href="/courses/{id}/{path}">{change}</a>{clear}</p>"#,
            change = t("change")
        )
    };
    let teacher = match &course.teacher {
        Some(p) => format!(r#"<a href="/people/{}">{}</a>"#, p.id, esc(&p.display_name())),
        None => format!(r#"<span class="muted">{}</span>"#, t("not given")),
    };
    page(
        lang,
        &course.name,
        &format!(
            r#"<p><a href="/courses">&larr; {all}</a></p>
<h1>{name}</h1>
<div class="card"><h2>{details}</h2>
<form method="post" action="/courses/{id}">
<p class="row"><label>{name_t} <input name="name" value="{name}" required></label>
<label>{year_t} <input name="year" value="{year}" placeholder="2026-2027" size="10"></label></p>
<p><label>{description_t}<br><textarea name="description" rows="2">{description}</textarea></label></p>
<p><button class="plain">{save}</button></p></form>
{institution}{location}
<p>{teacher_t}: {teacher}</p>
<form class="row" method="post" action="/courses/{id}/teacher">
<select name="existing" onchange="this.form.name.disabled = this.value !== ''"><option value="">{new_person}</option>{teachers}</select>
<input name="name" placeholder="{first_optional}"><button class="plain">{set_teacher}</button></form>
<p class="muted">{teacher_note}</p></div>
<div class="card"><h2>{students_t} ({n})</h2>
<p><a href="/people?course={id}">{see_people}</a></p>
<div class="scroll"><table><tr><th>{first}</th><th>{birth}</th><th>{occupation}</th><th></th></tr>{rows}</table></div>
<h3>{add_student}</h3>
<form class="row" method="post" action="/courses/{id}/students">
<select name="existing" onchange="this.form.name.disabled = this.value !== ''"><option value="">{new_person}</option>{candidates}</select>
<input name="name" placeholder="{first}"><button>{add}</button></form></div>
<div class="card"><h2>{import_t}</h2>
<p class="muted">{import_note}</p>
<form method="post" action="/courses/{id}/import">
<p><input type="file" accept=".csv,.tsv,.txt,text/csv" id="csvFile"></p>
<textarea name="csv" id="csvText" rows="6" placeholder="name&#10;Ana&#10;Luis" required></textarea>
<p><button>{check}</button></p></form>
<script>
document.getElementById('csvFile').addEventListener('change', function (e) {{
  var file = e.target.files[0]; if (!file) return;
  var reader = new FileReader();
  reader.onload = function () {{ document.getElementById('csvText').value = reader.result; }};
  reader.readAsText(file);
}});
</script></div>
<div class="card"><h2>{remove_t}</h2>
<form method="post" action="/courses/{id}/delete" onsubmit="return confirm('{confirm}')"><button class="danger">{remove_course}</button></form>
<p class="muted">{remove_note}</p></div>"#,
            all = t("All courses"),
            name = esc(&course.name),
            details = t("Details"),
            name_t = t("Name"),
            year_t = t("Year"),
            year = esc(course.year.as_deref().unwrap_or("")),
            description_t = t("Description"),
            description = esc(course.description.as_deref().unwrap_or("")),
            save = t("Save"),
            institution = item_line(t("Institution"), &course.institution, "institution"),
            location = item_line(t("Location"), &course.location, "location"),
            teacher_t = t("Teacher"),
            new_person = t("A new person"),
            teachers = people_options(lang, people, &[]),
            first_optional = t("First name"),
            set_teacher = t("Set the teacher"),
            teacher_note = t(
                "The teacher is a person of the graph. Choose a person in the list, or write the name of a new person. To remove the teacher, leave both empty."
            ),
            students_t = t("Students"),
            n = students.len(),
            see_people = t("See these students on the People page"),
            first = t("First name"),
            birth = t("Birth place"),
            occupation = t("Occupation"),
            add_student = t("Add a student"),
            candidates = people_options(lang, people, &enrolled),
            add = t("Add"),
            import_t = t("Import students from a CSV table"),
            import_note = t(
                "Choose a CSV file or paste the table. We read the column 'name' or 'nombre', or else the first column. We keep only the first word of each name. The next page shows what changes. Nothing changes before you confirm."
            ),
            check = t("Check the table"),
            remove_t = t("Remove"),
            confirm = t("Remove the course? The persons stay in the graph."),
            remove_course = t("Remove this course"),
            remove_note = t("The persons stay in the graph. They are only not enrolled in this course."),
        ),
    )
}

pub fn import_html(lang: Lang, course: &Course, rows: &[RosterRow], people: &[PersonWithRoles]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut body = String::new();
    let mut new = 0;
    let mut matched = 0;
    for (i, row) in rows.iter().enumerate() {
        let mut options = String::new();
        let selected = |on: bool| if on { " selected" } else { "" };
        if row.in_course.is_some() {
            options += &format!(
                r#"<option value="skip" selected>{}</option>"#,
                t("Already in the course: do nothing")
            );
        } else {
            options += &format!(
                r#"<option value="new" selected>{}</option>"#,
                esc(&trf(lang, "A new person: {name}", &[("name", &row.name)]))
            );
            new += 1;
        }
        for m in &row.matches {
            if Some(&m.id) == row.in_course.as_ref() {
                continue;
            }
            let roles = people
                .iter()
                .find(|(p, _)| p.id == m.id)
                .map(|(_, r)| r.as_slice())
                .unwrap_or(&[]);
            options += &format!(
                r#"<option value="{id}">{text}</option>"#,
                id = m.id,
                text = esc(&trf(
                    lang,
                    "The person of the graph: {person}",
                    &[(
                        "person",
                        &format!("{} ({})", html::person_with_roles(lang, m, roles), m.id)
                    )]
                )),
            );
        }
        if row.in_course.is_none() {
            options += &format!(
                r#"<option value="skip"{}>{}</option>"#,
                selected(false),
                t("Do not import")
            );
        }
        if !row.matches.is_empty() && row.in_course.is_none() {
            matched += 1;
        }
        let note = if row.in_course.is_some() {
            t("This name is already in the course.")
        } else if !row.matches.is_empty() {
            t("The graph has a person with this name. Is it the same person?")
        } else {
            ""
        };
        body += &format!(
            r#"<tr><td>{n}</td><td><b>{name}</b><input type="hidden" name="name_{i}" value="{name}"></td><td><select name="choice_{i}">{options}</select></td><td class="muted">{note}</td></tr>"#,
            n = i + 1,
            name = esc(&row.name),
        );
    }
    page(
        lang,
        t("Import students"),
        &format!(
            r#"<p><a href="/courses/{id}">&larr; {back}</a></p>
<h1>{title}</h1>
<p>{summary}</p>
<p class="muted">{same_name}</p>
<form method="post" action="/courses/{id}/import/confirm">
<div class="card scroll"><table><tr><th>#</th><th>{first}</th><th>{what}</th><th></th></tr>{body}</table></div>
<p><button>{confirm}</button> <a href="/courses/{id}">{cancel}</a></p></form>"#,
            id = course.id,
            back = t("Cancel"),
            title = esc(&trf(lang, "Import students into {course}", &[("course", &course.name)])),
            summary = esc(&trf(
                lang,
                "Names in the table: {rows}. New names: {new}. Names that are also in the graph: {matched}. Nothing changed yet.",
                &[
                    ("rows", &rows.len().to_string()),
                    ("new", &new.to_string()),
                    ("matched", &matched.to_string())
                ]
            )),
            same_name = t(
                "Two persons can have the same first name. For a name that is already in the graph, choose the person of the graph only if it is the same person."
            ),
            first = t("First name"),
            what = t("What to do"),
            confirm = t("Import"),
            cancel = t("Cancel"),
        ),
    )
}

/// A page to search an item in Wikidata, with autocomplete.
pub struct Picker {
    pub title: String,
    /// The page to go back to.
    pub back: String,
    /// The search (GET) and the choice (POST) go to this address.
    pub action: String,
    /// The kind of suggestions: `occupation`, `item` or `place`.
    pub kind: &'static str,
    pub placeholder: &'static str,
    pub hint: &'static str,
    pub none_found: &'static str,
    pub use_it: &'static str,
}

pub fn picker(lang: Lang, spec: &Picker, query: &str, found: Option<Result<&[Candidate], &str>>) -> String {
    let t = |s: &'static str| tr(lang, s);
    let action = &spec.action;
    let mut results = String::new();
    match found {
        None => {}
        Some(Err(message)) => results += &format!(r#"<p class="error">{}</p>"#, esc(&tr_dynamic(lang, message))),
        Some(Ok([])) => results += &format!("<p>{}</p>", spec.none_found),
        Some(Ok(candidates)) => {
            results += &format!(r#"<form method="post" action="{action}">"#);
            for (i, c) in candidates.iter().enumerate() {
                results += &format!(
                    r#"<p><label><input type="radio" name="qid" value="{qid}" {checked}> <b>{label}</b> <span class="muted">{desc}</span> <a href="https://www.wikidata.org/wiki/{qid}" target="_blank">{qid}</a></label></p>"#,
                    qid = esc(&c.qid),
                    checked = if i == 0 { "checked" } else { "" },
                    label = esc(&c.label),
                    desc = esc(&c.description),
                );
            }
            results += &format!("<button>{}</button></form>", spec.use_it);
        }
    }
    let keep_text = if query.is_empty() {
        String::new()
    } else {
        format!(
            r#"<div class="card"><form method="post" action="{action}"><input type="hidden" name="local" value="{q}"><button class="plain">{keep}</button></form></div>"#,
            q = esc(query),
            keep = esc(&trf(
                lang,
                "Keep '{q}' as text only (no Wikidata link)",
                &[("q", query)]
            )),
        )
    };
    page(
        lang,
        &spec.title,
        &format!(
            r#"<p><a href="{back}">&larr; {back_l}</a></p>
<h1>{title}</h1>
<div class="card"><form class="row" method="get" action="{action}">
<input name="q" id="pickInput" value="{q}" placeholder="{placeholder}" autocomplete="off" autofocus> <button>{search}</button></form>
<ul class="suggest" id="suggest" aria-live="polite"></ul>
<form method="post" action="{action}" id="pick"><input type="hidden" name="qid" id="pickQid"></form>
<p class="muted">{hint}</p>
{results}</div>
{keep_text}
<script>
(function () {{
  var input = document.getElementById('pickInput'), list = document.getElementById('suggest'), timer = null, last = '', seen = {{}};
  function show(items) {{
    list.innerHTML = '';
    items.forEach(function (c) {{
      var li = document.createElement('li'), b = document.createElement('button'), d = document.createElement('span');
      b.type = 'button';
      b.textContent = c.label + ' ';
      d.className = 'muted'; d.textContent = (c.description || '') + ' · ' + c.qid;
      b.appendChild(d);
      b.onclick = function () {{ document.getElementById('pickQid').value = c.qid; document.getElementById('pick').submit(); }};
      li.appendChild(b); list.appendChild(li);
    }});
  }}
  input.addEventListener('input', function () {{
    clearTimeout(timer);
    var text = input.value.trim();
    if (text.length < 2) {{ show([]); return; }}
    // Wait until the user stops typing. Do not ask Wikidata twice for the same text.
    timer = setTimeout(function () {{
      last = text;
      var key = text.toLowerCase();
      if (seen[key]) {{ show(seen[key]); return; }}
      fetch('/suggest/{kind}?lang={code}&q=' + encodeURIComponent(text))
        .then(function (r) {{ return r.ok ? r.json() : []; }})
        .then(function (items) {{ seen[key] = items; if (text === last) {{ show(items); }} }})
        .catch(function () {{ show([]); }});
    }}, 500);
  }});
}})();
</script>"#,
            back = esc(&spec.back),
            back_l = t("Back"),
            title = esc(&spec.title),
            q = esc(query),
            placeholder = spec.placeholder,
            search = t("Search in Wikidata"),
            hint = spec.hint,
            kind = spec.kind,
            code = lang.code(),
        ),
    )
}
