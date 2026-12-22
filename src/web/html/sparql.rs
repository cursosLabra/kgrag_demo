//! The SPARQL page (the editor and the log of the queries) and the graph page.

use super::*;

/// Example queries for the SPARQL page: label, target and query.
pub(super) fn sparql_examples() -> Vec<(&'static str, Target, String)> {
    vec![
        (
            "Students and their birth places",
            Target::Graph,
            "SELECT ?name ?placeName WHERE {\n  ?s a kg:Student ; kg:name ?name .\n  OPTIONAL { ?s kg:bornIn/rdfs:label ?placeName FILTER(LANG(?placeName) = \"en\") }\n}".into(),
        ),
        (
            "Grandparents (an inferred property)",
            Target::Graph,
            "SELECT ?student ?grandparent WHERE {\n  ?s a kg:Student ; kg:name ?student ; kg:hasGrandparent ?g .\n  OPTIONAL { ?g kg:name ?grandparent }\n}".into(),
        ),
        (
            "The same query with only the declared facts (no results)",
            Target::Declared,
            "SELECT ?student ?grandparent WHERE {\n  ?s a kg:Student ; kg:name ?student ; kg:hasGrandparent ?g .\n  OPTIONAL { ?g kg:name ?grandparent }\n}".into(),
        ),
        (
            "Grandparents with a property path (only declared facts)",
            Target::Declared,
            "SELECT ?student ?grandparent WHERE {\n  ?s a kg:Student ; kg:name ?student ; kg:hasParent/kg:hasParent ?g .\n  OPTIONAL { ?g kg:name ?grandparent }\n}".into(),
        ),
        (
            "The regions of Madrid (the Wikidata query of the system)",
            Target::Wikidata,
            crate::wikidata::hierarchy_query(&["Q2807".to_string()]),
        ),
    ]
}

/// A link that opens a query in the SPARQL editor.
pub(super) fn sparql_link(target: Target, query: &str) -> String {
    format!("/sparql?target={}&query={}", target.key(), url_encode(query))
}

/// The SPARQL page: an editor, examples, and the queries that the system ran.
pub fn sparql(
    lang: Lang,
    query: &str,
    target: Target,
    result: Option<SparqlResult<'_>>,
    log: &[LoggedQuery],
) -> String {
    let t = |s: &'static str| tr(lang, s);
    let targets: String = Target::all()
        .iter()
        .map(|x| {
            let selected = if *x == target { " selected" } else { "" };
            format!(
                r#"<option value="{}"{selected}>{}</option>"#,
                x.key(),
                esc(&tr_dynamic(lang, x.label()))
            )
        })
        .collect();
    let result = match result {
        None => String::new(),
        Some(Ok((tab, ms))) => format!(
            r#"<p class="muted">{}</p>{}"#,
            trf(
                lang,
                "{n} results in {s}.",
                &[("n", &tab.rows.len().to_string()), ("s", &seconds(ms))]
            ),
            table(lang, tab)
        ),
        Some(Err(e)) => format!(r#"<p class="error">{}</p>"#, esc(e)),
    };
    let examples: String = sparql_examples()
        .iter()
        .map(|(label, target, q)| {
            format!(
                r#"<li><a href="{}">{}</a> <span class="muted">({})</span></li>"#,
                sparql_link(*target, q),
                esc(&tr_dynamic(lang, label)),
                esc(&tr_dynamic(lang, target.label()))
            )
        })
        .collect();
    let mut rows = String::new();
    for entry in log {
        let outcome = match &entry.outcome {
            Ok(n) => trf(lang, "{n} results", &[("n", &n.to_string())]),
            Err(e) => format!(r#"<span class="error">{}</span>"#, esc(e)),
        };
        rows += &format!(
            r#"<tr><td>{source}<br><span class="muted">{target}</span></td><td class="num">{time}</td><td>{outcome}</td>
<td><details><summary>{show}</summary><pre>{query}</pre></details><a href="{link}">{open}</a></td></tr>"#,
            source = esc(&tr_dynamic(lang, entry.source)),
            target = esc(&tr_dynamic(lang, entry.target.label())),
            time = seconds(entry.ms),
            show = t("Show the query"),
            query = esc(&entry.query),
            link = sparql_link(entry.target, &entry.query),
            open = t("Open in the editor"),
        );
    }
    if log.is_empty() {
        rows = format!(
            r#"<tr><td colspan="4" class="muted">{}</td></tr>"#,
            t("The system has run no query yet. Ask a question in the chat.")
        );
    }
    page(
        lang,
        "SPARQL",
        &format!(
            r#"<h1>SPARQL</h1>
<div class="card">
<form method="get" action="/sparql">
<p><label>{target_l} <select name="target">{targets}</select></label></p>
<textarea name="query" rows="10" spellcheck="false">{q}</textarea>
<p><button>{run}</button></p></form>
<p class="muted">{prefixes}</p>
<p class="muted">{wikidata_note}</p>
{result}</div>
<div class="card"><h2>{examples_t}</h2><ul>{examples}</ul></div>
<div class="card"><h2>{log_t}</h2><p class="muted">{log_note}</p>
<div class="scroll"><table><tr><th>{source_t}</th><th>{time_t}</th><th>{result_t}</th><th>{query_t}</th></tr>{rows}</table></div></div>"#,
            target_l = t("Run on"),
            q = esc(query),
            run = t("Run"),
            prefixes = t(
                "The prefixes kg:, person:, course:, place:, occupation:, wd:, schema:, rdf: and rdfs: are ready to use. The query cannot change the data."
            ),
            wikidata_note = t(
                "Queries on Wikidata go to query.wikidata.org. Write the PREFIX lines that Wikidata does not know. Wikidata limits the number of queries."
            ),
            examples_t = t("Examples"),
            log_t = t("The queries of the system"),
            log_note = t("The last SPARQL queries that the chat and the Wikidata steps ran. The newest first."),
            source_t = t("Source"),
            time_t = t("Time"),
            result_t = t("Result"),
            query_t = t("Query"),
        ),
    )
}

pub const DEFAULT_QUERY: &str = "SELECT ?student ?name ?placeName WHERE {
  ?student a kg:Student ; kg:name ?name .
  OPTIONAL { ?student kg:bornIn/rdfs:label ?placeName FILTER(LANG(?placeName) = \"en\") }
}
ORDER BY ?name";

/// The graph page: a SPARQL form and the Turtle data.
pub fn graph(lang: Lang, query: &str, result: Option<Result<&Table, &str>>, turtle: &str) -> String {
    let t = |s: &'static str| tr(lang, s);
    let result = match result {
        None => String::new(),
        Some(Ok(tab)) => table(lang, tab),
        Some(Err(e)) => format!(r#"<p class="error">{}</p>"#, esc(e)),
    };
    page(
        lang,
        t("Graph"),
        &format!(
            r#"<h1>{title}</h1>
<div class="card"><h2>{sparql}</h2>
<p class="muted">{prefixes}</p>
<form method="get" action="/graph"><textarea name="query" rows="7" spellcheck="false">{q}</textarea>
<p><button>{run}</button> <a href="/sparql">{more}</a></p></form>{result}</div>
<div class="card"><h2>{all}</h2><p><a href="/graph.ttl">{download}</a></p><pre>{turtle}</pre></div>"#,
            q = esc(query),
            turtle = esc(turtle),
            title = t("The Knowledge Graph"),
            sparql = t("SPARQL query"),
            prefixes = t(
                "The prefixes kg:, person:, course:, place:, occupation:, wd:, schema:, rdf: and rdfs: are ready to use. The query cannot change the data."
            ),
            run = t("Run"),
            more = t("More options and the queries of the system: SPARQL page"),
            all = t("All the data (Turtle)"),
            download = t("Download the file"),
        ),
    )
}
