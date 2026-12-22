//! The grounding phase: check the facts of an answer in the Knowledge Graphs.
//!
//! The SPARQL, RAG and fast methods let the LLM write facts. The grounding
//! phase checks them after the answer:
//!
//! 1. The LLM lists the facts of the answer as JSON. It does not add facts.
//! 2. The code checks each fact, with no LLM:
//!    - facts about the class in the class graph (with the family rules),
//!    - facts about places in the graph (regions from Wikidata) and in Wikidata.
//! 3. If the code understands the question, it also runs the fixed query of
//!    the graph-first method. Then it finds the people that the answer forgot.
//! 4. Each check has an explanation: the declared facts, the family rules
//!    and the facts they used, the Wikidata facts, and the query.
//! 5. If a fact is wrong or people are missing, the LLM writes the answer
//!    again with the report. The code checks the new answer too.

use crate::error::Result;
use crate::graph::{PERSON, Person, Table, normalize};
use crate::i18n::{Lang, tr, trf};
use crate::llm::Message;
use crate::qa::graph_first::{Rel, detect_lang, membership_query, relation_by_key};
use crate::qa::{ANSWER_PROMPT, ChatEngine, Trace, Turn};
use crate::rules::{bind_var, rules_for};
use crate::sparql_log::{LoggedQuery, Target};
use crate::wikidata::{WD_ENTITY, is_qid, qid_from_iri};
use serde_json::Value;
use std::time::Instant;

/// A fact of an answer that the code can check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fact {
    /// A person was born in a place (a city, a region, a country or a continent).
    Born { person: String, place: String },
    /// A place is in a larger place.
    Located { place: String, region: String },
    /// `relative` is the `relation` of `person`, for example: Rosa is the grandmother of Ana.
    Relation {
        person: String,
        relation: Rel,
        relative: String,
    },
    /// A person is a student of the class.
    Student { person: String },
    /// A number of people (or of students) were born in a place.
    Count {
        place: String,
        number: usize,
        students_only: bool,
    },
    /// A city is the capital of a country.
    Capital { country: String, city: String },
    /// Any other fact about a thing in Wikidata: the `property` of `subject` is `value`.
    /// The code finds the identifiers with the Wikidata search. The LLM does not write SPARQL.
    Wikidata {
        subject: String,
        property: String,
        value: String,
    },
}

impl Fact {
    /// The fact as a short sentence, in a language.
    pub fn text(&self, lang: Lang) -> String {
        match self {
            Fact::Born { person, place } => trf(
                lang,
                "{person} was born in {place}",
                &[("person", person), ("place", place)],
            ),
            Fact::Located { place, region } => {
                trf(lang, "{place} is in {region}", &[("place", place), ("region", region)])
            }
            Fact::Relation {
                person,
                relation,
                relative,
            } => trf(
                lang,
                "{relative} is the {relation} of {person}",
                &[
                    ("relative", relative),
                    ("relation", relation.singular(lang)),
                    ("person", person),
                ],
            ),
            Fact::Student { person } => trf(lang, "{person} is a student", &[("person", person)]),
            Fact::Count {
                place,
                number,
                students_only,
            } => {
                let values = [("n", number.to_string()), ("place", place.clone())];
                let values: Vec<(&str, &str)> = values.iter().map(|(k, v)| (*k, v.as_str())).collect();
                if *students_only {
                    trf(lang, "{n} students were born in {place}", &values)
                } else {
                    trf(lang, "{n} people were born in {place}", &values)
                }
            }
            Fact::Capital { country, city } => trf(
                lang,
                "{city} is the capital of {country}",
                &[("city", city), ("country", country)],
            ),
            Fact::Wikidata {
                subject,
                property,
                value,
            } => trf(
                lang,
                "The {property} of {subject} is {value}",
                &[("property", property), ("subject", subject), ("value", value)],
            ),
        }
    }

    /// The fact in English, for the report to the LLM.
    fn english(&self) -> String {
        self.text(Lang::En)
    }
}

/// The result of a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The graph or Wikidata confirms the fact.
    Verified,
    /// The graph or Wikidata shows that the fact is false.
    Wrong,
    /// The graph and Wikidata have no data for the fact.
    Unknown,
    /// The answer forgot a person that the graph gives.
    Missing,
}

impl Verdict {
    pub fn label_in(self, lang: Lang) -> &'static str {
        match self {
            Verdict::Verified => tr(lang, "VERIFIED"),
            Verdict::Wrong => tr(lang, "WRONG"),
            Verdict::Unknown => tr(lang, "CANNOT CHECK"),
            Verdict::Missing => tr(lang, "MISSING"),
        }
    }

    /// The CSS class on the page.
    pub fn class(self) -> &'static str {
        match self {
            Verdict::Verified => "v-ok",
            Verdict::Wrong | Verdict::Missing => "v-wrong",
            Verdict::Unknown => "v-unknown",
        }
    }
}

/// Where a step of an explanation comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A fact that the class added to the graph.
    Class,
    /// A fact that a family rule inferred.
    Rule,
    /// A fact from Wikidata (now, or stored in the graph as `kg:locatedIn`).
    Wikidata,
    /// The result of a query on the class graph.
    Graph,
}

impl Source {
    pub fn label_in(self, lang: Lang) -> &'static str {
        match self {
            Source::Class => tr(lang, "declared by the class"),
            Source::Rule => tr(lang, "inferred by a family rule"),
            Source::Wikidata => "Wikidata",
            Source::Graph => tr(lang, "class graph"),
        }
    }
}

/// One step of an explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub text: String,
    pub source: Source,
    /// The level in the explanation of a rule. 0 is the top.
    pub depth: usize,
}

fn step(text: impl Into<String>, source: Source) -> Step {
    Step {
        text: text.into(),
        source,
        depth: 0,
    }
}

/// A fact, its verdict and the explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroundCheck {
    /// The fact as text, in the language of the question.
    pub fact: String,
    /// The fact in English, for the report to the LLM.
    pub fact_en: String,
    pub verdict: Verdict,
    pub steps: Vec<Step>,
    /// The main query of the check. The page links it to the SPARQL page.
    pub query: Option<(Target, String)>,
}

/// A short count of the checks, for example "5 facts: 4 verified, 1 wrong, 0 cannot check, 1 missing".
pub fn summary(checks: &[GroundCheck], lang: Lang) -> String {
    let count = |v: Verdict| checks.iter().filter(|c| c.verdict == v).count().to_string();
    let facts = checks
        .iter()
        .filter(|c| c.verdict != Verdict::Missing)
        .count()
        .to_string();
    trf(
        lang,
        "{facts} facts: {ok} verified, {wrong} wrong, {unknown} cannot check. Missing people: {missing}.",
        &[
            ("facts", &facts),
            ("ok", &count(Verdict::Verified)),
            ("wrong", &count(Verdict::Wrong)),
            ("unknown", &count(Verdict::Unknown)),
            ("missing", &count(Verdict::Missing)),
        ],
    )
}

/// The instructions for the LLM when it lists the facts of an answer.
pub const FACTS_PROMPT: &str = r#"You read an answer about a class of students and their families.
List the facts of the answer as JSON. Do not add facts that are not in the answer. Do not correct the answer.

The types of facts:
{"type": "born", "person": "Ana", "place": "Seville"}                  Ana was born in Seville.
{"type": "located", "place": "Seville", "region": "Andalusia"}        Seville is in Andalusia.
{"type": "relation", "person": "Ana", "relation": "grandmother", "relative": "Rosa"}   Rosa is the grandmother of Ana.
{"type": "student", "person": "Luis"}                                 Luis is a student.
{"type": "count", "place": "Spain", "number": 3, "students_only": false}   3 people were born in Spain.
{"type": "capital", "country": "Peru", "city": "Lima"}                Lima is the capital of Peru.
{"type": "wikidata", "subject": "Seville", "property": "population", "value": "690000"}   Other facts about places,
                                                                      countries or other things: the property in simple words.

"relation" is one of: father, mother, parent, brother, sister, sibling, son, daughter, child,
grandfather, grandmother, grandparent, uncle, aunt, uncle_or_aunt, cousin, ancestor, descendant.
Use first names as the answer writes them.

Write only one JSON object: {"facts": [ ... ]}. If the answer has no such facts, write {"facts": []}."#;

/// Read the facts that the LLM listed. Facts with missing fields are ignored.
pub fn parse_facts(text: &str) -> Vec<Fact> {
    let (Some(start), Some(end)) = (text.find(['{', '[']), text.rfind(['}', ']'])) else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<Value>(&text[start..=end]) else {
        return Vec::new();
    };
    let list = json["facts"]
        .as_array()
        .or_else(|| json.as_array())
        .cloned()
        .unwrap_or_default();
    let mut facts = Vec::new();
    for item in list {
        let field = |name: &str| {
            item[name]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
        };
        let fact = match item["type"].as_str().unwrap_or_default() {
            "born" => field("person")
                .zip(field("place"))
                .map(|(person, place)| Fact::Born { person, place }),
            "located" => field("place")
                .zip(field("region"))
                .map(|(place, region)| Fact::Located { place, region }),
            "relation" => (|| {
                Some(Fact::Relation {
                    person: field("person")?,
                    relation: relation_by_key(&field("relation")?)?,
                    relative: field("relative")?,
                })
            })(),
            "student" => field("person").map(|person| Fact::Student { person }),
            "count" => (|| {
                let number = item["number"]
                    .as_u64()
                    .or_else(|| item["number"].as_str().and_then(|n| n.trim().parse().ok()))?;
                Some(Fact::Count {
                    place: field("place")?,
                    number: number as usize,
                    students_only: item["students_only"].as_bool().unwrap_or(false),
                })
            })(),
            "capital" => field("country")
                .zip(field("city"))
                .map(|(country, city)| Fact::Capital { country, city }),
            "wikidata" => (|| {
                // A number can come as a JSON number.
                let value = field("value").or_else(|| item["value"].as_number().map(|n| n.to_string()))?;
                Some(Fact::Wikidata {
                    subject: field("subject")?,
                    property: field("property")?,
                    value,
                })
            })(),
            _ => None,
        };
        if let Some(fact) = fact
            && !facts.contains(&fact)
        {
            facts.push(fact);
        }
    }
    facts
}

/// `true` if the text has the name as a whole word. We ignore case and accents.
pub fn mentions(text: &str, name: &str) -> bool {
    let text = format!(" {} ", normalize(text));
    let name = normalize(name);
    !name.is_empty() && text.contains(&format!(" {name} "))
}

/// A place that a fact names. It is in the graph, or only in Wikidata.
pub(crate) struct Resolved {
    /// The IRIs of the places in the graph with this name. Empty if the place is only in Wikidata.
    pub(crate) iris: Vec<String>,
    /// The Wikidata identifier, if we know it.
    pub(crate) qid: Option<String>,
    pub(crate) label: String,
}

impl Resolved {
    pub(crate) fn shown(&self) -> String {
        match &self.qid {
            Some(q) => format!("{} (wd:{q})", self.label),
            None => self.label.clone(),
        }
    }
}

/// The IRI of a value in a table, for a new query: `person:p1` and `wd:Q1` become full IRIs.
fn iri_of(cell: &str) -> Option<String> {
    if let Some(id) = cell.strip_prefix("person:") {
        return Some(format!("<{PERSON}{id}>"));
    }
    if let Some(q) = cell.strip_prefix("wd:") {
        return Some(format!("<{WD_ENTITY}{q}>"));
    }
    if cell.starts_with("http") {
        return Some(format!("<{cell}>"));
    }
    None
}

impl ChatEngine {
    /// Check the facts of a turn and correct the answer if necessary.
    /// See the module documentation.
    pub(crate) async fn ground(&self, turn: &mut Turn) -> Result<()> {
        let started = Instant::now();
        let lang = detect_lang(&turn.question);
        let question = turn.question.clone();
        let answer = turn.answer.clone();
        let checks = self.ground_answer(&question, &answer, lang, &mut turn.trace).await?;
        let must_fix = checks
            .iter()
            .any(|c| matches!(c.verdict, Verdict::Wrong | Verdict::Missing));
        turn.trace.checks = checks;
        if must_fix {
            let report: Vec<String> = turn
                .trace
                .checks
                .iter()
                .filter(|c| c.verdict != Verdict::Verified)
                .map(|c| {
                    let why: Vec<&str> = c.steps.iter().map(|s| s.text.as_str()).collect();
                    format!("- {}: {}. {}", c.verdict.label_in(Lang::En), c.fact_en, why.join(" "))
                })
                .collect();
            let messages = vec![
                Message::system(ANSWER_PROMPT),
                Message::user(format!(
                    "QUESTION: {}\n\nYOUR ANSWER:\n{}\n\nCHECK REPORT (from the class graph and Wikidata):\n{}\n\nWrite the answer again, in the language of the QUESTION. Remove the WRONG facts and use the facts of the report. Add the MISSING people. Do not write about the check.",
                    turn.question,
                    turn.answer,
                    report.join("\n")
                )),
            ];
            let step = Instant::now();
            let fixed = self.llm.chat(&messages).await?;
            turn.trace.time("LLM corrects the answer", step, fixed.usage.summary());
            let new_answer = fixed.text.trim().to_string();
            let new_checks = self
                .ground_answer(&question, &new_answer, lang, &mut turn.trace)
                .await?;
            turn.trace.first_checks = std::mem::replace(&mut turn.trace.checks, new_checks);
            turn.trace.first_answer = Some(std::mem::replace(&mut turn.answer, new_answer));
            turn.trace.corrected = true;
            if turn
                .trace
                .checks
                .iter()
                .any(|c| matches!(c.verdict, Verdict::Wrong | Verdict::Missing))
            {
                turn.answer += &format!(
                    "\n\n⚠ {}",
                    tr(
                        lang,
                        "Some facts in this answer are still wrong or incomplete. See the checks."
                    )
                );
            }
        }
        turn.trace.grounded = true;
        turn.trace.total_ms += started.elapsed().as_millis() as u64;
        Ok(())
    }

    /// List the facts of an answer and check them. Add the missing people.
    async fn ground_answer(
        &self,
        question: &str,
        answer: &str,
        lang: Lang,
        trace: &mut Trace,
    ) -> Result<Vec<GroundCheck>> {
        let step = Instant::now();
        let reply = self
            .llm
            .chat(&[
                Message::system(FACTS_PROMPT),
                Message::user(format!("ANSWER:\n{answer}")),
            ])
            .await?;
        let facts = parse_facts(&reply.text);
        trace.time(
            "LLM lists the facts of the answer",
            step,
            format!("{} facts. {}", facts.len(), reply.usage.summary()),
        );

        let step = Instant::now();
        let mut checks = Vec::new();
        for fact in &facts {
            checks.push(self.check_fact(fact, lang).await);
        }
        trace.time(
            "Code checks the facts in the graph and in Wikidata",
            step,
            format!("{} facts", checks.len()),
        );

        let step = Instant::now();
        if let Some((names, sparql)) = self.expected_names(question).await? {
            let missing: Vec<&String> = names.iter().filter(|n| !mentions(answer, n)).collect();
            for name in &missing {
                checks.push(GroundCheck {
                    fact: trf(lang, "{name} is not in the answer", &[("name", name)]),
                    fact_en: format!("{name} is not in the answer"),
                    verdict: Verdict::Missing,
                    steps: vec![step_text(
                        trf(
                            lang,
                            "The fixed query of the graph-first method gives: {names}.",
                            &[("names", &names.join(", "))],
                        ),
                        Source::Graph,
                    )],
                    query: Some((Target::Graph, sparql.clone())),
                });
            }
            trace.time(
                "Graph finds the people that the answer forgot",
                step,
                format!("{} expected, {} missing", names.len(), missing.len()),
            );
        }
        Ok(checks)
    }

    /// Check one fact.
    pub async fn check_fact(&self, fact: &Fact, lang: Lang) -> GroundCheck {
        let (verdict, steps, query) = match fact {
            Fact::Born { person, place } => self.check_born(person, place, lang).await,
            Fact::Located { place, region } => self.check_located(place, region, lang).await,
            Fact::Relation {
                person,
                relation,
                relative,
            } => self.check_relation(person, *relation, relative, lang),
            Fact::Student { person } => self.check_student(person, lang),
            Fact::Count {
                place,
                number,
                students_only,
            } => self.check_count(place, *number, *students_only, lang).await,
            Fact::Capital { country, city } => self.check_capital(country, city, lang).await,
            Fact::Wikidata {
                subject,
                property,
                value,
            } => self.check_wikidata(subject, property, value, lang).await,
        };
        GroundCheck {
            fact: fact.text(lang),
            fact_en: fact.english(),
            verdict,
            steps,
            query,
        }
    }

    /// Run a query on Wikidata and put it in the log.
    pub(crate) async fn wikidata(&self, source: &'static str, query: &str) -> Result<Table> {
        let started = Instant::now();
        let result = self.places.sparql(query).await;
        self.graph.query_log().record(LoggedQuery {
            source,
            target: Target::Wikidata,
            query: query.to_string(),
            ms: started.elapsed().as_millis() as u64,
            outcome: result.as_ref().map(|t| t.rows.len()).map_err(|e| e.0.clone()),
        });
        result
    }

    /// Find a place by its name: first in the graph, then in Wikidata.
    pub(crate) async fn resolve(&self, name: &str, lang: Lang) -> Option<Resolved> {
        let local = self.graph.places_named(name);
        if let Some(first) = local.first() {
            return Some(Resolved {
                iris: local.iter().map(|p| p.iri.clone()).collect(),
                qid: first.qid().map(String::from),
                label: first.label_in(lang).to_string(),
            });
        }
        let found = self.places.search_in(name, lang).await.ok()?;
        let best = found.into_iter().find(|c| is_qid(&c.qid))?;
        Some(Resolved {
            iris: Vec::new(),
            qid: Some(best.qid),
            label: best.label,
        })
    }

    /// The regions of a place in the graph, as one step.
    fn place_regions(&self, iri: &str, label: &str, lang: Lang) -> Option<Step> {
        let regions: Vec<String> = self
            .graph
            .place_ancestors(iri)
            .iter()
            .map(|p| p.label_in(lang).to_string())
            .collect();
        (!regions.is_empty()).then(|| {
            step_text(
                trf(
                    lang,
                    "{place} is in: {regions} (kg:locatedIn, from Wikidata).",
                    &[("place", label), ("regions", &regions.join(", "))],
                ),
                Source::Wikidata,
            )
        })
    }

    /// Ask Wikidata if a place is in a region. `None` if Wikidata does not answer.
    async fn wikidata_inside(&self, place_qid: &str, region_qid: &str, source: &'static str) -> (Option<bool>, String) {
        let query = membership_query(&[place_qid.to_string()], region_qid);
        let inside = self.wikidata(source, &query).await.ok().map(|t| !t.rows.is_empty());
        (inside, query)
    }

    async fn check_born(&self, person: &str, place: &str, lang: Lang) -> Checked {
        let persons = self.graph.persons_named(person);
        if persons.is_empty() {
            return no_person(person, lang);
        }
        let Some(target) = self.resolve(place, lang).await else {
            return no_place(place, lang);
        };
        let mut first: Option<Checked> = None;
        for p in &persons {
            let result = self.check_born_one(p, &target, lang).await;
            if result.0 == Verdict::Verified {
                return result;
            }
            first.get_or_insert(result);
        }
        first.unwrap_or_else(|| no_person(person, lang))
    }

    async fn check_born_one(&self, person: &Person, target: &Resolved, lang: Lang) -> Checked {
        let name = person.display_name();
        let Some(birth) = &person.birth_place else {
            let text = trf(lang, "The graph has no birth place for {name}.", &[("name", &name)]);
            return (Verdict::Unknown, vec![step_text(text, Source::Graph)], None);
        };
        let birth_label = birth.label_in(lang).to_string();
        let mut steps = vec![step_text(
            trf(
                lang,
                "{name} was born in {place} (kg:bornIn).",
                &[
                    ("name", &name),
                    ("place", &format!("{birth_label} ({})", short(&birth.iri))),
                ],
            ),
            Source::Class,
        )];
        steps.extend(self.place_regions(&birth.iri, &birth_label, lang));
        // 1. The class graph, with the regions from Wikidata.
        let mut query = None;
        if !target.iris.is_empty() {
            let values: Vec<String> = target.iris.iter().map(|i| format!("<{i}>")).collect();
            let sparql = format!(
                "ASK {{\n  VALUES ?target {{ {} }}\n  person:{} kg:bornIn ?place .\n  ?place (kg:locatedIn|kg:country)* ?target .\n}}",
                values.join(" "),
                person.id
            );
            let yes = ask(&self.graph.query_logged("Grounding: a birth place", &sparql));
            query = Some((Target::Graph, sparql));
            if yes {
                return (Verdict::Verified, steps, query);
            }
        }
        // 2. Wikidata, for regions that the graph does not have.
        if let (Some(b), Some(t)) = (birth.qid(), &target.qid) {
            let (inside, sparql) = self.wikidata_inside(b, t, "Grounding: a birth place in Wikidata").await;
            match inside {
                Some(true) => {
                    steps.push(step_text(
                        trf(
                            lang,
                            "Wikidata: {place} is in {region}.",
                            &[
                                ("place", &format!("{birth_label} (wd:{b})")),
                                ("region", &target.shown()),
                            ],
                        ),
                        Source::Wikidata,
                    ));
                    return (Verdict::Verified, steps, Some((Target::Wikidata, sparql)));
                }
                Some(false) => query = Some((Target::Wikidata, sparql)),
                None => {}
            }
        }
        steps.push(step_text(
            trf(
                lang,
                "{place} is not {region}, and it is not in {region}.",
                &[("place", &birth_label), ("region", &target.label)],
            ),
            Source::Graph,
        ));
        (Verdict::Wrong, steps, query)
    }

    async fn check_located(&self, place: &str, region: &str, lang: Lang) -> Checked {
        let (Some(p), Some(r)) = (self.resolve(place, lang).await, self.resolve(region, lang).await) else {
            return no_place(&format!("{place} / {region}"), lang);
        };
        let mut steps = Vec::new();
        let mut query = None;
        if !p.iris.is_empty() && !r.iris.is_empty() {
            let sparql = format!(
                "ASK {{\n  VALUES ?place {{ {} }}\n  VALUES ?region {{ {} }}\n  ?place (kg:locatedIn|kg:country)+ ?region .\n}}",
                p.iris.iter().map(|i| format!("<{i}>")).collect::<Vec<_>>().join(" "),
                r.iris.iter().map(|i| format!("<{i}>")).collect::<Vec<_>>().join(" ")
            );
            let yes = ask(&self.graph.query_logged("Grounding: a place in a region", &sparql));
            steps.extend(self.place_regions(&p.iris[0], &p.label, lang));
            query = Some((Target::Graph, sparql));
            if yes {
                return (Verdict::Verified, steps, query);
            }
        }
        if let (Some(pq), Some(rq)) = (&p.qid, &r.qid) {
            let (inside, sparql) = self
                .wikidata_inside(pq, rq, "Grounding: a place in a region in Wikidata")
                .await;
            if let Some(inside) = inside {
                let text = if inside {
                    "Wikidata: {place} is in {region}."
                } else {
                    "Wikidata: {place} is not in {region}."
                };
                steps.push(step_text(
                    trf(lang, text, &[("place", &p.shown()), ("region", &r.shown())]),
                    Source::Wikidata,
                ));
                let verdict = if inside { Verdict::Verified } else { Verdict::Wrong };
                return (verdict, steps, Some((Target::Wikidata, sparql)));
            }
        }
        if query.is_some() {
            return (Verdict::Wrong, steps, query);
        }
        (Verdict::Unknown, steps, query)
    }

    fn check_relation(&self, person: &str, rel: Rel, relative: &str, lang: Lang) -> Checked {
        let persons = self.graph.persons_named(person);
        if persons.is_empty() {
            return no_person(person, lang);
        }
        let ids: Vec<String> = persons.iter().map(|p| format!("person:{}", p.id)).collect();
        let sparql = format!(
            "SELECT ?person ?relative ?name WHERE {{\n  VALUES ?person {{ {} }}\n  ?person kg:{} ?relative .\n  OPTIONAL {{ ?relative kg:name ?name }}\n}}",
            ids.join(" "),
            rel.property
        );
        let table = match self.graph.query_logged("Grounding: a family relation", &sparql) {
            Ok(t) => t,
            Err(e) => return (Verdict::Unknown, vec![step_text(e.0, Source::Graph)], None),
        };
        let query = Some((Target::Graph, sparql));
        if let Some(row) = table.rows.iter().find(|r| normalize(&r[2]) == normalize(relative)) {
            let (Some(s), Some(o)) = (iri_of(&row[0]), iri_of(&row[1])) else {
                return (Verdict::Verified, Vec::new(), query);
            };
            let steps = self.why(&s, rel.property, &o, 0, lang);
            return (Verdict::Verified, steps, query);
        }
        let who = persons[0].display_name();
        if table.rows.is_empty() {
            let text = trf(
                lang,
                "The graph has no {relation} of {name}.",
                &[("relation", rel.name(lang)), ("name", &who)],
            );
            return (Verdict::Unknown, vec![step_text(text, Source::Graph)], query);
        }
        let names: Vec<String> = table
            .rows
            .iter()
            .map(|r| {
                if r[2].is_empty() {
                    tr(lang, "(no name)").to_string()
                } else {
                    r[2].clone()
                }
            })
            .collect();
        let text = trf(
            lang,
            "The graph gives these {relation} of {name}: {names}.",
            &[
                ("relation", rel.name(lang)),
                ("name", &who),
                ("names", &names.join(", ")),
            ],
        );
        (Verdict::Wrong, vec![step_text(text, Source::Graph)], query)
    }

    /// Explain why the graph has a triple: the class declared it, or a family rule inferred it.
    /// For an inferred triple, the explanation shows the rule and the facts that the rule used.
    fn why(&self, s: &str, property: &str, o: &str, depth: usize, lang: Lang) -> Vec<Step> {
        self.why_path(s, property, o, depth, lang, &[])
    }

    /// `path` has the properties that the explanation already explains.
    /// We do not use a rule with one of them in its body: this stops circles,
    /// for example hasGrandparent from hasGrandmother, and hasGrandmother from hasGrandparent.
    fn why_path(&self, s: &str, property: &str, o: &str, depth: usize, lang: Lang, path: &[&str]) -> Vec<Step> {
        let mut path = path.to_vec();
        path.push(property);
        let path = path.as_slice();
        let label = |iri: &str| self.label(iri);
        let triple = format!("{} kg:{property} {}", label(s), label(o));
        let declared = ask(&self
            .graph
            .query_with(&format!("ASK {{ {s} kg:{property} {o} }}"), false));
        if declared {
            return vec![Step {
                text: triple,
                source: Source::Class,
                depth,
            }];
        }
        if depth >= 4 {
            return vec![Step {
                text: triple,
                source: Source::Rule,
                depth,
            }];
        }
        // First the rules that define the property (a chain, or a test on a value).
        // The rules with one pattern (a sub-property, an inverse) come last.
        let mut rules = rules_for(property);
        rules.sort_by_key(|r| !r.body.contains(" . "));
        for rule in rules {
            let uses_path = path.iter().any(|p| {
                rule.body
                    .split(" . ")
                    .any(|pattern| pattern.split_whitespace().nth(1) == Some(&format!("kg:{p}")))
            });
            if uses_path {
                continue;
            }
            let body = bind_var(&bind_var(&rule.body, &rule.subject, s), &rule.object, o);
            let Ok(table) = self.graph.query(&format!("SELECT * WHERE {{ {body} }} LIMIT 1")) else {
                continue;
            };
            let Some(row) = table.rows.first() else { continue };
            let mut steps = vec![Step {
                text: format!("{triple}. {}", trf(lang, "Rule: {rule}", &[("rule", &rule.text)])),
                source: Source::Rule,
                depth,
            }];
            // Each pattern of the body, with the values that the query found.
            for pattern in body.split(" . ") {
                let mut bound = pattern.trim().to_string();
                for (var, value) in table.columns.iter().zip(row) {
                    let value = iri_of(value).unwrap_or_else(|| format!("\"{value}\""));
                    bound = bind_var(&bound, &format!("?{var}"), &value);
                }
                let parts: Vec<&str> = bound.split_whitespace().collect();
                if parts.len() < 3 {
                    continue;
                }
                let (ps, pp, po) = (parts[0], parts[1], parts[2..].join(" "));
                let prop = pp.strip_prefix("kg:").unwrap_or(pp);
                if po.starts_with('<') {
                    steps.extend(self.why_path(ps, prop, &po, depth + 1, lang, path));
                } else {
                    steps.push(Step {
                        text: format!("{} {pp} {po}", label(ps)),
                        source: Source::Class,
                        depth: depth + 1,
                    });
                }
            }
            return steps;
        }
        vec![Step {
            text: triple,
            source: Source::Rule,
            depth,
        }]
    }

    /// A short label for a person IRI, for example `Ana (person:p1)`.
    fn label(&self, iri: &str) -> String {
        let iri = iri.trim_matches(['<', '>']);
        match iri.strip_prefix(PERSON) {
            Some(id) => match self.graph.person(id) {
                Some(p) => format!("{} (person:{id})", p.display_name()),
                None => format!("person:{id}"),
            },
            None => short(iri),
        }
    }

    fn check_student(&self, person: &str, lang: Lang) -> Checked {
        let persons = self.graph.persons_named(person);
        if persons.is_empty() {
            return no_person(person, lang);
        }
        if let Some(p) = persons.iter().find(|p| p.is_student) {
            let text = trf(
                lang,
                "{name} (person:{id}) has the type kg:Student.",
                &[("name", &p.display_name()), ("id", &p.id)],
            );
            return (Verdict::Verified, vec![step_text(text, Source::Class)], None);
        }
        let text = trf(
            lang,
            "{name} is in the graph, but not as a student.",
            &[("name", &persons[0].display_name())],
        );
        (Verdict::Wrong, vec![step_text(text, Source::Graph)], None)
    }

    async fn check_count(&self, place: &str, number: usize, students_only: bool, lang: Lang) -> Checked {
        let mut scratch = Trace::default();
        let Ok(Some(found)) = self.find_place(place, lang, &mut scratch).await else {
            return no_place(place, lang);
        };
        let only = if students_only {
            "\n  ?person a kg:Student ."
        } else {
            ""
        };
        let sparql = format!(
            "SELECT (COUNT(DISTINCT ?person) AS ?n) WHERE {{\n  {}{only}\n  ?person kg:bornIn ?place .\n}}",
            found.pattern
        );
        let n: usize = self
            .graph
            .query_logged("Grounding: a number of people", &sparql)
            .ok()
            .and_then(|t| t.rows.first().and_then(|r| r.first()).and_then(|c| c.parse().ok()))
            .unwrap_or(0);
        let text = if students_only {
            "The graph has {n} students born in {place}."
        } else {
            "The graph has {n} people born in {place}."
        };
        let steps = vec![step_text(
            trf(lang, text, &[("n", &n.to_string()), ("place", &found.name)]),
            Source::Graph,
        )];
        let verdict = if n == number { Verdict::Verified } else { Verdict::Wrong };
        (verdict, steps, Some((Target::Graph, sparql)))
    }

    async fn check_capital(&self, country: &str, city: &str, lang: Lang) -> Checked {
        let (Some(c), Some(t)) = (self.resolve(country, lang).await, self.resolve(city, lang).await) else {
            return no_place(&format!("{country} / {city}"), lang);
        };
        let (Some(cq), Some(tq)) = (&c.qid, &t.qid) else {
            return no_place(&format!("{country} / {city}"), lang);
        };
        let sparql = format!("SELECT ?capital WHERE {{ wd:{cq} wdt:P36 ?capital . }}");
        let Ok(table) = self.wikidata("Grounding: the capital of a country", &sparql).await else {
            return (Verdict::Unknown, Vec::new(), Some((Target::Wikidata, sparql)));
        };
        let capitals: Vec<String> = table
            .rows
            .iter()
            .flatten()
            .filter_map(|cell| {
                cell.strip_prefix("wd:")
                    .or_else(|| qid_from_iri(cell))
                    .map(String::from)
            })
            .collect();
        let query = Some((Target::Wikidata, sparql));
        if capitals.is_empty() {
            return (Verdict::Unknown, Vec::new(), query);
        }
        let list: Vec<String> = capitals.iter().map(|q| format!("wd:{q}")).collect();
        let text = trf(
            lang,
            "Wikidata: the capital (P36) of {country} is {capital}.",
            &[("country", &c.shown()), ("capital", &list.join(", "))],
        );
        let verdict = if capitals.contains(tq) {
            Verdict::Verified
        } else {
            Verdict::Wrong
        };
        (verdict, vec![step_text(text, Source::Wikidata)], query)
    }
}

impl ChatEngine {
    /// Check any fact with Wikidata. The code finds the subject and the property with the
    /// Wikidata search, and runs a fixed query. It compares the values with the value of the fact.
    async fn check_wikidata(&self, subject: &str, property: &str, value: &str, lang: Lang) -> Checked {
        let Some(s) = self.resolve(subject, lang).await else {
            return no_place(subject, lang);
        };
        let Some(sq) = s.qid.clone() else {
            return no_place(subject, lang);
        };
        let found = self.places.search_property(property, lang).await.unwrap_or_default();
        let Some(prop) = found.into_iter().find(|c| crate::wikidata::is_pid(&c.qid)) else {
            let text = trf(
                lang,
                "Wikidata has no property for the words '{property}'.",
                &[("property", property)],
            );
            return (Verdict::Unknown, vec![step_text(text, Source::Wikidata)], None);
        };
        let languages = match lang {
            Lang::En => "en,es",
            Lang::Es => "es,en",
        };
        let sparql = format!(
            "SELECT ?value ?valueLabel WHERE {{ wd:{sq} wdt:{pid} ?value . SERVICE wikibase:label {{ bd:serviceParam wikibase:language \"{languages}\". }} }} LIMIT 20",
            pid = prop.qid
        );
        let query = Some((Target::Wikidata, sparql.clone()));
        let Ok(table) = self.wikidata("Grounding: a fact in Wikidata", &sparql).await else {
            return (Verdict::Unknown, Vec::new(), query);
        };
        let shown_property = format!("{} (wdt:{})", prop.label, prop.qid);
        let values: Vec<(String, String)> = table
            .rows
            .iter()
            .map(|row| {
                let cell = row.first().cloned().unwrap_or_default();
                let label = row
                    .get(1)
                    .filter(|l| !l.is_empty())
                    .cloned()
                    .unwrap_or_else(|| cell.clone());
                (cell, label)
            })
            .collect();
        if values.is_empty() {
            let text = trf(
                lang,
                "Wikidata has no {property} for {subject}.",
                &[("property", &shown_property), ("subject", &s.shown())],
            );
            return (Verdict::Unknown, vec![step_text(text, Source::Wikidata)], query);
        }
        let mut matched = values.iter().any(|(_, label)| same_value(label, value));
        if !matched && values.iter().any(|(cell, _)| cell.starts_with("wd:")) {
            // The value can have another name. We compare the identifiers.
            if let Some(v) = self.resolve(value, lang).await.and_then(|v| v.qid) {
                matched = values
                    .iter()
                    .any(|(cell, _)| cell.strip_prefix("wd:") == Some(v.as_str()));
            }
        }
        let list: Vec<String> = values
            .iter()
            .map(|(cell, label)| {
                if cell.starts_with("wd:") && label != cell {
                    format!("{label} ({cell})")
                } else {
                    label.clone()
                }
            })
            .collect();
        let text = trf(
            lang,
            "Wikidata: the {property} of {subject} is {values}.",
            &[
                ("property", &shown_property),
                ("subject", &s.shown()),
                ("values", &list.join(", ")),
            ],
        );
        let verdict = if matched { Verdict::Verified } else { Verdict::Wrong };
        (verdict, vec![step_text(text, Source::Wikidata)], query)
    }
}

/// `true` if two values are the same: the same text (case and accents ignored),
/// or two numbers with a difference of 2 % or less. Populations change a little.
fn same_value(wikidata: &str, fact: &str) -> bool {
    if crate::graph::normalize(wikidata) == crate::graph::normalize(fact) {
        return true;
    }
    let number = |t: &str| -> Option<f64> {
        let digits: String = t.chars().filter(|c| c.is_ascii_digit() || *c == '.').collect();
        // "3,400,000" and "3.400.000" are the same number. A decimal point with 1 or 2 digits stays.
        let parts: Vec<&str> = digits.split('.').collect();
        let clean = if parts.len() > 1 && parts.iter().skip(1).all(|p| p.len() == 3) {
            parts.concat()
        } else {
            digits.clone()
        };
        clean.parse().ok()
    };
    match (number(wikidata), number(fact)) {
        (Some(a), Some(b)) if a > 0.0 => ((a - b) / a).abs() <= 0.02,
        _ => false,
    }
}

type Checked = (Verdict, Vec<Step>, Option<(Target, String)>);

fn step_text(text: String, source: Source) -> Step {
    step(text, source)
}

fn no_person(name: &str, lang: Lang) -> Checked {
    let text = trf(lang, "The graph has no person with the name {name}.", &[("name", name)]);
    (Verdict::Unknown, vec![step_text(text, Source::Graph)], None)
}

fn no_place(name: &str, lang: Lang) -> Checked {
    let text = trf(
        lang,
        "I do not find the place {place} in the graph or in Wikidata.",
        &[("place", name)],
    );
    (Verdict::Unknown, vec![step_text(text, Source::Graph)], None)
}

/// The value of an ASK query. An error counts as "no".
fn ask(result: &Result<Table>) -> bool {
    result
        .as_ref()
        .is_ok_and(|t| t.rows.first().and_then(|r| r.first()).is_some_and(|v| v == "true"))
}

/// A short form of an IRI: `wd:Q1` or the IRI.
fn short(iri: &str) -> String {
    crate::graph::shorten(iri)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeLlm, FakeWikidata, fake_hierarchy, lima, madrid, seville};
    use crate::graph::FamilyGraph;
    use crate::qa::Mode;
    use crate::relation::{Gender, Kind, Relation};
    use std::sync::Arc;

    /// Ana (student, Madrid). Her father Juan (Seville). Juan's mother Rosa (Seville).
    /// Luis (student, Lima). The regions from the fake Wikidata.
    fn engine(llm: Arc<FakeLlm>) -> ChatEngine {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let juan = g
            .add_relative(&ana, Relation::new(Kind::Parent, Gender::Male), Some("Juan"))
            .unwrap();
        g.set_birth_place(&juan, &seville()).unwrap();
        let rosa = g
            .add_relative(&juan, Relation::new(Kind::Parent, Gender::Female), Some("Rosa"))
            .unwrap();
        g.set_birth_place(&rosa, &seville()).unwrap();
        let luis = g.add_student("Luis").unwrap();
        g.set_birth_place(&luis, &lima()).unwrap();
        g.add_hierarchy(&fake_hierarchy()).unwrap();
        ChatEngine::new(g, llm, Arc::new(FakeWikidata::default()))
    }

    async fn check(fact: Fact) -> GroundCheck {
        engine(FakeLlm::new(&[])).check_fact(&fact, Lang::En).await
    }

    fn texts(c: &GroundCheck) -> Vec<String> {
        c.steps.iter().map(|s| s.text.clone()).collect()
    }

    #[test]
    fn we_read_the_facts_of_the_llm() {
        let text = r#"Here: {"facts": [
            {"type": "born", "person": "Ana", "place": "Madrid"},
            {"type": "relation", "person": "Ana", "relation": "grandmother", "relative": "Rosa"},
            {"type": "count", "place": "Spain", "number": "3"},
            {"type": "capital", "country": "Peru", "city": "Lima"},
            {"type": "born", "person": "Ana"},
            {"type": "relation", "person": "Ana", "relation": "friend", "relative": "Eva"},
            {"type": "born", "person": "Ana", "place": "Madrid"}
        ]}"#;
        let facts = parse_facts(text);
        assert_eq!(facts.len(), 4, "{facts:#?}");
        assert_eq!(
            facts[2],
            Fact::Count {
                place: "Spain".into(),
                number: 3,
                students_only: false
            }
        );
        assert!(parse_facts("no json").is_empty());
        assert_eq!(parse_facts(r#"[{"type": "student", "person": "Luis"}]"#).len(), 1);
    }

    #[test]
    fn a_name_is_found_as_a_whole_word() {
        assert!(mentions("Ana y Lola nacieron.", "lola"));
        assert!(mentions("Ángel nació.", "Angel"));
        assert!(!mentions("Anabel nació.", "Ana"));
    }

    #[tokio::test]
    async fn a_birth_in_a_region_is_verified_with_the_regions() {
        let c = check(Fact::Born {
            person: "Juan".into(),
            place: "Andalucía".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Verified);
        assert_eq!(
            texts(&c),
            [
                "Juan was born in Seville (wd:Q8717) (kg:bornIn).",
                "Seville is in: Andalusia, Spain, Europe (kg:locatedIn, from Wikidata)."
            ]
        );
        assert_eq!(c.steps[0].source, Source::Class);
        assert_eq!(c.steps[1].source, Source::Wikidata);
        assert!(c.query.unwrap().1.starts_with("ASK"));
    }

    #[tokio::test]
    async fn a_wrong_birth_place_tells_what_the_graph_says() {
        let c = check(Fact::Born {
            person: "Luis".into(),
            place: "Spain".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Wrong);
        assert!(texts(&c)[0].starts_with("Luis was born in Lima"));
        assert_eq!(texts(&c).last().unwrap(), "Lima is not Spain, and it is not in Spain.");
    }

    #[tokio::test]
    async fn an_unknown_person_cannot_be_checked() {
        let c = check(Fact::Born {
            person: "Zoe".into(),
            place: "Spain".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Unknown);
    }

    #[tokio::test]
    async fn an_inferred_relation_is_explained_with_the_rules() {
        let c = check(Fact::Relation {
            person: "Ana".into(),
            relation: relation_by_key("grandmother").unwrap(),
            relative: "Rosa".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Verified);
        let lines: Vec<(usize, Source, String)> = c.steps.iter().map(|s| (s.depth, s.source, s.text.clone())).collect();
        // hasGrandmother <- hasGrandparent + gender; hasGrandparent <- hasParent . hasParent.
        assert!(
            lines[0].2.starts_with(
                "Ana (person:p1) kg:hasGrandmother Rosa (person:p3). Rule: RULE { ?x kg:hasGrandmother ?g }"
            ),
            "{lines:#?}"
        );
        assert_eq!(lines[0].1, Source::Rule);
        assert!(lines[1].2.contains("kg:hasGrandparent"));
        assert_eq!((lines[1].0, lines[1].1), (1, Source::Rule));
        assert_eq!(
            lines[2],
            (2, Source::Class, "Ana (person:p1) kg:hasParent Juan (person:p2)".into())
        );
        assert_eq!(
            lines[3],
            (
                2,
                Source::Class,
                "Juan (person:p2) kg:hasParent Rosa (person:p3)".into()
            )
        );
        assert_eq!(
            lines[4],
            (1, Source::Class, "Rosa (person:p3) kg:gender \"female\"".into())
        );
    }

    #[tokio::test]
    async fn a_wrong_relative_tells_the_relatives_in_the_graph() {
        let c = check(Fact::Relation {
            person: "Ana".into(),
            relation: relation_by_key("father").unwrap(),
            relative: "Luis".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Wrong);
        assert_eq!(texts(&c), ["The graph gives these fathers of Ana: Juan."]);
    }

    #[tokio::test]
    async fn students_and_numbers_are_checked() {
        assert_eq!(
            check(Fact::Student { person: "Luis".into() }).await.verdict,
            Verdict::Verified
        );
        assert_eq!(
            check(Fact::Student { person: "Juan".into() }).await.verdict,
            Verdict::Wrong
        );
        let count = |number, students_only| Fact::Count {
            place: "Spain".into(),
            number,
            students_only,
        };
        assert_eq!(check(count(3, false)).await.verdict, Verdict::Verified);
        let c = check(count(2, true)).await;
        assert_eq!(c.verdict, Verdict::Wrong);
        assert_eq!(texts(&c), ["The graph has 1 students born in Spain."]);
    }

    #[tokio::test]
    async fn place_facts_are_checked_in_wikidata() {
        let c = check(Fact::Capital {
            country: "Peru".into(),
            city: "Lima".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Verified);
        assert_eq!(
            texts(&c),
            ["Wikidata: the capital (P36) of Peru (wd:Q419) is wd:Q2868."]
        );
        assert_eq!(c.query.unwrap().0, Target::Wikidata);
        let c = check(Fact::Capital {
            country: "Spain".into(),
            city: "Seville".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Wrong);
        let c = check(Fact::Located {
            place: "Seville".into(),
            region: "Peru".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Wrong);
        let c = check(Fact::Located {
            place: "Sevilla".into(),
            region: "Europe".into(),
        })
        .await;
        assert_eq!(c.verdict, Verdict::Verified);
    }

    #[tokio::test]
    async fn other_facts_are_checked_with_a_wikidata_query() {
        let fact = |subject: &str, property: &str, value: &str| Fact::Wikidata {
            subject: subject.into(),
            property: property.into(),
            value: value.into(),
        };
        let c = check(fact("Seville", "country", "Spain")).await;
        assert_eq!(c.verdict, Verdict::Verified);
        assert_eq!(
            texts(&c),
            ["Wikidata: the country (wdt:P17) of Seville (wd:Q8717) is Spain (wd:Q29)."]
        );
        let (target, query) = c.query.unwrap();
        assert_eq!(target, Target::Wikidata);
        assert!(query.starts_with("SELECT ?value ?valueLabel WHERE { wd:Q8717 wdt:P17 ?value ."));
        assert!(crate::wikidata::check_query(&query).is_ok());
        // Another name of the same item: the code compares the identifiers.
        assert_eq!(check(fact("Lima", "country", "Perú")).await.verdict, Verdict::Verified);
        assert_eq!(check(fact("Lima", "country", "Spain")).await.verdict, Verdict::Wrong);
        // Numbers: a difference of 2 % or less is the same.
        assert_eq!(
            check(fact("Madrid", "population", "3,400,000")).await.verdict,
            Verdict::Verified
        );
        assert_eq!(
            check(fact("Madrid", "population", "3.35 million")).await.verdict,
            Verdict::Wrong
        );
        assert_eq!(
            check(fact("Madrid", "mayor", "Somebody")).await.verdict,
            Verdict::Unknown
        );
        assert_eq!(check(fact("Madrid", "capital", "X")).await.verdict, Verdict::Unknown);
    }

    #[test]
    fn values_are_the_same_with_other_formats() {
        assert!(same_value("3400000", "3.400.000"));
        assert!(same_value("3400000", "3,350,000"));
        assert!(!same_value("3400000", "3,000,000"));
        assert!(same_value("Perú", "peru"));
        let facts = parse_facts(
            r#"{"facts": [{"type": "wikidata", "subject": "Lima", "property": "population", "value": 9700000}]}"#,
        );
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].text(Lang::En), "The population of Lima is 9700000");
    }

    #[tokio::test]
    async fn the_graph_first_method_is_not_grounded() {
        let engine = engine(FakeLlm::new(&[]));
        let turn = engine
            .ask_grounded(&[], "Who was born in Andalucía?", Mode::Graph, true)
            .await
            .unwrap();
        assert!(!turn.trace.grounded);
    }

    #[tokio::test]
    async fn a_correct_answer_needs_no_correction() {
        let llm = FakeLlm::new(&[
            "Juan and Rosa.",
            r#"{"facts": [{"type": "born", "person": "Juan", "place": "Andalusia"}, {"type": "born", "person": "Rosa", "place": "Andalusia"}]}"#,
        ]);
        let engine = engine(llm.clone());
        let turn = engine
            .ask_grounded(&[], "Who was born in Andalucía?", Mode::Facts, true)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Juan and Rosa.");
        assert!(!turn.trace.corrected);
        assert_eq!(llm.calls().len(), 2);
        assert_eq!(
            summary(&turn.trace.checks, Lang::En),
            "2 facts: 2 verified, 0 wrong, 0 cannot check. Missing people: 0."
        );
        let steps: Vec<&str> = turn.trace.timings.iter().map(|t| t.step.as_str()).collect();
        assert!(steps.contains(&"LLM lists the facts of the answer"));
        assert!(steps.contains(&"Graph finds the people that the answer forgot"));
    }

    #[tokio::test]
    async fn a_fact_that_stays_wrong_gets_a_warning() {
        let wrong = r#"{"facts": [{"type": "born", "person": "Luis", "place": "Spain"}]}"#;
        let llm = FakeLlm::new(&["Luis was born in Spain.", wrong, "Luis was born in Spain.", wrong]);
        let engine = engine(llm.clone());
        let turn = engine
            .ask_grounded(&[], "Where was Luis born?", Mode::Facts, true)
            .await
            .unwrap();
        assert!(turn.trace.corrected);
        assert!(turn.answer.contains("still wrong"), "{}", turn.answer);
        // The correction request has the report.
        let calls = llm.calls();
        let fix = &calls[2].last().unwrap().content;
        assert!(
            fix.contains("- WRONG: Luis was born in Spain. Luis was born in Lima"),
            "{fix}"
        );
    }
}
