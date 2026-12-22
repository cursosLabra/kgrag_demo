//! The pages about the Knowledge Graph itself: the graph, the SPARQL editor, the rules and the ontology.

use super::*;

pub(super) fn routes() -> Router<AppState> {
    Router::new()
        .route("/graph", get(graph_page))
        .route("/graph.ttl", get(graph_file))
        .route("/rules", get(rules_page))
        .route("/rules/mappings", post(set_mappings))
        .route("/ontology.ttl", get(ontology_file))
        .route("/sparql", get(sparql_page))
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

async fn graph_file(State(app): State<AppState>) -> WebResult<Response> {
    let turtle = app.graph.to_turtle()?;
    Ok(([(header::CONTENT_TYPE, "text/turtle; charset=utf-8")], turtle).into_response())
}
