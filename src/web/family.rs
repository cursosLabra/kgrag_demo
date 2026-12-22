//! The pages of one person: the family, the name, the birth place, the merge and the diagrams.

use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/students", get(students).post(add_students))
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
        .route("/places/suggest", get(suggest_places))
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
    let cards = html::person_cards(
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
