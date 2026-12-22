//! The chat page and the compare page, with the answer, the times, the trace and the checks.

use super::*;

/// The examples of the chat page, in English. We translate them for the page.
pub(super) const EXAMPLES: [&str; 6] = [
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
        body += &format!(r#"<p class="muted">{}</p>"#, esc(&answer_source(lang, turn)));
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
<p class="row">{model_choice}<label>{method} {modes}</label>
<label title="{ground_help}"><input type="checkbox" name="ground" id="ground" value="1"> {ground_l}</label></p>
<p class="muted help" id="modeHelp"></p><p class="muted help" id="modelHelp"></p>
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
{help_script}
bindHelp('mode', 'modeHelp');
bindHelp('model', 'modelHelp');
autoModel('mode', 'model', 'modelHelp');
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
            modes = mode_select(lang, "mode", "mode", Mode::default()),
            help_script = HELP_SCRIPT,
        ),
    )
}

/// The time of each step, with a bar for each step.
pub(super) fn times(lang: Lang, turn: &Turn) -> String {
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

pub(super) fn trace(lang: Lang, turn: &Turn) -> String {
    let t = &turn.trace;
    let p = |text: &str| format!("<p>{text}</p>");
    let mut out = format!("<details><summary>{}</summary>", tr(lang, "How I found this"));
    let llm = format!(r#"<p class="muted">LLM: {}</p></details>"#, esc(&t.llm));
    if let Some(route) = &t.route {
        out += &route_text(lang, route);
    }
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
    if t.mode == Mode::GraphRag
        && let Some(g) = &t.graphrag
    {
        out += &p(&trf(
            lang,
            "GraphRAG method: the code found {n} communities with the Louvain algorithm. The LLM has a report for each community ({new} new reports for this question).",
            &[("n", &g.communities.to_string()), ("new", &g.new_reports.to_string())],
        ));
        match g.search {
            Search::Local => {
                out += &p(&trf(
                    lang,
                    "Local search: the question names {names}. The LLM got their facts and the reports of their communities.",
                    &[("names", &esc(&g.entities.join(", ")))],
                ))
            }
            Search::Global => {
                out += &p(tr(
                    lang,
                    "Global search: the question names no person or place of the graph. The LLM read all the reports and wrote the useful points (map). Then it wrote the answer with the best points (reduce).",
                ))
            }
        }
        let rows: String = g
            .reports
            .iter()
            .map(|(r, members)| {
                format!(
                    "<tr><td><b>{}</b></td><td>{}</td><td>{}</td></tr>",
                    esc(&r.title),
                    esc(&members.join(", ")),
                    esc(&r.summary)
                )
            })
            .collect();
        out += &format!(
            r#"<div class="scroll"><table><tr><th>{}</th><th>{}</th><th>{}</th></tr>{rows}</table></div>"#,
            tr(lang, "Community"),
            tr(lang, "Members"),
            tr(lang, "Report"),
        );
        if g.search == Search::Global {
            let rows: String = g
                .points
                .iter()
                .map(|(score, point)| format!(r#"<tr><td class="num">{score}</td><td>{}</td></tr>"#, esc(point)))
                .collect();
            out += &format!(
                r#"<div class="scroll"><table><tr><th>{}</th><th>{}</th></tr>{rows}</table></div>"#,
                tr(lang, "Score"),
                tr(lang, "Point"),
            );
        }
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
pub(super) fn check_table(lang: Lang, checks: &[GroundCheck]) -> String {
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
pub(super) fn grounding(lang: Lang, turn: &Turn) -> String {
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
        r#"<div class="a">{}</div><p class="muted">{} · {}</p>{}{}{}"#,
        esc(&turn.answer),
        trf(lang, "Time: {total}", &[("total", &seconds(turn.trace.total_ms))]),
        esc(&answer_source(lang, turn)),
        grounding(lang, turn),
        times(lang, turn),
        trace(lang, turn)
    )
}

/// A `<select>` with the methods. Each option has its help as a tooltip and in `data-help`.
/// The line `help_id` under the list shows the help of the chosen method.
pub fn mode_select(lang: Lang, id: &str, name: &str, selected: Mode) -> String {
    let options: String = Mode::all()
        .iter()
        .map(|m| {
            let sel = if *m == selected { " selected" } else { "" };
            let help = esc(&tr_dynamic(lang, m.help()));
            format!(
                r#"<option value="{}"{sel} title="{help}" data-help="{help}">{}</option>"#,
                m.key(),
                esc(&tr_dynamic(lang, m.label()))
            )
        })
        .collect();
    format!(r#"<select id="{id}" name="{name}">{options}</select>"#)
}

/// The script that shows the help of the chosen option of a list in a line under it.
const HELP_SCRIPT: &str = r#"
function autoModel(modeId, modelId, helpId) {
  var mode = document.getElementById(modeId), model = document.getElementById(modelId);
  if (!mode || !model) { return; }
  var help = helpId ? document.getElementById(helpId) : null;
  var update = function () {
    var auto = mode.value === 'auto';
    model.disabled = auto;
    model.title = auto ? model.dataset.auto : '';
    if (help) {
      var o = model.options[model.selectedIndex];
      help.textContent = auto ? model.dataset.auto : (o ? (o.dataset.help || '') : '');
    }
  };
  mode.addEventListener('change', update);
  model.addEventListener('change', update);
  update();
}
function bindHelp(selectId, helpId) {
  var s = document.getElementById(selectId), h = document.getElementById(helpId);
  if (!s || !h) { return; }
  var show = function () { var o = s.options[s.selectedIndex]; h.textContent = o ? (o.dataset.help || '') : ''; };
  s.addEventListener('change', show);
  show();
}
"#;

/// The method and the LLM of an answer, on one line. With the router, also the choice of the router.
fn answer_source(lang: Lang, turn: &Turn) -> String {
    let method = tr_dynamic(lang, turn.trace.mode.label());
    let method = match &turn.trace.route {
        Some(_) => format!("{} → {method}", tr_dynamic(lang, Mode::Auto.label())),
        None => method,
    };
    trf(
        lang,
        "Method: {method} · LLM: {llm}",
        &[("method", &method), ("llm", &turn.trace.llm)],
    )
}

/// The decision of the router, for "How I found this".
fn route_text(lang: Lang, route: &Route) -> String {
    let why = match &route.chooser {
        Chooser::Rules(intent) => trf(
            lang,
            "The code understood the question ({intent}). No LLM call was necessary to choose.",
            &[("intent", intent)],
        ),
        Chooser::Llm(category) => trf(
            lang,
            "The fast LLM sorted the question as {category}.",
            &[("category", &tr_dynamic(lang, category.label()))],
        ),
        Chooser::Fallback(reply) => trf(
            lang,
            "The fast LLM gave no category (it wrote: {reply}). The router used the safe choice.",
            &[("reply", reply)],
        ),
    };
    let choice = trf(
        lang,
        "The router chose the method {method} with the {tier} ({llm}).",
        &[
            ("method", &tr_dynamic(lang, route.mode.label())),
            ("tier", &tr_dynamic(lang, route.tier.label())),
            ("llm", &route.llm),
        ],
    );
    format!(
        r#"<p><b>{}</b> {} {}</p>"#,
        tr(lang, "Router:"),
        esc(&why),
        esc(&choice)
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
    /// The role of the model in the router: "fast", "strong", or both.
    pub router: Option<&'static str>,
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
        if let Some(role) = m.router.filter(|_| models.len() > 1) {
            label += &format!(" · {}", tr_dynamic(lang, role));
        }
        let (disabled, help) = match &m.error {
            Some(e) => {
                label += &format!(" ({})", tr(lang, "not available"));
                (" disabled", tr_dynamic(lang, e))
            }
            None if m.cloud => (
                "",
                tr(lang, "Cloud API: the questions and the class facts go to the Internet.").to_string(),
            ),
            None => (
                "",
                tr(lang, "Local model: the class data stays on this computer.").to_string(),
            ),
        };
        let help = esc(&help);
        let title = format!(r#" title="{help}" data-help="{help}""#);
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
    let auto = esc(tr(
        lang,
        "In the automatic method, the router chooses the LLM for each question.",
    ));
    format!(r#"<select id="{id}" name="{name}" data-auto="{auto}">{options}</select>"#)
}

/// The models with an error, as a short note for the page.
pub(super) fn model_errors(lang: Lang, models: &[ModelOption]) -> String {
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
pub(super) const COMPARE_EXAMPLES: [(&str, &str); 3] = [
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
    let panel = |side: &str, mode: Mode| {
        format!(
            r#"<div class="card"><h2>{side}</h2>
<textarea id="q{side}" rows="3" placeholder="{placeholder}"></textarea>
{model}<p><label>{method} {modes}</label>
<label><input type="checkbox" id="g{side}"> {ground}</label></p>
<p class="muted help" id="h{side}"></p>
<div id="out{side}" class="muted">{no_answer}</div></div>"#,
            modes = mode_select(lang, &format!("m{side}"), "mode", mode),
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
  b.dispatchEvent(new Event('change'));
}};
var sameM = document.getElementById('sameM');
if (sameM) {{
  sameM.onclick = function () {{
    document.getElementById('qB').value = document.getElementById('qA').value;
    document.getElementById('mB').value = document.getElementById('mA').value;
    document.getElementById('mB').dispatchEvent(new Event('change'));
    document.getElementById('gB').checked = document.getElementById('gA').checked;
    var a = document.getElementById('lA'), b = document.getElementById('lB'), n = b.options.length;
    for (var i = 1; i <= n; i++) {{
      var o = b.options[(a.selectedIndex + i) % n];
      if (!o.disabled && o.value !== a.value) {{ b.value = o.value; b.dispatchEvent(new Event('change')); break; }}
    }}
  }};
}}
['A', 'B'].forEach(function (side) {{
  var l = document.getElementById('l' + side);
  if (!l) {{ return; }}
  try {{ var m = localStorage.getItem('model' + side); var o = m && l.querySelector('option[value="' + CSS.escape(m) + '"]'); if (o && !o.disabled) {{ l.value = m; }} }} catch (e) {{}}
  l.addEventListener('change', function () {{ try {{ localStorage.setItem('model' + side, l.value); }} catch (e) {{}} }});
}});
{help_script}
['A', 'B'].forEach(function (side) {{ bindHelp('m' + side, 'h' + side); autoModel('m' + side, 'l' + side, null); }});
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
            help_script = HELP_SCRIPT,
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
