//! The HTML pages. We write plain HTML with `format!`.
//! Every text from a user goes through `esc` first.

use crate::chat::{Mode, Turn};
use crate::checks::Verdict;
use crate::graph::{Person, Relative, Stats, Table};
use crate::llm::seconds;
use crate::relation::Relation;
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
.v-ok { color:#1b7f3b; } .v-wrong { color:var(--warn); } .v-unknown { color:var(--muted); }
@media (prefers-color-scheme: dark) { .v-ok { color:#7ad197; } }
.suggest { list-style:none; padding:0; margin:6px 0; border:1px solid var(--line); border-radius:8px; max-width:560px; }
.suggest:empty { display:none; }
.suggest li button { display:block; width:100%; text-align:left; background:transparent; color:var(--text); border:none; border-bottom:1px solid var(--line); border-radius:0; padding:8px 10px; }
.suggest li:last-child button { border-bottom:none; }
.suggest li button:hover, .suggest li button:focus { background:var(--soft); }
"#;

/// The common frame of all pages.
pub fn page(title: &str, body: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title}</title><style>{STYLE}</style></head>
<body><nav><b>Family Knowledge Graph</b><a href="/">Home</a><a href="/students">Students</a><a href="/chat">Chat</a><a href="/compare">Compare</a><a href="/graph">Graph</a></nav>
<main>{body}</main></body></html>"#,
        title = esc(title)
    )
}

/// A page that shows an error.
pub fn error_page(message: &str) -> String {
    page(
        "Error",
        &format!(
            r#"<div class="card"><h1>Something went wrong</h1><p class="error">{}</p><p><a href="javascript:history.back()">Go back</a></p></div>"#,
            esc(message)
        ),
    )
}

/// The home page.
pub fn home(stats: &Stats, llm_name: &str, wikidata_on: bool) -> String {
    let wikidata = if wikidata_on { "on" } else { "off" };
    page(
        "Family Knowledge Graph",
        &format!(
            r#"<h1>Knowledge Graphs + LLMs</h1>
<div class="card">
<p>This demo has three parts.</p>
<ol>
<li><a href="/students">Students</a>: add the students and, if they want, their family data.</li>
<li><a href="/chat">Chat</a>: ask questions in English or Spanish.</li>
<li><a href="/graph">Graph</a>: see the RDF data and run SPARQL queries.</li>
</ol>
<p class="muted">All family data is voluntary. Each person can share only what they want. We keep only first names.</p>
</div>
<div class="card"><h2>Status</h2>
<p>Students: <b>{}</b>. Persons: <b>{}</b>. Places: <b>{}</b>. Triples: <b>{}</b>.</p>
<p>LLM: <b>{}</b>. Wikidata: <b>{}</b>.</p></div>"#,
            stats.students,
            stats.persons,
            stats.places,
            stats.triples,
            esc(llm_name),
            wikidata
        ),
    )
}

fn birth_place_text(person: &Person) -> String {
    match &person.birth_place {
        Some(place) => esc(&place.display_name()),
        None => r#"<span class="muted">not given</span>"#.to_string(),
    }
}

/// The page with the list of students.
pub fn students(list: &[Person]) -> String {
    let mut rows = String::new();
    for s in list {
        rows += &format!(
            r#"<tr><td><a href="/students/{id}">{name}</a></td><td>{place}</td></tr>"#,
            id = s.id,
            name = esc(&s.display_name()),
            place = birth_place_text(s)
        );
    }
    if list.is_empty() {
        rows = r#"<tr><td colspan="2" class="muted">There are no students. Add some names below.</td></tr>"#.into();
    }
    page(
        "Students",
        &format!(
            r#"<h1>Students</h1>
<div class="card scroll"><table><tr><th>First name</th><th>Birth place</th></tr>{rows}</table></div>
<div class="card"><h2>Add students</h2>
<form method="post" action="/students">
<p class="muted">Write one first name on each line. Do not write family names.</p>
<textarea name="names" rows="4" placeholder="Ana&#10;Luis"></textarea>
<p><button>Add</button></p></form></div>"#
        ),
    )
}

/// The page of one student, with the family.
pub fn student(student: &Person, relatives: &[Relative]) -> String {
    let back = &student.id;
    let mut rows = String::new();
    for r in relatives {
        let p = &r.person;
        rows += &format!(
            r#"<tr><td>{relation}</td>
<td><form class="inline" method="post" action="/people/{id}/name"><input type="hidden" name="back" value="{back}">
<input name="name" value="{name}" placeholder="(no name)" size="10"> <button class="plain">Save</button></form></td>
<td>{place} <a href="/people/{id}/birthplace?back={back}">change</a></td>
<td><form class="inline" method="post" action="/people/{id}/delete" onsubmit="return confirm('Remove this person?')">
<input type="hidden" name="back" value="{back}"><button class="danger">Remove</button></form></td></tr>"#,
            relation = esc(&r.relation.label()),
            id = p.id,
            name = esc(p.name.as_deref().unwrap_or("")),
            place = birth_place_text(p),
        );
    }
    if relatives.is_empty() {
        rows = r#"<tr><td colspan="4" class="muted">No family data. This is fine.</td></tr>"#.into();
    }
    let mut options = String::new();
    for relation in Relation::all() {
        options += &format!(
            r#"<option value="{}">{}</option>"#,
            relation.key(),
            esc(&relation.label())
        );
    }
    let name = esc(&student.display_name());
    page(
        &student.display_name(),
        &format!(
            r#"<p><a href="/students">&larr; All students</a></p>
<h1>{name}</h1>
<p><a href="/students/{id}/graph">See the family graph (rudof)</a></p>
<div class="card"><p>Birth place: {place} <a href="/people/{id}/birthplace?back={id}">change</a></p>
<form class="row" method="post" action="/people/{id}/name"><input type="hidden" name="back" value="{id}">
<label>First name <input name="name" value="{name}" size="12"></label><button class="plain">Save</button></form></div>
<div class="card"><h2>Family</h2>
<p class="muted">All family data is voluntary. Add only what the student wants to share.</p>
<div class="scroll"><table><tr><th>Relation</th><th>First name</th><th>Birth place</th><th></th></tr>{rows}</table></div></div>
<div class="card"><h2>Add a relative</h2>
<form class="row" method="post" action="/students/{id}/relatives">
<select name="relation">{options}</select>
<input name="name" placeholder="First name (optional)">
<button>Add</button></form>
<p class="muted">If you add a grandparent, uncle or aunt, we also add the parent on that side. The parent can have no name.</p></div>
<div class="card"><h2>Remove</h2>
<form method="post" action="/people/{id}/delete" onsubmit="return confirm('Remove the student and all the family data?')">
<input type="hidden" name="back" value=""><button class="danger">Remove this student and all the family data</button></form></div>"#,
            id = student.id,
            place = birth_place_text(student),
        ),
    )
}

/// The page with the neighbourhood graph of a student.
/// rudof draws the diagram in the frame.
pub fn neighbourhood(
    student: &Person,
    depth: usize,
    details: bool,
    options: &DiagramOptions,
    turtle: &str,
    ms: u64,
) -> String {
    let id = &student.id;
    let option = |value: &str, label: &str, selected: bool| {
        let selected = if selected { " selected" } else { "" };
        format!(r#"<option value="{}"{selected}>{}</option>"#, esc(value), esc(label))
    };
    let depths: String = (1..=viz::MAX_DEPTH)
        .map(|d| option(&d.to_string(), &d.to_string(), d == depth))
        .collect();
    let engines: String = Engine::all()
        .iter()
        .map(|e| option(e.key(), e.label(), *e == options.engine))
        .collect();
    let layouts: String = viz::LAYOUTS
        .iter()
        .map(|l| option(&l.to_string(), viz::layout_label(*l), *l == options.layout))
        .collect();
    let mut edges = option("", "Default", options.edges.is_none());
    for e in viz::EDGE_SHAPES {
        let name = e.to_string();
        edges += &option(&name, &name, Some(e) == options.edges);
    }
    let directions = option("top_to_bottom", "Top to bottom", !options.left_to_right)
        + &option("left_to_right", "Left to right", options.left_to_right);
    let spacing = options.spacing.map(|s| s.to_string()).unwrap_or_default();
    let checked = |on: bool| if on { " checked" } else { "" };
    let mut query = format!("depth={depth}&{}", options.to_query());
    if details {
        query += "&details=on";
    }
    let triples = turtle
        .lines()
        .filter(|l| l.ends_with(" .") && !l.starts_with('@'))
        .count();
    page(
        &format!("Graph of {}", student.display_name()),
        &format!(
            r#"<p><a href="/students/{id}">&larr; Back to {name}</a></p>
<h1>Family graph of {name}</h1>
<div class="card">
<form method="get" action="/students/{id}/graph">
<div class="row">
<label>Depth <select name="depth">{depths}</select></label>
<label>Drawing <select name="engine">{engines}</select></label>
<label>Layout <select name="layout">{layouts}</select></label>
</div>
<div class="row" style="margin-top:8px">
<label>Lines <select name="edges">{edges}</select></label>
<label>Direction <select name="direction">{directions}</select></label>
<label>Spacing <input name="spacing" type="number" min="10" max="200" step="10" value="{spacing}" placeholder="40" style="width:6em"></label>
</div>
<div class="row" style="margin-top:8px">
<input type="hidden" name="physics_set" value="1">
<label><input type="checkbox" name="physics"{physics}> Physics (D3: other nodes move when you drag a node)</label>
<label><input type="checkbox" name="details"{details_checked}> Show details (types, genders, descriptions, Spanish names)</label>
<button>Show</button>
</div></form>
<p class="muted">Depth 1: parents, children, siblings and birth place. Depth 2: grandparents, uncles and aunts. Depth 3: their birth places.</p>
<p class="muted">The layouts Layered, Circular and Radial use Graphviz in the browser. Direction applies to Force and Layered.</p>
<p class="muted">rudof found {triples} triples in {time}. {interaction}</p>
<iframe class="diagram" src="/students/{id}/graph.html?{query}" title="Family graph"></iframe>
<p><a href="/students/{id}/graph.html?{query}" target="_blank">Open the diagram in a new tab</a></p>
</div>
<div class="card"><h2>The triples (Turtle)</h2><pre>{turtle}</pre></div>"#,
            name = esc(&student.display_name()),
            physics = checked(options.physics),
            details_checked = checked(details),
            interaction = if options.engine == Engine::GraphvizSvg {
                "The picture is static. It needs Graphviz on the server, but no Internet."
            } else {
                "You can move the nodes and zoom."
            },
            time = seconds(ms),
            turtle = esc(turtle),
        ),
    )
}

/// The page to find a birth place in Wikidata.
pub fn birth_place(person: &Person, back: &str, query: &str, found: Option<Result<&[Candidate], &str>>) -> String {
    let id = &person.id;
    let mut results = String::new();
    match found {
        None => {}
        Some(Err(message)) => results += &format!(r#"<p class="error">{}</p>"#, esc(message)),
        Some(Ok([])) => results += "<p>Wikidata has no place with this name.</p>",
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
            results += "<button>Use this place</button></form>";
        }
    }
    let keep_text = if query.trim().is_empty() {
        String::new()
    } else {
        format!(
            r#"<form method="post" action="/people/{id}/birthplace"><input type="hidden" name="back" value="{back}">
<input type="hidden" name="local" value="{q}"><button class="plain">Keep "{q}" as text only (no Wikidata link)</button></form>"#,
            q = esc(query)
        )
    };
    let clear = if person.birth_place.is_some() {
        format!(
            r#"<form method="post" action="/people/{id}/birthplace/clear"><input type="hidden" name="back" value="{back}"><button class="danger">Remove the birth place</button></form>"#
        )
    } else {
        String::new()
    };
    page(
        "Birth place",
        &format!(
            r#"<p><a href="/students/{back}">&larr; Back</a></p>
<h1>Birth place of {name}</h1>
<div class="card"><form class="row" method="get" action="/people/{id}/birthplace">
<input type="hidden" name="back" value="{back}">
<input name="q" id="placeInput" value="{q}" placeholder="City, town or country" autocomplete="off" autofocus> <button>Search in Wikidata</button></form>
<ul class="suggest" id="suggest" aria-live="polite"></ul>
<form method="post" action="/people/{id}/birthplace" id="pick"><input type="hidden" name="back" value="{back}"><input type="hidden" name="qid" id="pickQid"></form>
<p class="muted">Start to type: Wikidata suggests places. We link the place to Wikidata. Then the chat can use more facts about it.</p>
{results}</div>
<script>
(function () {{
  var input = document.getElementById('placeInput'), list = document.getElementById('suggest'), timer = null, last = '';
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
    timer = setTimeout(function () {{
      last = text;
      fetch('/places/suggest?q=' + encodeURIComponent(text))
        .then(function (r) {{ return r.ok ? r.json() : []; }})
        .then(function (items) {{ if (text === last) {{ show(items); }} }})
        .catch(function () {{ show([]); }});
    }}, 300);
  }});
}})();
</script>
<div class="card">{keep_text}{clear}</div>"#,
            name = esc(&person.display_name()),
            q = esc(query),
        ),
    )
}

/// Show a query result as an HTML table.
pub fn table(t: &Table) -> String {
    if t.rows.is_empty() {
        return r#"<p class="muted">No results.</p>"#.into();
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

const EXAMPLES: [&str; 6] = [
    "Who was born in Spain?",
    "¿Qué estudiantes tienen abuelos nacidos en otro país?",
    "How many students were born in each country?",
    "¿Dónde nacieron las madres de los estudiantes?",
    "Which student has the biggest family in the graph?",
    "Tell me something interesting about the birth places of the grandparents.",
];

/// The chat page.
pub fn chat(turns: &[Turn], llm_name: &str, error: Option<&str>) -> String {
    let mut body = String::new();
    for turn in turns {
        body += &format!(
            r#"<div class="q">{}</div><div class="a">{}</div>"#,
            esc(&turn.question),
            esc(&turn.answer)
        );
        body += &times(turn);
        body += &trace(turn);
    }
    if turns.is_empty() {
        body = r#"<p class="muted">No questions yet. Try one of the examples.</p>"#.into();
    }
    if let Some(e) = error {
        body += &format!(r#"<p class="error">{}</p>"#, esc(e));
    }
    let examples: String = EXAMPLES
        .iter()
        .map(|e| {
            format!(
                r#"<button type="button" class="plain" onclick="fill(this)">{}</button>"#,
                esc(e)
            )
        })
        .collect();
    page(
        "Chat",
        &format!(
            r#"<h1>Chat</h1>
<p class="muted">Ask in English or Spanish. LLM: {llm}. Open "How I found this" to see the steps.</p>
<p class="muted"><label><input type="checkbox" id="showTimes"> Show where the time goes</label></p>
<div class="card">{body}</div>
<div class="card">
<form id="ask" method="post" action="/chat">
<textarea name="question" id="question" rows="2" placeholder="Write a question" required></textarea>
<p class="row"><label>Method <select name="mode" id="mode">{modes}</select></label></p>
<p class="row"><button id="send">Send</button><span id="wait" class="muted"></span></p></form>
<div class="examples muted">Examples: {examples}</div>
<form method="post" action="/chat/reset"><p><button class="plain">New conversation</button></p></form>
</div>
<script>
function fill(b) {{ document.getElementById('question').value = b.textContent; document.getElementById('question').focus(); }}
document.getElementById('ask').addEventListener('submit', function () {{
  document.getElementById('send').disabled = true;
  var start = Date.now(), wait = document.getElementById('wait');
  var tick = function () {{ wait.textContent = 'Working... ' + ((Date.now() - start) / 1000).toFixed(1) + ' s'; }};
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
showTimes.addEventListener('change', applyTimes);
applyTimes();
document.getElementById('question').addEventListener('keydown', function (e) {{
  if (e.key === 'Enter' && !e.shiftKey) {{ e.preventDefault(); document.getElementById('ask').requestSubmit(); }}
}});
window.scrollTo(0, document.body.scrollHeight);
</script>"#,
            llm = esc(llm_name),
            modes = Mode::all()
                .iter()
                .map(|m| format!(r#"<option value="{}">{}</option>"#, m.key(), esc(m.label())))
                .collect::<String>(),
        ),
    )
}

/// The time of each step, with a bar for each step.
fn times(turn: &Turn) -> String {
    let t = &turn.trace;
    let total = t.total_ms.max(1);
    let mut rows = String::new();
    for step in &t.timings {
        let percent = (step.ms * 100 / total).min(100);
        rows += &format!(
            r#"<tr><td>{}</td><td class="num">{}</td><td class="barcell"><div class="bar" style="width:{percent}%"></div></td><td class="muted">{}</td></tr>"#,
            esc(&step.step),
            seconds(step.ms),
            esc(&step.detail)
        );
    }
    format!(
        r#"<details class="times"><summary>Time: {} (LLM: {})</summary><div class="scroll"><table>
<tr><th>Step</th><th>Time</th><th></th><th>Detail</th></tr>{rows}</table></div></details>"#,
        seconds(t.total_ms),
        seconds(t.llm_ms())
    )
}

fn trace(turn: &Turn) -> String {
    let t = &turn.trace;
    let mut out = String::from("<details><summary>How I found this</summary>");
    if t.mode == Mode::Facts {
        out += "<p>Fast method: the LLM got all the class facts as text. There was no SPARQL query and no Wikidata call.</p>";
        out += &format!(r#"<p class="muted">LLM: {}</p></details>"#, esc(&t.llm));
        return out;
    }
    if t.mode == Mode::Verified {
        out += "<p>Strict method: the LLM got all the class facts as text. It listed the facts of its answer. The code checked each fact with Wikidata.</p>";
        out += &checks(turn);
        out += &format!(r#"<p class="muted">LLM: {}</p></details>"#, esc(&t.llm));
        return out;
    }
    match &t.sparql {
        Some(q) => out += &format!("<p>1. The LLM wrote this SPARQL query:</p><pre>{}</pre>", esc(q)),
        None => out += "<p>1. The LLM decided that the question needs no class data.</p>",
    }
    if let Some(tab) = &t.table {
        out += &format!("<p>2. The class graph gave {} rows:</p>{}", tab.rows.len(), table(tab));
    }
    if !t.wikidata.is_empty() {
        let facts: String = t.wikidata.iter().map(|f| format!("<li>{}</li>", esc(f))).collect();
        out += &format!("<p>3. Facts from Wikidata:</p><ul>{facts}</ul>");
    }
    if t.used_backup {
        out += "<p>4. The query gave no rows. The LLM also got all the class facts as text.</p>";
    }
    for e in &t.errors {
        out += &format!(r#"<p class="error">{}</p>"#, esc(e));
    }
    out += &format!(r#"<p class="muted">LLM: {}</p></details>"#, esc(&t.llm));
    out
}

/// The table of the checks (verified mode).
fn checks(turn: &Turn) -> String {
    let t = &turn.trace;
    let mut out = String::new();
    if t.checks.is_empty() {
        out += r#"<p class="muted">The answer had no facts about birth places to check.</p>"#;
    } else {
        let rows: String = t
            .checks
            .iter()
            .map(|c| {
                let class = match c.verdict {
                    Verdict::Verified => "v-ok",
                    Verdict::Wrong => "v-wrong",
                    Verdict::Unknown => "v-unknown",
                };
                format!(
                    r#"<tr><td class="verdict {class}">{}</td><td>{}</td><td class="muted">{}</td></tr>"#,
                    c.verdict.label(),
                    esc(&c.claim.text()),
                    esc(&c.evidence)
                )
            })
            .collect();
        out += &format!(
            r#"<div class="scroll"><table><tr><th>Check</th><th>Claim</th><th>Evidence</th></tr>{rows}</table></div>"#
        );
    }
    if let Some(first) = &t.first_answer {
        out += &format!(
            r#"<p>Some facts were wrong. The LLM wrote the answer again. This was the first answer:</p><div class="a muted">{}</div>"#,
            esc(first)
        );
    }
    out
}

/// One answer for the compare page: the answer, the time and the steps.
pub fn answer_block(turn: &Turn) -> String {
    let badge = if turn.trace.mode == Mode::Verified {
        let wrong = turn.trace.checks.iter().filter(|c| c.verdict == Verdict::Wrong).count();
        let ok = turn
            .trace
            .checks
            .iter()
            .filter(|c| c.verdict == Verdict::Verified)
            .count();
        format!(r#"<p class="muted">Checks: {ok} verified, {wrong} wrong.</p>"#)
    } else {
        String::new()
    };
    format!(
        r#"<div class="a">{}</div><p class="muted">Time: {}</p>{badge}{}{}"#,
        esc(&turn.answer),
        seconds(turn.trace.total_ms),
        times(turn),
        trace(turn)
    )
}

const COMPARE_EXAMPLES: [(&str, &str); 3] = [
    ("Who was born in Andalucía?", "¿Quién nació en Andalucía?"),
    (
        "Who was born in Spain?",
        "List the people whose birth place is in Spain.",
    ),
    (
        "Which students have grandparents born in another country?",
        "¿Qué estudiantes tienen abuelos nacidos en otro país?",
    ),
];

/// The compare page: two questions side by side.
pub fn compare(llm_name: &str) -> String {
    let modes = |selected: Mode| {
        Mode::all()
            .iter()
            .map(|m| {
                let sel = if *m == selected { " selected" } else { "" };
                format!(r#"<option value="{}"{sel}>{}</option>"#, m.key(), esc(m.label()))
            })
            .collect::<String>()
    };
    let panel = |side: &str, mode: Mode| {
        format!(
            r#"<div class="card"><h2>{side}</h2>
<textarea id="q{side}" rows="3" placeholder="Write the question in one way"></textarea>
<p><label>Method <select id="m{side}">{modes}</select></label></p>
<div id="out{side}" class="muted">No answer yet.</div></div>"#,
            modes = modes(mode)
        )
    };
    let examples: String = COMPARE_EXAMPLES
        .iter()
        .map(|(a, b)| {
            format!(
                r#"<button type="button" class="plain" data-a="{a}" data-b="{b}" onclick="pair(this)">{a} / {b}</button>"#,
                a = esc(a),
                b = esc(b)
            )
        })
        .collect();
    page(
        "Compare",
        &format!(
            r#"<h1>Compare two questions</h1>
<p class="muted">Ask the same question in two ways, or with two methods. LLM: {llm}.</p>
<p class="muted">The two questions start at the same time. Ollama answers them in parallel only with <code>OLLAMA_NUM_PARALLEL=2</code>.</p>
<div class="card"><div class="row"><button id="askBoth">Ask both</button>
<button type="button" class="plain" id="copy">Copy A to B</button>
<button type="button" class="plain" id="sameQ">Same question, other method</button>
<span id="wait" class="muted"></span></div>
<div class="examples muted">Examples: {examples}</div></div>
<div class="compare">{a}{b}</div>
<script>
function pair(b) {{ document.getElementById('qA').value = b.dataset.a; document.getElementById('qB').value = b.dataset.b; }}
document.getElementById('copy').onclick = function () {{ document.getElementById('qB').value = document.getElementById('qA').value; }};
document.getElementById('sameQ').onclick = function () {{
  document.getElementById('qB').value = document.getElementById('qA').value;
  var a = document.getElementById('mA'), b = document.getElementById('mB');
  if (b.value === a.value) {{ b.selectedIndex = (a.selectedIndex + 1) % b.options.length; }}
}};
function askOne(side) {{
  var q = document.getElementById('q' + side).value.trim(), out = document.getElementById('out' + side);
  if (!q) {{ out.textContent = 'No question.'; return Promise.resolve(); }}
  var start = Date.now();
  out.textContent = 'Working...';
  var timer = setInterval(function () {{ out.textContent = 'Working... ' + ((Date.now() - start) / 1000).toFixed(1) + ' s'; }}, 100);
  var body = new URLSearchParams({{ question: q, mode: document.getElementById('m' + side).value }});
  return fetch('/compare/ask', {{ method: 'POST', body: body }})
    .then(function (r) {{ return r.text().then(function (t) {{ return {{ ok: r.ok, text: t }}; }}); }})
    .then(function (r) {{
      clearInterval(timer);
      out.classList.remove('muted');
      out.innerHTML = r.ok ? r.text : '<p class="error"></p>';
      if (!r.ok) {{ out.querySelector('.error').textContent = r.text; }}
    }})
    .catch(function (e) {{ clearInterval(timer); out.textContent = 'Error: ' + e; }});
}}
document.getElementById('askBoth').onclick = function () {{
  var btn = this, wait = document.getElementById('wait'), start = Date.now();
  btn.disabled = true; wait.textContent = '';
  Promise.all([askOne('A'), askOne('B')]).then(function () {{
    btn.disabled = false;
    wait.textContent = 'Both done in ' + ((Date.now() - start) / 1000).toFixed(1) + ' s.';
  }});
}};
</script>"#,
            llm = esc(llm_name),
            a = panel("A", Mode::Sparql),
            b = panel("B", Mode::Verified),
        ),
    )
}

pub const DEFAULT_QUERY: &str = "SELECT ?student ?name ?placeName WHERE {
  ?student a kg:Student ; kg:name ?name .
  OPTIONAL { ?student kg:bornIn/rdfs:label ?placeName FILTER(LANG(?placeName) = \"en\") }
}
ORDER BY ?name";

/// The graph page: a SPARQL form and the Turtle data.
pub fn graph(query: &str, result: Option<Result<&Table, &str>>, turtle: &str) -> String {
    let result = match result {
        None => String::new(),
        Some(Ok(t)) => table(t),
        Some(Err(e)) => format!(r#"<p class="error">{}</p>"#, esc(e)),
    };
    page(
        "Graph",
        &format!(
            r#"<h1>The Knowledge Graph</h1>
<div class="card"><h2>SPARQL query</h2>
<p class="muted">The prefixes kg:, person:, place:, wd:, rdf: and rdfs: are ready to use. The query cannot change the data.</p>
<form method="get" action="/graph"><textarea name="query" rows="7" spellcheck="false">{q}</textarea>
<p><button>Run</button></p></form>{result}</div>
<div class="card"><h2>All the data (Turtle)</h2><p><a href="/graph.ttl">Download the file</a></p><pre>{turtle}</pre></div>"#,
            q = esc(query),
            turtle = esc(turtle)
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
        let html = page("A < B", "<p>hi</p>");
        assert!(html.contains("<title>A &lt; B</title>"));
        assert!(html.contains(r#"<a href="/chat">Chat</a>"#));
        assert!(html.contains("<p>hi</p>"));
    }

    #[test]
    fn a_table_escapes_the_cells() {
        let t = Table {
            columns: vec!["x".into()],
            rows: vec![vec!["<i>".into()]],
        };
        assert!(table(&t).contains("<td>&lt;i&gt;</td>"));
    }
}
