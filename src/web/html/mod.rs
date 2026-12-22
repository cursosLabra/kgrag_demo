//! The HTML pages. We write plain HTML with `format!`.
//! Every text from a user goes through `esc` first.
//!
//! This file has the parts that all pages share: the layout, the style and small helpers.
//! Each group of pages has its own file.

use crate::graph::{MergePreview, MergeReport, Person, PersonWithRoles, Relative, Stats, Table};
use crate::i18n::{Lang, tr, tr_dynamic, trf};
use crate::llm::LlmConfig;
use crate::llm::debug::{self, ApiCall, ApiResult};
use crate::llm::seconds;
use crate::qa::graphrag::Search;
use crate::qa::grounding::{self, GroundCheck};
use crate::qa::router::{Chooser, Route};
use crate::qa::{Mode, Turn};
use crate::relation::Relation;
use crate::sparql_log::{LoggedQuery, Target};
use crate::viz::{self, DiagramOptions, Engine};
use crate::wikidata::Candidate;

mod chat;
mod courses;
mod diagrams;
mod llm_debug;
mod people;
mod person;
mod rules;
mod sparql;

pub use chat::*;
pub use courses::*;
pub use diagrams::*;
pub use llm_debug::*;
pub use people::*;
pub use person::*;
pub use rules::*;
pub use sparql::*;

/// Escape a text for HTML.
pub fn esc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

const STYLE: &str = r#"
:root { --bg:#f7f7fb; --card:#fff; --text:#1d1d27; --muted:#666; --accent:#2f5bd3; --line:#dde; --soft:#eef2ff; --warn:#b3261e; }
@media (prefers-color-scheme: dark) {
  :root { --bg:#15161c; --card:#1f2029; --text:#e8e8ef; --muted:#a0a0b0; --accent:#8aa8ff; --line:#33354a; --soft:#262a40; --warn:#ff8a80; }
}
* { box-sizing: border-box; }
body { margin:0; font-family: system-ui, sans-serif; background:var(--bg); color:var(--text); line-height:1.5; }
nav { background:var(--card); border-bottom:1px solid var(--line); padding:12px 16px; display:flex; gap:20px; flex-wrap:wrap; align-items:center; }
nav b { margin-right:auto; }
nav a { color:var(--accent); text-decoration:none; font-weight:600; }
main { max-width:960px; margin:0 auto; padding:16px; }
.card { background:var(--card); border:1px solid var(--line); border-radius:10px; padding:16px; margin:16px 0; }
h1 { margin:8px 0; } h2 { margin-top:0; font-size:1.2em; }
a { color:var(--accent); }
table { border-collapse:collapse; width:100%; }
th, td { text-align:left; padding:6px 8px; border-bottom:1px solid var(--line); vertical-align:top; }
.scroll { overflow-x:auto; }
input, select, textarea, button { font:inherit; padding:6px 10px; border-radius:6px; border:1px solid var(--line); background:var(--card); color:var(--text); }
button { background:var(--accent); color:#fff; border:none; cursor:pointer; }
button.plain { background:transparent; color:var(--accent); border:1px solid var(--line); }
button.danger { background:transparent; color:var(--warn); border:1px solid var(--warn); }
form.inline { display:inline; }
.row { display:flex; gap:8px; flex-wrap:wrap; align-items:center; }
.muted { color:var(--muted); font-size:.92em; }
.help { margin:.25rem 0; font-size:.88em; }
.help:empty { display:none; }
.error { color:var(--warn); }
pre { background:var(--soft); padding:10px; border-radius:6px; overflow-x:auto; font-size:.88em; }
.q { background:var(--soft); padding:10px 14px; border-radius:10px; margin:12px 0 4px auto; max-width:85%; width:fit-content; }
.a { background:var(--card); border:1px solid var(--line); padding:10px 14px; border-radius:10px; max-width:90%; white-space:pre-wrap; }
details { margin:4px 0 16px; } summary { cursor:pointer; color:var(--muted); }
textarea { width:100%; }
iframe.diagram { width:100%; height:70vh; min-height:360px; border:1px solid var(--line); border-radius:8px; background:#fff; }
td.num { white-space:nowrap; text-align:right; }
td.barcell { width:30%; min-width:60px; }
.bar { height:10px; background:var(--accent); border-radius:3px; min-width:2px; }
td input { width:7.5em; }
.examples button { margin:2px; }
.compare { display:grid; grid-template-columns:1fr 1fr; gap:16px; }
@media (max-width: 760px) { .compare { grid-template-columns:1fr; } }
.compare .card { margin:0; min-width:0; }
.compare .a { max-width:100%; }
select { max-width:100%; }
.verdict { font-weight:700; white-space:nowrap; }
.src { font-size:.8em; padding:0 .4em; border-radius:.6em; background:var(--soft); color:var(--muted); white-space:nowrap; }
ul.why { margin:0; padding-left:1em; } td.nowrap { white-space:nowrap; } ul.why li { margin:.15em 0; }
.v-ok { color:#1b7f3b; } .v-wrong { color:var(--warn); } .v-unknown { color:var(--muted); }
@media (prefers-color-scheme: dark) { .v-ok { color:#7ad197; } }
.suggest { list-style:none; padding:0; margin:6px 0; border:1px solid var(--line); border-radius:8px; max-width:560px; }
.suggest:empty { display:none; }
.suggest li button { display:block; width:100%; text-align:left; background:transparent; color:var(--text); border:none; border-bottom:1px solid var(--line); border-radius:0; padding:8px 10px; }
.suggest li:last-child button { border-bottom:none; }
.suggest li button:hover, .suggest li button:focus { background:var(--soft); }
nav a.lang { display:inline-flex; align-items:center; gap:6px; font-weight:500; border:1px solid var(--line); border-radius:999px; padding:2px 10px; }
nav a.lang svg { width:18px; height:18px; }
"#;

/// The internationalization icon: a globe.
const GLOBE: &str = r#"<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10"/><path d="M2 12h20"/><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"/></svg>"#;

/// The button that changes the language. It shows the other language.
/// The script adds the current page, so the user stays on the same page.
fn language_switch(lang: Lang) -> String {
    let other = lang.other();
    format!(
        r#"<a class="lang" id="langSwitch" href="/lang/{code}" hreflang="{code}" lang="{code}" title="{title}" aria-label="{title}: {name}">{GLOBE}<span>{name}</span></a>
<script>(function () {{
  var p = new URLSearchParams(location.search); p.delete('lang');
  var back = location.pathname + (p.toString() ? '?' + p.toString() : '');
  document.getElementById('langSwitch').href += '?back=' + encodeURIComponent(back);
}})();</script>"#,
        code = other.code(),
        name = other.name(),
        title = tr(lang, "Change the language"),
    )
}

/// The common frame of all pages.
pub fn page(lang: Lang, title: &str, body: &str) -> String {
    let t = |s: &'static str| tr(lang, s);
    format!(
        r#"<!doctype html>
<html lang="{code}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title><style>{STYLE}</style></head>
<body><nav><b>{brand}</b><a href="/">{home}</a><a href="/people">{people}</a><a href="/courses">{courses}</a><a href="/chat">{chat}</a><a href="/compare">{compare}</a><a href="/graph">{graph}</a><a href="/rules">{rules}</a><a href="/sparql">SPARQL</a>{switch}</nav>
<main>{body}</main></body></html>"#,
        code = lang.code(),
        title = esc(title),
        brand = t("Family Knowledge Graph"),
        home = t("Home"),
        people = t("People"),
        courses = t("Courses"),
        chat = t("Chat"),
        compare = t("Compare"),
        graph = t("Graph"),
        rules = t("Rules"),
        switch = language_switch(lang),
    )
}

/// A page that shows an error. We translate the message if the catalog has it.
pub fn error_page(lang: Lang, message: &str) -> String {
    page(
        lang,
        "Error",
        &format!(
            r#"<div class="card"><h1>{title}</h1><p class="error">{msg}</p><p><a href="javascript:history.back()">{back}</a></p></div>"#,
            title = tr(lang, "Something went wrong"),
            msg = esc(&tr_dynamic(lang, message)),
            back = tr(lang, "Go back"),
        ),
    )
}

/// The home page.
pub fn home(lang: Lang, stats: &Stats, llm_name: &str, wikidata_on: bool) -> String {
    let t = |s: &'static str| tr(lang, s);
    let wikidata = if wikidata_on { t("on") } else { t("off") };
    page(
        lang,
        t("Family Knowledge Graph"),
        &format!(
            r#"<h1>{h1}</h1>
<div class="card">
<p>{parts}</p>
<ol>
<li><a href="/people">{people}</a>: {people_text}</li>
<li><a href="/courses">{courses}</a>: {courses_text}</li>
<li><a href="/chat">{chat}</a>: {chat_text}</li>
<li><a href="/compare">{compare}</a>: {compare_text}</li>
<li><a href="/graph">{graph}</a>: {graph_text}</li>
<li><a href="/rules">{rules}</a>: {rules_text}</li>
</ol>
<p class="muted">{voluntary}</p>
</div>
<div class="card"><h2>{status}</h2>
<p>{students}: <b>{}</b>. {persons}: <b>{}</b>. {places}: <b>{}</b>. {triples}: <b>{}</b>. {inferred}: <b>{}</b>.</p>
<p>LLM: <b>{}</b>. Wikidata: <b>{}</b>.</p>
<p><a href="/debug">{debug}</a></p></div>"#,
            stats.students,
            stats.persons,
            stats.places,
            stats.triples,
            stats.inferred,
            esc(llm_name),
            wikidata,
            h1 = t("Knowledge Graphs + LLMs"),
            parts = t("This demo has six parts."),
            students = t("Students"),
            people = t("People"),
            people_text = t("add persons and, if they want, their family data and occupations."),
            courses = t("Courses"),
            courses_text = t("make courses and enroll students by hand or from a CSV table."),
            chat = t("Chat"),
            chat_text = t("ask questions in English or Spanish."),
            compare = t("Compare"),
            compare_text = t("compare two questions or two methods side by side."),
            graph = t("Graph"),
            graph_text = t("see the RDF data and run SPARQL queries."),
            rules = t("Rules"),
            rules_text = t("see how rules infer grandparents, uncles, aunts and cousins."),
            inferred = t("Inferred triples"),
            voluntary =
                t("All family data is voluntary. Each person can share only what they want. We keep only first names."),
            status = t("Status"),
            debug = t("Test the LLM settings"),
            persons = t("Persons"),
            places = t("Places"),
            triples = t("Triples"),
        ),
    )
}

/// Show a query result as an HTML table.
pub fn table(lang: Lang, t: &Table) -> String {
    if t.rows.is_empty() {
        return format!(r#"<p class="muted">{}</p>"#, tr(lang, "No results."));
    }
    let head: String = t.columns.iter().map(|c| format!("<th>{}</th>", esc(c))).collect();
    let body: String = t
        .rows
        .iter()
        .map(|r| {
            format!(
                "<tr>{}</tr>",
                r.iter().map(|c| format!("<td>{}</td>", esc(c))).collect::<String>()
            )
        })
        .collect();
    format!(r#"<div class="scroll"><table><tr>{head}</tr>{body}</table></div>"#)
}

/// Encode a text for a URL query parameter.
fn url_encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn esc_makes_html_safe() {
        assert_eq!(
            esc(r#"<b x="1">'&'</b>"#),
            "&lt;b x=&quot;1&quot;&gt;&#39;&amp;&#39;&lt;/b&gt;"
        );
    }

    #[test]
    fn a_page_has_the_title_and_the_menu() {
        let html = page(Lang::En, "A < B", "<p>hi</p>");
        assert!(html.contains("<title>A &lt; B</title>"));
        assert!(html.contains(r#"<a href="/chat">Chat</a>"#));
        assert!(html.contains("<p>hi</p>"));
        assert!(html.contains(r#"<html lang="en">"#));
        // The language button shows the other language.
        assert!(html.contains(r#"href="/lang/es""#));
        assert!(html.contains("Español"));
    }

    #[test]
    fn a_spanish_page_has_spanish_texts() {
        let html = page(Lang::Es, "x", "");
        assert!(html.contains(r#"<html lang="es">"#));
        assert!(html.contains(r#"<a href="/people">Personas</a>"#));
        assert!(html.contains(r#"href="/lang/en""#));
        assert!(html.contains("<svg"));
    }

    #[test]
    fn a_table_escapes_the_cells() {
        let t = Table {
            columns: vec!["x".into()],
            rows: vec![vec!["<i>".into()]],
        };
        assert!(table(Lang::En, &t).contains("<td>&lt;i&gt;</td>"));
    }
}
