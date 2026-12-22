//! The pages with diagrams: the neighbourhood of a person and the birth places.

use super::*;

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
