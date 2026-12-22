//! The HTML pages. We write plain HTML with `format!`.
//! Every text from a user goes through `esc` first.

use crate::chat::{Mode, Turn};
use crate::debug::{self, ApiCall, ApiResult};
use crate::graph::{MergePreview, MergeReport, Person, PersonWithRoles, Relative, Stats, Table};
use crate::grounding::{self, GroundCheck};
use crate::i18n::{Lang, tr, tr_dynamic, trf};
use crate::llm::LlmConfig;
use crate::llm::seconds;
use crate::relation::Relation;
use crate::sparql_log::{LoggedQuery, Target};
use crate::viz::{self, DiagramOptions, Engine};
use crate::wikidata::Candidate;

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

pub fn birth_place_text(lang: Lang, person: &Person) -> String {
    match &person.birth_place {
        Some(place) => esc(&place.display_name_in(lang)),
        None => format!(r#"<span class="muted">{}</span>"#, tr(lang, "not given")),
    }
}

/// How we show a person in a list: the name and the relations to the students.
/// For example: "Juan: father of Ana, father of Luis".
pub fn person_with_roles(lang: Lang, person: &Person, roles: &[(Relation, String)]) -> String {
    let name = person.name.clone().unwrap_or_else(|| tr(lang, "(no name)").to_string());
    let mut parts: Vec<String> = Vec::new();
    if person.is_student {
        parts.push(tr(lang, "student").to_string());
    }
    for (relation, student) in roles {
        parts.push(trf(
            lang,
            "{relation} of {student}",
            &[
                ("relation", &relation.label_in(lang).to_lowercase()),
                ("student", student),
            ],
        ));
    }
    if parts.is_empty() {
        name
    } else {
        format!("{name}: {}", parts.join(", "))
    }
}

/// The card to merge this person with another person of the graph.
fn same_person_card(lang: Lang, person: &Person, people: &[PersonWithRoles]) -> String {
    let t = |s: &'static str| tr(lang, s);
    // A person with another gender cannot be the same person.
    let options: String = people
        .iter()
        .filter(|(p, _)| p.id != person.id)
        .filter(|(p, _)| p.gender.is_none() || person.gender.is_none() || p.gender == person.gender)
        .map(|(p, roles)| {
            format!(
                r#"<option value="{}">{}</option>"#,
                p.id,
                esc(&person_with_roles(lang, p, roles))
            )
        })
        .collect();
    let form = if options.is_empty() {
        format!(
            r#"<p class="muted">{}</p>"#,
            t("No other person can be the same person.")
        )
    } else {
        // No person is chosen at the start. The button shows a preview first. It does not merge.
        format!(
            r#"<form class="row" method="get" action="/people/{id}/merge">
<select name="other" required><option value="">{choose}</option>{options}</select><button>{preview}</button></form>"#,
            id = person.id,
            choose = t("Choose a person"),
            preview = t("See what changes"),
        )
    };
    let warning = if person.is_student {
        format!(
            r#"<p><strong>{}</strong></p>"#,
            esc(&trf(
                lang,
                "This card merges the student {name}. To join two parents, open the page of one parent.",
                &[("name", &person.display_name())]
            ))
        )
    } else {
        String::new()
    };
    format!(
        r#"<div class="card"><h2>{title}</h2><p class="muted">{help}</p>{warning}{form}</div>"#,
        title = t("Same person"),
        help = t(
            "Is this person also in the graph a second time? For example, two students have the same father. Choose the other entry and merge. This person keeps its values. The other entry adds the values that this person does not have, and all its family links."
        ),
    )
}

/// The page before a merge: what will change. The user confirms or cancels.
pub fn merge_preview(lang: Lang, person: &Person, other: &Person, preview: &MergePreview) -> String {
    let t = |s: &'static str| tr(lang, s);
    let list = |items: &[String]| -> String {
        if items.is_empty() {
            format!(r#"<p class="muted">{}</p>"#, t("Nothing."))
        } else {
            let li: String = items
                .iter()
                .map(|i| format!("<li><code>{}</code></li>", esc(i)))
                .collect();
            format!("<ul>{li}</ul>")
        }
    };
    let merges: Vec<String> = preview
        .report
        .merged
        .iter()
        .map(|(keep, removed)| {
            trf(
                lang,
                "{removed} is now the same node as {kept}.",
                &[
                    ("removed", &format!("person:{removed}")),
                    ("kept", &format!("person:{keep}")),
                ],
            )
        })
        .collect();
    let dropped: Vec<String> = preview
        .report
        .dropped
        .iter()
        .map(|(id, property, value)| format!("person:{id} kg:{property} {value}"))
        .collect();
    let warning = if preview.students.len() >= 2 {
        format!(
            r#"<p class="error"><strong>{}</strong></p>"#,
            esc(&trf(
                lang,
                "Warning: this merge joins the students {names} into one student. Their families also merge. Is this what you want?",
                &[("names", &preview.students.join(", "))]
            ))
        )
    } else {
        String::new()
    };
    page(
        lang,
        t("Same person"),
        &format!(
            r#"<h1>{title}</h1>
<p>{question}</p>
{warning}
<div class="card"><h2>{merges_t}</h2>{merges}</div>
<div class="card"><h2>{dropped_t}</h2>{dropped}</div>
<div class="card"><h2>{removed_t}</h2>{removed}</div>
<div class="card"><h2>{added_t}</h2>{added}</div>
<div class="card"><h2>{inferred_t}</h2>{inferred}</div>
<div class="card"><h2>{lost_t}</h2>{lost}</div>
<form class="row" method="post" action="/people/{id}/merge"><input type="hidden" name="other" value="{other}">
<button>{confirm}</button> <a href="/people/{id}">{cancel}</a></form>"#,
            title = t("Same person"),
            question = esc(&trf(
                lang,
                "Merge {other} into {person}? Nothing changed yet. Check the changes below.",
                &[("other", &other.display_name()), ("person", &person.display_name())]
            )),
            merges_t = t("The persons that become one"),
            merges = list(&merges),
            dropped_t = t("The values that go away"),
            dropped = list(&dropped),
            removed_t = t("The stored facts that go away"),
            removed = list(&preview.removed),
            added_t = t("The new stored facts"),
            added = list(&preview.added),
            inferred_t = t("The new inferred relations"),
            inferred = list(&preview.new_inferred),
            lost_t = t("The inferred relations that go away"),
            lost = list(&preview.lost_inferred),
            id = person.id,
            other = other.id,
            confirm = t("Confirm the merge"),
            cancel = t("Cancel"),
        ),
    )
}

/// The page after a merge: what the graph did.
pub fn merged(lang: Lang, report: &MergeReport, people: &[PersonWithRoles]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let shown = |id: &str| -> String {
        people
            .iter()
            .find(|(p, _)| p.id == id)
            .map(|(p, roles)| person_with_roles(lang, p, roles))
            .unwrap_or_else(|| id.to_string())
    };
    let merges: String = report
        .merged
        .iter()
        .map(|(keep, removed)| {
            format!(
                "<li>{}</li>",
                esc(&trf(
                    lang,
                    "{removed} is now the same node as {kept}.",
                    &[
                        ("removed", &format!("person:{removed}")),
                        ("kept", &format!("person:{keep}"))
                    ]
                ))
            )
        })
        .collect();
    let dropped = if report.dropped.is_empty() {
        String::new()
    } else {
        let items: String = report
            .dropped
            .iter()
            .map(|(id, property, value)| {
                format!(
                    "<li>{}</li>",
                    esc(&trf(
                        lang,
                        "We did not keep the value {value} of kg:{property} of person:{id}.",
                        &[("value", value), ("property", property), ("id", id)]
                    ))
                )
            })
            .collect();
        format!(
            r#"<p>{}</p><ul>{items}</ul>"#,
            t("The two persons had different values. We kept the values of the person that stays:")
        )
    };
    page(
        lang,
        t("Same person"),
        &format!(
            r#"<h1>{title}</h1><div class="card"><p>{done}</p><ul>{merges}</ul>{dropped}
<p class="muted">{rules}</p>
<p><a href="/people/{id}">{open}</a> · <a href="/people/{id}/graph">{see_graph}</a></p></div>"#,
            title = t("Same person"),
            done = t("The graph merged these persons:"),
            rules = t(
                "The family rules ran again. They infer the new relations, for example: two students with the same father are siblings."
            ),
            id = report.kept,
            open = esc(&trf(
                lang,
                "Open the page of {person}",
                &[("person", &shown(&report.kept))]
            )),
            see_graph = t("See the family graph (rudof)"),
        ),
    )
}

/// The page of one student, with the family.
/// The page of a person: a student or a relative.
/// Each relative has a link to its own page. There you can add its family,
/// for example the father of the father.
pub fn person(lang: Lang, person: &Person, relatives: &[Relative], people: &[PersonWithRoles], cards: &str) -> String {
    let t = |s: &'static str| tr(lang, s);
    let back = &person.id;
    let mut rows = String::new();
    for r in relatives {
        let p = &r.person;
        let student_mark = if p.is_student {
            format!(r#" <span class="muted">({})</span>"#, t("student"))
        } else {
            String::new()
        };
        rows += &format!(
            r#"<tr><td><a href="/people/{id}" title="{open_title}">{relation}</a>{student_mark}</td>
<td><form class="inline" method="post" action="/people/{id}/name"><input type="hidden" name="back" value="{back}">
<input name="name" value="{name}" placeholder="{no_name}" size="10"> <button class="plain">{save}</button></form></td>
<td>{place} <a href="/people/{id}/birthplace?back={back}">{change}</a></td>
<td><a href="/people/{id}">{family_of}</a></td>
<td><form class="inline" method="post" action="/people/{id}/delete" onsubmit="return confirm('{confirm}')">
<input type="hidden" name="back" value="{back}"><button class="danger">{remove}</button></form></td></tr>"#,
            relation = esc(&r.relation.label_in(lang)),
            id = p.id,
            name = esc(p.name.as_deref().unwrap_or("")),
            place = birth_place_text(lang, p),
            no_name = t("(no name)"),
            save = t("Save"),
            change = t("change"),
            open_title = t("Open the page of this person"),
            family_of = t("Family of this person"),
            confirm = t("Remove this person?"),
            remove = t("Remove"),
        );
    }
    if relatives.is_empty() {
        rows = format!(
            r#"<tr><td colspan="5" class="muted">{}</td></tr>"#,
            t("No family data. This is fine.")
        );
    }
    let mut options = String::new();
    for relation in Relation::all() {
        options += &format!(
            r#"<option value="{}">{}</option>"#,
            relation.key(),
            esc(&relation.label_in(lang))
        );
    }
    let name = esc(&person.display_name());
    let base = if person.is_student { "students" } else { "people" };
    let title_note = if person.is_student {
        format!(r#" <span class="muted">({})</span>"#, t("student"))
    } else {
        String::new()
    };
    let intro = format!(
        r#"<p class="muted">{}</p>"#,
        t("The relations below are from the point of view of this person.")
    );
    // After we remove a person, we go to the page of the first relative.
    let next = relatives.first().map(|r| r.person.id.as_str()).unwrap_or("");
    let remove_card = format!(
        r#"<div class="card"><h2>{remove}</h2>
<form class="row" method="post" action="/people/{id}/delete" onsubmit="return confirm('{confirm}')">
<input type="hidden" name="back" value="{next}"><button class="danger">{remove_one}</button></form>
<form class="row" method="post" action="/people/{id}/delete" onsubmit="return confirm('{confirm_all}')">
<input type="hidden" name="back" value=""><input type="hidden" name="family" value="on"><button class="danger">{remove_all}</button></form>
<p class="muted">{remove_note}</p></div>"#,
        id = person.id,
        remove = t("Remove"),
        confirm = t("Remove this person?"),
        remove_one = t("Remove only this person"),
        confirm_all = t("Remove this person and the family data?"),
        remove_all = t("Remove this person and the family data"),
        remove_note = t(
            "The second button also removes the relatives of this person. It does not remove relatives that are students or teachers: they have their own data."
        ),
    );
    page(
        lang,
        &person.display_name(),
        &format!(
            r#"<p><a href="/people">&larr; {all}</a></p>
<h1>{name}{title_note}</h1>
{intro}
<p><a href="/{base}/{id}/graph">{see_graph}</a></p>
<div class="card"><p>{birth}: {place} <a href="/people/{id}/birthplace?back={id}">{change}</a></p>
<form class="row" method="post" action="/people/{id}/name"><input type="hidden" name="back" value="{id}">
<label>{first} <input name="name" value="{name}" size="12"></label><button class="plain">{save}</button></form></div>
{cards}
<div class="card"><h2>{family}</h2>
<p class="muted">{voluntary}</p>
<div class="scroll"><table><tr><th>{relation}</th><th>{first}</th><th>{birth}</th><th></th><th></th></tr>{rows}</table></div>
<p class="muted">{navigate}</p></div>
<div class="card"><h2>{add_relative}</h2>
<form class="row" method="post" action="/{base}/{id}/relatives">
<select name="relation">{options}</select>
<select name="existing" onchange="this.form.name.disabled = this.value !== ''"><option value="">{new_person}</option>{existing}</select>
<input name="name" placeholder="{first_optional}">
<button>{add}</button></form>
<p class="muted">{existing_note}</p>
<p class="muted">{side_note}</p></div>
{same_card}
{remove_card}"#,
            same_card = same_person_card(lang, person, people),
            id = person.id,
            place = birth_place_text(lang, person),
            all = t("All people"),
            see_graph = t("See the family graph (rudof)"),
            birth = t("Birth place"),
            change = t("change"),
            first = t("First name"),
            save = t("Save"),
            family = t("Family"),
            voluntary = t("All family data is voluntary. Add only what the person wants to share."),
            relation = t("Relation"),
            navigate = t(
                "Click a relation to open the page of that person. There you can add its family, for example the father of the father."
            ),
            add_relative = t("Add a relative"),
            new_person = t("A new person"),
            existing = people
                .iter()
                .filter(|(p, _)| p.id != person.id)
                .map(|(p, roles)| format!(
                    r#"<option value="{}">{}</option>"#,
                    p.id,
                    esc(&person_with_roles(lang, p, roles))
                ))
                .collect::<String>(),
            existing_note = t(
                "Is the relative already in the graph? For example, the father of another student, or a teacher. Choose this person in the list. Then the graph does not have the same person two times."
            ),
            first_optional = t("First name (optional)"),
            add = t("Add"),
            side_note = t(
                "If you add a grandparent, uncle or aunt, we also add the parent on that side. The parent can have no name."
            ),
        ),
    )
}

/// The page with the neighbourhood graph of a student.
/// rudof draws the diagram in the frame.
/// What the family graph shows.
pub struct GraphView {
    /// How many steps from the person.
    pub depth: usize,
    /// Show also names, labels and types.
    pub details: bool,
    /// Show also the links that the rules inferred.
    pub inferred: bool,
}

pub fn neighbourhood(
    lang: Lang,
    student: &Person,
    view: &GraphView,
    options: &DiagramOptions,
    turtle: &str,
    ms: u64,
) -> String {
    let GraphView {
        depth,
        details,
        inferred,
    } = *view;
    let t = |s: &'static str| tr(lang, s);
    let id = &student.id;
    // The graph of a student is under /students. The graph of a relative is under /people.
    let base = if student.is_student { "students" } else { "people" };
    let option = |value: &str, label: &str, selected: bool| {
        let selected = if selected { " selected" } else { "" };
        format!(r#"<option value="{}"{selected}>{}</option>"#, esc(value), esc(label))
    };
    let depths: String = (1..=viz::MAX_DEPTH)
        .map(|d| option(&d.to_string(), &d.to_string(), d == depth))
        .collect();
    let engines: String = Engine::all()
        .iter()
        .map(|e| option(e.key(), t(e.label()), *e == options.engine))
        .collect();
    let layouts: String = viz::LAYOUTS
        .iter()
        .map(|l| option(&l.to_string(), t(viz::layout_label(*l)), *l == options.layout))
        .collect();
    let mut edges = option("", t("Default"), options.edges.is_none());
    for e in viz::EDGE_SHAPES {
        let name = e.to_string();
        edges += &option(&name, &name, Some(e) == options.edges);
    }
    let directions = option("top_to_bottom", t("Top to bottom"), !options.left_to_right)
        + &option("left_to_right", t("Left to right"), options.left_to_right);
    let spacing = options.spacing.map(|s| s.to_string()).unwrap_or_default();
    let checked = |on: bool| if on { " checked" } else { "" };
    let mut query = format!("depth={depth}&{}", options.to_query());
    if details {
        query += "&details=on";
    }
    if !inferred {
        query += "&view=declared";
    }
    let views =
        option("inferred", t("Declared and inferred"), inferred) + &option("declared", t("Only declared"), !inferred);
    let triples = turtle
        .lines()
        .filter(|l| l.ends_with(" .") && !l.starts_with('@'))
        .count();
    let name = esc(&student.display_name());
    page(
        lang,
        &trf(lang, "Graph of {name}", &[("name", &student.display_name())]),
        &format!(
            r#"<p><a href="/people/{id}">&larr; {back}</a></p>
<h1>{title}</h1>
<div class="card">
<form method="get" action="/{base}/{id}/graph">
<div class="row">
<label>{view_l} <select name="view">{views}</select></label>
<label>{depth_l} <select name="depth">{depths}</select></label>
<label>{drawing_l} <select name="engine">{engines}</select></label>
<label>{layout_l} <select name="layout">{layouts}</select></label>
</div>
<div class="row" style="margin-top:8px">
<label>{lines_l} <select name="edges">{edges}</select></label>
<label>{direction_l} <select name="direction">{directions}</select></label>
<label>{spacing_l} <input name="spacing" type="number" min="10" max="200" step="10" value="{spacing}" placeholder="40" style="width:6em"></label>
</div>
<div class="row" style="margin-top:8px">
<input type="hidden" name="physics_set" value="1">
<label><input type="checkbox" name="physics"{physics}> {physics_l}</label>
<label><input type="checkbox" name="details"{details_checked}> {details_l}</label>
<button>{show}</button>
</div></form>
<p class="muted">{view_note}</p>
<p class="muted">{depth_note}</p>
<p class="muted">{layout_note}</p>
<p class="muted">{found} {interaction}</p>
<iframe class="diagram" src="/{base}/{id}/graph.html?{query}" title="{family_graph}"></iframe>
<p><a href="/{base}/{id}/graph.html?{query}" target="_blank">{open_tab}</a></p>
</div>
<div class="card"><h2>{triples_title}</h2><pre>{turtle}</pre></div>"#,
            back = trf(lang, "Back to {name}", &[("name", &name)]),
            title = trf(lang, "Family graph of {name}", &[("name", &name)]),
            depth_l = t("Depth"),
            drawing_l = t("Drawing"),
            layout_l = t("Layout"),
            lines_l = t("Lines"),
            direction_l = t("Direction"),
            spacing_l = t("Spacing"),
            physics_l = t("Physics (D3: other nodes move when you drag a node)"),
            details_l = t("Show details (types, genders, descriptions, Spanish names)"),
            show = t("Show"),
            view_l = t("Links"),
            view_note = if inferred {
                t(
                    "You see the declared links and the links that the rules inferred, for example kg:hasGrandfather. The inferred links are blue and dashed. See the Rules page.",
                )
            } else {
                t("You see only the declared links: the facts in the data file.")
            },
            depth_note = t(
                "Depth 1: parents, children, siblings and birth place. Depth 2: grandparents, uncles and aunts. Depth 3: their birth places."
            ),
            layout_note = t(
                "The layouts Layered, Circular and Radial use Graphviz in the browser. Direction applies to Force and Layered."
            ),
            found = trf(
                lang,
                "rudof found {triples} triples in {time}.",
                &[("triples", &triples.to_string()), ("time", &seconds(ms))]
            ),
            physics = checked(options.physics),
            details_checked = checked(details),
            interaction = if options.engine == Engine::GraphvizSvg {
                t("The picture is static. It needs Graphviz on the server, but no Internet.")
            } else {
                t("You can move the nodes and zoom.")
            },
            family_graph = t("Family graph"),
            open_tab = t("Open the diagram in a new tab"),
            triples_title = t("The triples (Turtle)"),
            turtle = esc(turtle),
        ),
    )
}

/// The page to find a birth place in Wikidata.
pub fn birth_place(
    lang: Lang,
    person: &Person,
    back: &str,
    query: &str,
    found: Option<Result<&[Candidate], &str>>,
) -> String {
    let t = |s: &'static str| tr(lang, s);
    let id = &person.id;
    let mut results = String::new();
    match found {
        None => {}
        Some(Err(message)) => results += &format!(r#"<p class="error">{}</p>"#, esc(&tr_dynamic(lang, message))),
        Some(Ok([])) => results += &format!("<p>{}</p>", t("Wikidata has no place with this name.")),
        Some(Ok(candidates)) => {
            results += &format!(
                r#"<form method="post" action="/people/{id}/birthplace"><input type="hidden" name="back" value="{back}">"#
            );
            for (i, c) in candidates.iter().enumerate() {
                let checked = if i == 0 { "checked" } else { "" };
                results += &format!(
                    r#"<p><label><input type="radio" name="qid" value="{qid}" {checked}> <b>{label}</b> <span class="muted">{desc}</span> <a href="https://www.wikidata.org/wiki/{qid}" target="_blank">{qid}</a></label></p>"#,
                    qid = esc(&c.qid),
                    label = esc(&c.label),
                    desc = esc(&c.description),
                );
            }
            results += &format!("<button>{}</button></form>", t("Use this place"));
        }
    }
    let keep_text = if query.trim().is_empty() {
        String::new()
    } else {
        format!(
            r#"<form method="post" action="/people/{id}/birthplace"><input type="hidden" name="back" value="{back}">
<input type="hidden" name="local" value="{q}"><button class="plain">{keep}</button></form>"#,
            q = esc(query),
            keep = trf(
                lang,
                "Keep '{q}' as text only (no Wikidata link)",
                &[("q", &esc(query))]
            ),
        )
    };
    let clear = if person.birth_place.is_some() {
        format!(
            r#"<form method="post" action="/people/{id}/birthplace/clear"><input type="hidden" name="back" value="{back}"><button class="danger">{}</button></form>"#,
            t("Remove the birth place")
        )
    } else {
        String::new()
    };
    page(
        lang,
        t("Birth place"),
        &format!(
            r#"<p><a href="/people/{back}">&larr; {back_l}</a></p>
<h1>{title}</h1>
<div class="card"><form class="row" method="get" action="/people/{id}/birthplace">
<input type="hidden" name="back" value="{back}">
<input name="q" id="placeInput" value="{q}" placeholder="{placeholder}" autocomplete="off" autofocus> <button>{search}</button></form>
<ul class="suggest" id="suggest" aria-live="polite"></ul>
<form method="post" action="/people/{id}/birthplace" id="pick"><input type="hidden" name="back" value="{back}"><input type="hidden" name="qid" id="pickQid"></form>
<p class="muted">{hint}</p>
{results}</div>
<script>
(function () {{
  var input = document.getElementById('placeInput'), list = document.getElementById('suggest'), timer = null, last = '', seen = {{}};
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
      fetch('/places/suggest?lang={code}&q=' + encodeURIComponent(text))
        .then(function (r) {{ return r.ok ? r.json() : []; }})
        .then(function (items) {{ seen[key] = items; if (text === last) {{ show(items); }} }})
        .catch(function () {{ show([]); }});
    }}, 500);
  }});
}})();
</script>
<div class="card">{keep_text}{clear}</div>"#,
            q = esc(query),
            back_l = t("Back"),
            title = trf(lang, "Birth place of {name}", &[("name", &esc(&person.display_name()))]),
            placeholder = t("City, town or country"),
            search = t("Search in Wikidata"),
            hint = t(
                "Start to type: Wikidata suggests places. We link the place to Wikidata. Then the chat can use more facts about it."
            ),
            code = lang.code(),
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

/// The examples of the chat page, in English. We translate them for the page.
const EXAMPLES: [&str; 6] = [
    "Who was born in Spain?",
    "Which students have grandparents born in another country?",
    "How many students were born in each country?",
    "Where were the mothers of the students born?",
    "Which student has the biggest family in the graph?",
    "Tell me something interesting about the birth places of the grandparents.",
];

/// The chat page.
pub fn chat(lang: Lang, turns: &[Turn], models: &[ModelOption], error: Option<&str>) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut body = String::new();
    for turn in turns {
        body += &format!(
            r#"<div class="q">{}</div><div class="a">{}</div>"#,
            esc(&turn.question),
            esc(&turn.answer)
        );
        if models.len() > 1 {
            body += &format!(r#"<p class="muted">LLM: {}</p>"#, esc(&turn.trace.llm));
        }
        body += &grounding(lang, turn);
        body += &times(lang, turn);
        body += &trace(lang, turn);
    }
    if turns.is_empty() {
        body = format!(
            r#"<p class="muted">{}</p>"#,
            t("No questions yet. Try one of the examples.")
        );
    }
    if let Some(e) = error {
        let message = trf(lang, "The question failed: {error}", &[("error", e)]);
        body += &format!(r#"<p class="error">{}</p>"#, esc(&message));
    }
    let examples: String = EXAMPLES
        .iter()
        .map(|e| {
            format!(
                r#"<button type="button" class="plain" onclick="fill(this)">{}</button>"#,
                esc(tr(lang, e))
            )
        })
        .collect();
    page(
        lang,
        t("Chat"),
        &format!(
            r#"<h1>{chat}</h1>
<p class="muted">{intro}</p>
<p class="muted"><label><input type="checkbox" id="showTimes"> {show_times}</label></p>
<div class="card">{body}</div>
<div class="card">
<form id="ask" method="post" action="/chat">
<textarea name="question" id="question" rows="2" placeholder="{write}" required></textarea>
<p class="row">{model_choice}<label>{method} <select name="mode" id="mode">{modes}</select></label>
<label title="{ground_help}"><input type="checkbox" name="ground" id="ground" value="1"> {ground_l}</label></p>
<p class="row"><button id="send">{send}</button><span id="wait" class="muted"></span></p></form>
<div class="examples muted">{examples_l} {examples}</div>
{model_errors}
<form method="post" action="/chat/reset"><p><button class="plain">{new}</button></p></form>
</div>
<script>
function fill(b) {{ document.getElementById('question').value = b.textContent; document.getElementById('question').focus(); }}
document.getElementById('ask').addEventListener('submit', function () {{
  document.getElementById('send').disabled = true;
  var start = Date.now(), wait = document.getElementById('wait');
  var tick = function () {{ wait.textContent = '{working} ' + ((Date.now() - start) / 1000).toFixed(1) + ' s'; }};
  tick(); setInterval(tick, 100);
}});
var showTimes = document.getElementById('showTimes');
function applyTimes() {{
  document.querySelectorAll('details.times').forEach(function (d) {{ d.open = showTimes.checked; }});
  try {{ localStorage.setItem('showTimes', showTimes.checked ? '1' : '0'); }} catch (e) {{}}
}}
try {{ showTimes.checked = localStorage.getItem('showTimes') === '1'; }} catch (e) {{}}
var mode = document.getElementById('mode');
try {{ var saved = localStorage.getItem('mode'); if (saved) {{ mode.value = saved; }} }} catch (e) {{}}
mode.addEventListener('change', function () {{ try {{ localStorage.setItem('mode', mode.value); }} catch (e) {{}} }});
var model = document.getElementById('model');
if (model) {{
  try {{ var m = localStorage.getItem('model'); var o = m && model.querySelector('option[value="' + CSS.escape(m) + '"]'); if (o && !o.disabled) {{ model.value = m; }} }} catch (e) {{}}
  model.addEventListener('change', function () {{ try {{ localStorage.setItem('model', model.value); }} catch (e) {{}} }});
}}
var ground = document.getElementById('ground');
try {{ ground.checked = localStorage.getItem('ground') === '1'; }} catch (e) {{}}
ground.addEventListener('change', function () {{ try {{ localStorage.setItem('ground', ground.checked ? '1' : '0'); }} catch (e) {{}} }});
showTimes.addEventListener('change', applyTimes);
applyTimes();
document.getElementById('question').addEventListener('keydown', function (e) {{
  if (e.key === 'Enter' && !e.shiftKey) {{ e.preventDefault(); document.getElementById('ask').requestSubmit(); }}
}});
window.scrollTo(0, document.body.scrollHeight);
</script>"#,
            chat = t("Chat"),
            intro = esc(&trf(
                lang,
                "Ask in English or Spanish. LLM: {llm}. Open 'How I found this' to see the steps.",
                &[("llm", &models.first().map(|m| m.name.clone()).unwrap_or_default())]
            )),
            model_choice = if models.len() > 1 {
                format!(
                    "<label>LLM {}</label>",
                    model_select(lang, "model", "model", models, &models[0].key)
                )
            } else {
                String::new()
            },
            model_errors = model_errors(lang, models),
            show_times = t("Show where the time goes"),
            write = t("Write a question"),
            method = t("Method"),
            ground_l = t("Ground the answer"),
            ground_help = t(
                "Check the facts of the answer in the class graph and in Wikidata, with explanations. Not for the graph-first method: it writes only facts of the graph."
            ),
            send = t("Send"),
            examples_l = t("Examples:"),
            new = t("New conversation"),
            working = t("Working..."),
            modes = Mode::all()
                .iter()
                .map(|m| format!(r#"<option value="{}">{}</option>"#, m.key(), esc(t(m.label()))))
                .collect::<String>(),
        ),
    )
}

/// The time of each step, with a bar for each step.
fn times(lang: Lang, turn: &Turn) -> String {
    let t = &turn.trace;
    let total = t.total_ms.max(1);
    let mut rows = String::new();
    for step in &t.timings {
        let percent = (step.ms * 100 / total).min(100);
        rows += &format!(
            r#"<tr><td>{}</td><td class="num">{}</td><td class="barcell"><div class="bar" style="width:{percent}%"></div></td><td class="muted">{}</td></tr>"#,
            esc(&tr_dynamic(lang, &step.step)),
            seconds(step.ms),
            esc(&step.detail)
        );
    }
    format!(
        r#"<details class="times"><summary>{summary}</summary><div class="scroll"><table>
<tr><th>{step}</th><th>{time}</th><th></th><th>{detail}</th></tr>{rows}</table></div></details>"#,
        summary = trf(
            lang,
            "Time: {total} (LLM: {llm})",
            &[("total", &seconds(t.total_ms)), ("llm", &seconds(t.llm_ms()))]
        ),
        step = tr(lang, "Step"),
        time = tr(lang, "Time"),
        detail = tr(lang, "Detail"),
    )
}

fn trace(lang: Lang, turn: &Turn) -> String {
    let t = &turn.trace;
    let p = |text: &str| format!("<p>{text}</p>");
    let mut out = format!("<details><summary>{}</summary>", tr(lang, "How I found this"));
    let llm = format!(r#"<p class="muted">LLM: {}</p></details>"#, esc(&t.llm));
    if t.mode == Mode::Facts {
        out += &p(tr(
            lang,
            "Fast method: the LLM got all the class facts as text. There was no SPARQL query and no Wikidata call.",
        ));
        return out + &llm;
    }
    if t.mode == Mode::Rag {
        out += &p(tr(
            lang,
            "RAG method: the code wrote texts from the graph. A vector search found the texts nearest to the question. The LLM wrote the answer with these texts.",
        ));
        let n = t.retrieved.len().to_string();
        out += &p(&trf(lang, "The vector search found {n} texts:", &[("n", &n)]));
        let rows: String = t
            .retrieved
            .iter()
            .map(|(score, text)| format!(r#"<tr><td class="num">{score:.3}</td><td>{}</td></tr>"#, esc(text)))
            .collect();
        out += &format!(
            r#"<div class="scroll"><table><tr><th>{}</th><th>{}</th></tr>{rows}</table></div>"#,
            tr(lang, "Similarity"),
            tr(lang, "Text"),
        );
        return out + &llm;
    }
    if t.mode == Mode::Wikidata {
        out += &p(tr(
            lang,
            "Wikidata method: the code linked the names to Wikidata identifiers. The LLM wrote a query for Wikidata. The code checked the query before Wikidata ran it.",
        ));
        let linked: String = t
            .linked
            .iter()
            .map(|l| format!("<li><code>{}</code></li>", esc(l)))
            .collect();
        out += &format!("{}<ul>{linked}</ul>", p(tr(lang, "1. The linked identifiers:")));
        if !t.errors.is_empty() {
            let problems: String = t.errors.iter().map(|e| format!("<li>{}</li>", esc(e))).collect();
            out += &format!(
                r#"{}<ul class="error">{problems}</ul>"#,
                p(tr(lang, "The code found these problems. The LLM corrected the query:"))
            );
        }
        if let Some(q) = &t.sparql {
            out += &format!(
                r#"{}<pre>{}</pre><p><a href="{}">{}</a></p>"#,
                p(tr(lang, "2. The query for Wikidata:")),
                esc(q),
                esc(&sparql_link(Target::Wikidata, q)),
                tr(lang, "Open the query")
            );
        }
        if let Some(tab) = &t.table {
            let n = tab.rows.len().to_string();
            out += &p(&trf(lang, "3. Wikidata gave {n} rows:", &[("n", &n)]));
            out += &table(lang, tab);
        }
        return out + &llm;
    }
    if t.mode == Mode::Graph {
        out += &p(tr(
            lang,
            "Graph-first method: the code found the answer in the graph with a fixed SPARQL query. The LLM did not write facts.",
        ));
        if let Some(u) = &t.understood {
            out += &format!("{}<pre>{}</pre>", p(tr(lang, "1. What the question asks:")), esc(u));
        }
        if !t.wikidata.is_empty() {
            let facts: String = t.wikidata.iter().map(|f| format!("<li>{}</li>", esc(f))).collect();
            out += &format!("{}<ul>{facts}</ul>", p(tr(lang, "Facts from Wikidata:")));
        }
        if let Some(q) = &t.sparql {
            out += &format!("{}<pre>{}</pre>", p(tr(lang, "2. The fixed SPARQL query:")), esc(q));
        }
        if let Some(tab) = &t.table {
            let n = tab.rows.len().to_string();
            out += &p(&trf(lang, "3. The class graph gave {n} rows:", &[("n", &n)]));
            out += &table(lang, tab);
        }
        return out + &llm;
    }
    // The graph-first method can use the SPARQL method for a question with no fixed query.
    if let Some(u) = &t.understood {
        out += &format!(
            "{}<pre>{}</pre>",
            p(tr(lang, "The question has no fixed query. The LLM wrote a query:")),
            esc(u)
        );
    }
    match &t.sparql {
        Some(q) => {
            out += &format!(
                "{}<pre>{}</pre>",
                p(tr(lang, "1. The LLM wrote this SPARQL query:")),
                esc(q)
            )
        }
        None => out += &p(tr(lang, "1. The LLM decided that the question needs no class data.")),
    }
    if let Some(tab) = &t.table {
        let n = tab.rows.len().to_string();
        out += &p(&trf(lang, "2. The class graph gave {n} rows:", &[("n", &n)]));
        out += &table(lang, tab);
    }
    if !t.wikidata.is_empty() {
        let facts: String = t.wikidata.iter().map(|f| format!("<li>{}</li>", esc(f))).collect();
        out += &format!("{}<ul>{facts}</ul>", p(tr(lang, "3. Facts from Wikidata:")));
    }
    if t.used_backup {
        out += &p(tr(
            lang,
            "4. The query gave no rows. The LLM also got all the class facts as text.",
        ));
    }
    for e in &t.errors {
        out += &format!(r#"<p class="error">{}</p>"#, esc(e));
    }
    out + &llm
}

/// The table of some checks: the verdict, the fact, the explanation and the query.
fn check_table(lang: Lang, checks: &[GroundCheck]) -> String {
    if checks.is_empty() {
        return format!(
            r#"<p class="muted">{}</p>"#,
            tr(lang, "The answer had no facts that the code can check.")
        );
    }
    let rows: String = checks
        .iter()
        .map(|c| {
            let steps: String = c
                .steps
                .iter()
                .map(|s| {
                    format!(
                        r#"<li style="margin-left:{}em"><span class="src">{}</span> {}</li>"#,
                        s.depth * 2,
                        esc(s.source.label_in(lang)),
                        esc(&s.text)
                    )
                })
                .collect();
            let query = c
                .query
                .as_ref()
                .map(|(target, q)| {
                    format!(
                        r#"<a href="{}">{}</a>"#,
                        esc(&sparql_link(*target, q)),
                        tr(lang, "Open the query")
                    )
                })
                .unwrap_or_default();
            format!(
                r#"<tr><td class="verdict {}">{}</td><td>{}</td><td><ul class="why">{steps}</ul></td><td class="nowrap">{query}</td></tr>"#,
                c.verdict.class(),
                c.verdict.label_in(lang),
                esc(&c.fact),
            )
        })
        .collect();
    format!(
        r#"<div class="scroll"><table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr>{rows}</table></div>"#,
        tr(lang, "Check"),
        tr(lang, "Fact"),
        tr(lang, "Explanation"),
        tr(lang, "Query"),
    )
}

/// The grounding phase of an answer: the checks of its facts, with explanations.
fn grounding(lang: Lang, turn: &Turn) -> String {
    let t = &turn.trace;
    if !t.grounded {
        return String::new();
    }
    let mut out = format!(
        r#"<details class="grounding" open><summary>{}</summary><p class="muted">{}</p>"#,
        esc(&trf(
            lang,
            "Grounding: {summary}",
            &[("summary", &grounding::summary(&t.checks, lang))]
        )),
        tr(
            lang,
            "The LLM listed the facts of the answer. The code checked each fact in the class graph (with the family rules) and in Wikidata."
        )
    );
    out += &check_table(lang, &t.checks);
    if let Some(first) = &t.first_answer {
        out += &format!(
            r#"<p>{}</p><div class="a muted">{}</div><p class="muted">{}</p>{}"#,
            tr(
                lang,
                "Some facts were wrong or missing. The LLM wrote the answer again with the check report. This was the first answer:"
            ),
            esc(first),
            esc(&grounding::summary(&t.first_checks, lang)),
            check_table(lang, &t.first_checks)
        );
    }
    out + "</details>"
}

/// One answer for the compare page: the answer, the time and the steps.
pub fn answer_block(lang: Lang, turn: &Turn) -> String {
    format!(
        r#"<div class="a">{}</div><p class="muted">{} · LLM: {}</p>{}{}{}"#,
        esc(&turn.answer),
        trf(lang, "Time: {total}", &[("total", &seconds(turn.trace.total_ms))]),
        esc(&turn.trace.llm),
        grounding(lang, turn),
        times(lang, turn),
        trace(lang, turn)
    )
}

/// One model in a list of models.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelOption {
    /// For example `ollama:llama3.2:3b`.
    pub key: String,
    /// For example `ollama / llama3.2:3b`.
    pub name: String,
    /// The questions and the class facts go to the Internet.
    pub cloud: bool,
    /// Why we cannot use the model, for example no API key.
    pub error: Option<String>,
}

/// A `<select>` with the models. A model with an error cannot be chosen.
/// The first model is the default. The page remembers the choice in the browser.
pub fn model_select(lang: Lang, id: &str, name: &str, models: &[ModelOption], selected: &str) -> String {
    let mut options = String::new();
    for m in models {
        let mut label = m.name.clone();
        if m.cloud {
            label += &format!(" ({})", tr(lang, "cloud"));
        }
        let (disabled, title) = match &m.error {
            Some(e) => {
                label += &format!(" ({})", tr(lang, "not available"));
                (" disabled", format!(r#" title="{}""#, esc(&tr_dynamic(lang, e))))
            }
            None => ("", String::new()),
        };
        let sel = if m.key == selected && m.error.is_none() {
            " selected"
        } else {
            ""
        };
        options += &format!(
            r#"<option value="{key}"{sel}{disabled}{title}>{label}</option>"#,
            key = esc(&m.key),
            label = esc(&label)
        );
    }
    format!(r#"<select id="{id}" name="{name}">{options}</select>"#)
}

/// The models with an error, as a short note for the page.
fn model_errors(lang: Lang, models: &[ModelOption]) -> String {
    let lines: String = models
        .iter()
        .filter_map(|m| {
            m.error
                .as_ref()
                .map(|e| format!("<li><code>{}</code>: {}</li>", esc(&m.key), esc(&tr_dynamic(lang, e))))
        })
        .collect();
    if lines.is_empty() {
        String::new()
    } else {
        format!(
            r#"<details class="muted"><summary>{}</summary><ul>{lines}</ul></details>"#,
            tr(lang, "Models that are not available")
        )
    }
}

/// The examples of the compare page: the questions of A and B, in English.
/// The page shows them in its language only. The same question twice compares two methods.
const COMPARE_EXAMPLES: [(&str, &str); 3] = [
    ("Who was born in Andalucía?", "Who was born in Andalucía?"),
    (
        "Who was born in Spain?",
        "List the people whose birth place is in Spain.",
    ),
    (
        "Which students have grandparents born in another country?",
        "Which students have grandparents born in another country?",
    ),
];

/// The compare page: two questions side by side.
pub fn compare(lang: Lang, models: &[ModelOption]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let modes = |selected: Mode| {
        Mode::all()
            .iter()
            .map(|m| {
                let sel = if *m == selected { " selected" } else { "" };
                format!(r#"<option value="{}"{sel}>{}</option>"#, m.key(), esc(t(m.label())))
            })
            .collect::<String>()
    };
    let panel = |side: &str, mode: Mode| {
        format!(
            r#"<div class="card"><h2>{side}</h2>
<textarea id="q{side}" rows="3" placeholder="{placeholder}"></textarea>
{model}<p><label>{method} <select id="m{side}">{modes}</select></label>
<label><input type="checkbox" id="g{side}"> {ground}</label></p>
<div id="out{side}" class="muted">{no_answer}</div></div>"#,
            modes = modes(mode),
            model = if models.len() > 1 {
                format!(
                    "<p><label>LLM {}</label></p>",
                    model_select(lang, &format!("l{side}"), "model", models, &models[0].key)
                )
            } else {
                String::new()
            },
            placeholder = t("Write the question in one way"),
            method = t("Method"),
            ground = t("Ground the answer"),
            no_answer = t("No answer yet."),
        )
    };
    let examples: String = COMPARE_EXAMPLES
        .iter()
        .map(|(a, b)| {
            let (a, b) = (tr(lang, a), tr(lang, b));
            let label = if a == b {
                a.to_string()
            } else {
                format!("{a} / {b}")
            };
            format!(
                r#"<button type="button" class="plain" data-a="{a}" data-b="{b}" onclick="pair(this)">{label}</button>"#,
                a = esc(a),
                b = esc(b),
                label = esc(&label)
            )
        })
        .collect();
    page(
        lang,
        t("Compare"),
        &format!(
            r#"<h1>{title}</h1>
<p class="muted">{intro}</p>
<p class="muted">{parallel}</p>
<div class="card"><div class="row"><button id="askBoth">{ask_both}</button>
<button type="button" class="plain" id="copy">{copy}</button>
<button type="button" class="plain" id="sameQ">{same}</button>
{same_model}
<span id="wait" class="muted"></span></div>
<div class="examples muted">{examples_l} {examples}</div>{model_errors}</div>
<div class="compare">{a}{b}</div>
<script>
function pair(b) {{ document.getElementById('qA').value = b.dataset.a; document.getElementById('qB').value = b.dataset.b; }}
document.getElementById('copy').onclick = function () {{ document.getElementById('qB').value = document.getElementById('qA').value; }};
document.getElementById('sameQ').onclick = function () {{
  document.getElementById('qB').value = document.getElementById('qA').value;
  var a = document.getElementById('mA'), b = document.getElementById('mB');
  if (b.value === a.value) {{ b.selectedIndex = (a.selectedIndex + 1) % b.options.length; }}
}};
var sameM = document.getElementById('sameM');
if (sameM) {{
  sameM.onclick = function () {{
    document.getElementById('qB').value = document.getElementById('qA').value;
    document.getElementById('mB').value = document.getElementById('mA').value;
    document.getElementById('gB').checked = document.getElementById('gA').checked;
    var a = document.getElementById('lA'), b = document.getElementById('lB'), n = b.options.length;
    for (var i = 1; i <= n; i++) {{
      var o = b.options[(a.selectedIndex + i) % n];
      if (!o.disabled && o.value !== a.value) {{ b.value = o.value; break; }}
    }}
  }};
}}
['A', 'B'].forEach(function (side) {{
  var l = document.getElementById('l' + side);
  if (!l) {{ return; }}
  try {{ var m = localStorage.getItem('model' + side); var o = m && l.querySelector('option[value="' + CSS.escape(m) + '"]'); if (o && !o.disabled) {{ l.value = m; }} }} catch (e) {{}}
  l.addEventListener('change', function () {{ try {{ localStorage.setItem('model' + side, l.value); }} catch (e) {{}} }});
}});
function askOne(side) {{
  var q = document.getElementById('q' + side).value.trim(), out = document.getElementById('out' + side);
  if (!q) {{ out.textContent = '{no_question}'; return Promise.resolve(); }}
  var start = Date.now();
  out.textContent = '{working}';
  var timer = setInterval(function () {{ out.textContent = '{working} ' + ((Date.now() - start) / 1000).toFixed(1) + ' s'; }}, 100);
  var body = new URLSearchParams({{ question: q, mode: document.getElementById('m' + side).value }});
  var model = document.getElementById('l' + side);
  if (model) {{ body.append('model', model.value); }}
  if (document.getElementById('g' + side).checked) {{ body.append('ground', '1'); }}
  return fetch('/compare/ask?lang={code}', {{ method: 'POST', body: body }})
    .then(function (r) {{ return r.text().then(function (t) {{ return {{ ok: r.ok, text: t }}; }}); }})
    .then(function (r) {{
      clearInterval(timer);
      out.classList.remove('muted');
      out.innerHTML = r.ok ? r.text : '<p class="error"></p>';
      if (!r.ok) {{ out.querySelector('.error').textContent = r.text; }}
    }})
    .catch(function (e) {{ clearInterval(timer); out.textContent = '{error_l} ' + e; }});
}}
document.getElementById('askBoth').onclick = function () {{
  var btn = this, wait = document.getElementById('wait'), start = Date.now();
  btn.disabled = true; wait.textContent = '';
  Promise.all([askOne('A'), askOne('B')]).then(function () {{
    btn.disabled = false;
    wait.textContent = '{both_done}'.replace('{{s}}', ((Date.now() - start) / 1000).toFixed(1));
  }});
}};
</script>"#,
            title = t("Compare two questions"),
            intro = if models.len() > 1 {
                esc(t(
                    "Ask the same question in two ways, with two methods, or with two LLMs.",
                ))
            } else {
                esc(&trf(
                    lang,
                    "Ask the same question in two ways, or with two methods. LLM: {llm}.",
                    &[("llm", &models.first().map(|m| m.name.clone()).unwrap_or_default())],
                ))
            },
            same_model = if models.len() > 1 {
                format!(
                    r#"<button type="button" class="plain" id="sameM">{}</button>"#,
                    t("Same question, other LLM")
                )
            } else {
                String::new()
            },
            model_errors = model_errors(lang, models),
            parallel = trf(
                lang,
                "The two questions start at the same time. Ollama answers them in parallel only with {var}.",
                &[("var", "<code>OLLAMA_NUM_PARALLEL=2</code>")]
            ),
            ask_both = t("Ask both"),
            copy = t("Copy A to B"),
            same = t("Same question, other method"),
            examples_l = t("Examples:"),
            no_question = t("No question."),
            working = t("Working..."),
            error_l = t("Error:"),
            both_done = t("Both done in {s} s."),
            code = lang.code(),
            a = panel("A", Mode::Graph),
            b = panel("B", Mode::Sparql),
        ),
    )
}

/// The debug page: the LLM settings, a test request and its answer. It never shows the key.
pub fn debug(
    lang: Lang,
    models: &[ModelOption],
    config: Option<&LlmConfig>,
    sent: Option<(&str, &ApiCall, &ApiResult)>,
) -> String {
    let t = |s: &'static str| tr(lang, s);
    let Some(config) = config else {
        return page(
            lang,
            t("Test the LLM settings"),
            &format!(
                r#"<h1>{}</h1><div class="card"><p>{}</p></div>"#,
                t("Test the LLM settings"),
                t("The debug page needs the LLM settings of the server.")
            ),
        );
    };
    let key = debug::key_info(config);
    let key_text = match (&config.api_key, &key.variable) {
        (None, _) => t("not set").to_string(),
        (Some(_), variable) => trf(
            lang,
            "set: {n} characters, from the variable {var}. The page never shows the key.",
            &[
                ("n", &key.chars.to_string()),
                ("var", variable.as_deref().unwrap_or("?")),
            ],
        ),
    };
    let warnings: String = key
        .warnings
        .iter()
        .map(|w| format!(r#"<p class="error">{}</p>"#, tr(lang, w)))
        .collect();
    let row = |name: &str, value: &str| format!("<tr><th>{name}</th><td>{value}</td></tr>");
    let settings = [
        row("LLM_PROVIDER", &esc(config.provider.key())),
        row("LLM_BASE_URL", &format!("<code>{}</code>", esc(&config.base_url))),
        row("LLM_MODEL", &format!("<code>{}</code>", esc(&config.model))),
        row(
            t("Chat endpoint"),
            &format!("<code>{}</code>", esc(&debug::chat_url(config))),
        ),
        row(t("API key"), &esc(&key_text)),
        row(
            "LLM_REASONING_EFFORT",
            &esc(config.reasoning_effort.as_deref().unwrap_or("-")),
        ),
    ]
    .concat();
    let question = sent.map(|(q, _, _)| q).unwrap_or("Say hello in one short sentence.");
    let mut result = String::new();
    if let Some((_, call, answer)) = sent {
        let headers: String = call
            .headers
            .iter()
            .map(|(n, v)| format!("{}: {}\n", esc(n), esc(v)))
            .collect();
        let body = call
            .body
            .as_ref()
            .map(|b| serde_json::to_string_pretty(b).unwrap_or_default())
            .unwrap_or_default();
        let outcome = match &answer.outcome {
            Ok(text) => format!(
                r#"<p class="v-ok verdict">{}</p><pre>{}</pre>"#,
                t("It works."),
                esc(text)
            ),
            Err(e) => format!(r#"<p class="error"><b>{}</b> {}</p>"#, t("It failed:"), esc(e)),
        };
        result = format!(
            r#"<div class="card"><h2>{result_t}</h2>{outcome}</div>
<div class="card"><h2>{request_t}</h2>
<pre>{method} {url}
{headers}
{body}</pre>
<h2>{curl_t}</h2><p class="muted">{curl_hint}</p><pre>{curl}</pre>
<h2>{nu_t}</h2><pre>{nu}</pre></div>
<div class="card"><h2>{response_t}</h2>
<p>{status_t}: <b>{status}</b>. {time_t}: {time}. Content-Type: {ctype}</p>
<pre>{response}</pre></div>"#,
            result_t = t("Result"),
            request_t = t("Request"),
            method = call.method,
            url = esc(&call.url),
            body = esc(&body),
            curl_t = t("The same request with curl (Bash)"),
            curl_hint =
                t("The command reads the key from the environment variable. Run it in the same shell as the server."),
            curl = esc(&debug::curl_command(config, call)),
            nu_t = t("The same request in Nushell"),
            nu = esc(&debug::nushell_command(config, call)),
            response_t = t("Response"),
            status_t = t("HTTP status"),
            status = esc(answer.status.as_deref().unwrap_or(t("no connection"))),
            time_t = t("Time"),
            time = seconds(answer.ms),
            ctype = esc(answer.content_type.as_deref().unwrap_or("-")),
            response = esc(&answer.body),
        );
    }
    page(
        lang,
        t("Test the LLM settings"),
        &format!(
            r#"<h1>{title}</h1>
{chooser}
<div class="card"><h2>{settings_t}</h2>
<div class="scroll"><table>{settings}</table></div>{warnings}
<p class="muted">{restart}</p></div>
<div class="card"><form method="post" action="/debug"><input type="hidden" name="model" value="{model_key}">
<p><label>{question_t}<br><input name="question" value="{question}" style="width:100%"></label></p>
<p class="row"><button name="action" value="chat">{send}</button>
<button class="plain" name="action" value="models">{models}</button></p>
<p class="muted">{note}</p></form></div>
{result}"#,
            title = t("Test the LLM settings"),
            chooser = if models.len() > 1 {
                format!(
                    r#"<form class="row card" method="get" action="/debug"><label>LLM {}</label><button class="plain">{}</button></form>{}"#,
                    model_select(lang, "model", "model", models, &config.key()),
                    t("Show"),
                    model_errors(lang, models)
                )
            } else {
                String::new()
            },
            model_key = esc(&config.key()),
            settings_t = t("Settings"),
            restart = t("The settings come from environment variables. Change them and start the server again."),
            question_t = t("Test question"),
            question = esc(question),
            send = t("Send a test question"),
            models = t("List the models"),
            note = t("The test sends only your question. It sends no class data. A cloud API can charge for it."),
        ),
    )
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

/// The page with the family rules (SPARQL 1.2 RL) and the inferred triples.
/// The state of the schema.org mappings for the Rules page.
pub struct MappingsView<'a> {
    /// The mappings are rules now.
    pub on: bool,
    /// The rules that the mappings give.
    pub rules: &'a str,
}

pub fn rules(
    lang: Lang,
    ontology: &str,
    rules_text: &str,
    counts: &[(String, usize)],
    mappings: &MappingsView,
) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut rows = String::new();
    for (property, count) in counts {
        let query = format!(
            "SELECT ?person ?name ?relative ?relativeName WHERE {{\n  ?person {property} ?relative .\n  OPTIONAL {{ ?person kg:name ?name }}\n  OPTIONAL {{ ?relative kg:name ?relativeName }}\n}}"
        );
        rows += &format!(
            r#"<tr><td><code>{p}</code></td><td class="num">{count}</td><td><a href="/sparql?query={q}">{see}</a></td></tr>"#,
            p = esc(property),
            q = url_encode(&query),
            see = t("See them with SPARQL"),
        );
    }
    if counts.is_empty() {
        rows = format!(
            r#"<tr><td colspan="3" class="muted">{}</td></tr>"#,
            t("No inferred triples yet. Add some family data.")
        );
    }
    page(
        lang,
        t("Rules"),
        &format!(
            r#"<h1>{title}</h1>
<div class="card"><p>{intro1}</p><p>{intro2}</p><p>{intro3}</p></div>
<div class="card"><h2>{inferred_t}</h2>
<div class="scroll"><table><tr><th>{property_t}</th><th>{triples_t}</th><th></th></tr>{rows}</table></div>
<p class="muted">{graph_note}</p></div>
{mappings_card}
<div class="card"><h2>{ontology_t}</h2><p>{ontology_note}</p><p><a href="/ontology.ttl">ontology.ttl</a></p>
<details><summary>{show}</summary><pre>{ontology}</pre></details></div>
<div class="card"><h2>{rules_t}</h2><p class="muted">{file_note}</p><pre>{rules}</pre></div>"#,
            mappings_card = mappings_card(lang, mappings),
            ontology_t = t("The OWL ontology"),
            ontology_note = t(
                "The file ontology/family.ttl defines the classes and the properties, with mappings to schema.org. Some axioms are rules, for example a symmetric property, an inverse property or a property chain. The program translates these axioms to SPARQL 1.2 RL rules. The other rules (a test on the gender, or FILTER) are in rules/family.srl."
            ),
            show = t("Show the ontology"),
            ontology = esc(ontology),
            title = t("Family rules"),
            intro1 = t(
                "The graph stores only a few basic links: kg:hasParent, kg:hasSibling, kg:gender, kg:enrolledIn and kg:teacher."
            ),
            intro2 = t(
                "Rules in SPARQL 1.2 RL infer the other relations, for example kg:hasGrandfather, kg:hasAunt and kg:hasCousin. The rudof engine runs the rules after each change."
            ),
            intro3 = t(
                "The inferred triples are in a separate named graph. The data file keeps only the facts that people gave. SPARQL queries see both."
            ),
            inferred_t = t("Inferred triples"),
            property_t = t("Property"),
            triples_t = t("Triples"),
            graph_note = t("The Turtle text on the Graph page shows only the stored facts."),
            rules_t = t("The rules"),
            file_note = t(
                "First the rules from the OWL axioms, then the rules of the file rules/family.srl. Both files are part of the program. Change them and run cargo run again."
            ),
            rules = esc(rules_text),
        ),
    )
}

/// The card that switches the schema.org mappings on and off.
fn mappings_card(lang: Lang, m: &MappingsView) -> String {
    let t = |s: &'static str| tr(lang, s);
    let query = "SELECT ?child ?parent WHERE {\n  ?c a schema:Person ; schema:parent ?p .\n  OPTIONAL { ?c kg:name ?child }\n  OPTIONAL { ?p kg:name ?parent }\n}";
    let (state, button, value) = if m.on {
        (
            t("On: the rules also give the schema.org terms."),
            t("Switch off the schema.org mappings"),
            "off",
        )
    } else {
        (
            t("Off: the mappings are only documentation."),
            t("Switch on the schema.org mappings"),
            "on",
        )
    };
    let try_it = if m.on {
        format!(
            r#"<p><a href="/sparql?query={q}">{try_t}</a></p>"#,
            q = url_encode(query),
            try_t = t("Try a query with schema.org terms")
        )
    } else {
        String::new()
    };
    format!(
        r#"<div class="card" id="mappings"><h2>{title}</h2>
<p>{intro}</p>
<p><b>{state}</b></p>
<form method="post" action="/rules/mappings"><input type="hidden" name="on" value="{value}"><button>{button}</button></form>
{try_it}
<p class="muted">{note}</p>
<details><summary>{show}</summary><pre>{rules}</pre></details></div>"#,
        title = t("Mappings to schema.org"),
        intro = t(
            "The ontology maps the kg: terms to schema.org, for example kg:hasParent to schema:parent and kg:Person to schema:Person. Switch on the mappings to use them as rules. Then SPARQL queries can use the schema.org terms."
        ),
        note = t(
            "With the mappings, the graph has many more inferred triples. The setting is only in memory: after a restart, it is off. The data file does not change."
        ),
        show = t("Show the rules of the mappings"),
        rules = esc(m.rules),
    )
}

/// The result of a query on the SPARQL page: the table and the time, or the error.
pub type SparqlResult<'a> = Result<(&'a Table, u64), &'a str>;

/// Example queries for the SPARQL page: label, target and query.
fn sparql_examples() -> Vec<(&'static str, Target, String)> {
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
fn sparql_link(target: Target, query: &str) -> String {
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
