//! The graph-first method of the chat.
//!
//! Small LLMs often write wrong SPARQL queries. Then the answer is wrong.
//! In this method, the LLM does not write SPARQL and does not write facts:
//!
//! 1. The code reads the question. It finds the names of persons and places
//!    that are in the graph, and words like "grandmother" or "abuela".
//!    If the question is clear, the code does not call the LLM.
//! 2. If the code does not understand the question, the LLM reads it.
//!    The LLM writes only a small JSON object: what the question asks,
//!    a person, a place and a relation. The LLM also uses the earlier
//!    questions, for questions like "And her mother?".
//! 3. The code finds the answer with fixed SPARQL queries.
//!    The queries use the family rules and the regions of the places (`kg:locatedIn`).
//!    If a place is not in the graph, the code asks Wikidata.
//! 4. The code writes the answer. Thus the facts in the answer are always
//!    the facts in the graph.
//!
//! For a question that needs no class data, the LLM answers. For a question
//! that has no fixed query, the chat uses the SPARQL method.

use crate::chat::{ANSWER_PROMPT, ChatEngine, MAX_HISTORY, Mode, Trace, Turn};
use crate::error::Result;
use crate::graph::{Person, Table, normalize};
use crate::i18n::{Lang, tr, trf};
use crate::llm::Message;
use crate::sparql_log::{LoggedQuery, Target};
use crate::wikidata::{is_qid, qid_from_iri};
use serde_json::Value;
use std::time::Instant;

/// A family relation that the questions can use. The family rules infer the property.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rel {
    /// The key for the LLM, for example `grandmother`.
    pub key: &'static str,
    /// The property, for example `hasGrandmother`.
    pub property: &'static str,
    /// The words in questions, with no accents and in lower case.
    words: &'static [&'static str],
    /// The name for answers, in English and in Spanish (plural).
    en: &'static str,
    es: &'static str,
}

impl Rel {
    /// The name of one relative of this type, for example "grandmother" or "abuela".
    pub fn singular(&self, lang: Lang) -> &'static str {
        let (en, es) = match self.key {
            "father" => ("father", "padre"),
            "mother" => ("mother", "madre"),
            "parent" => ("parent", "padre o madre"),
            "brother" => ("brother", "hermano"),
            "sister" => ("sister", "hermana"),
            "sibling" => ("sibling", "hermano o hermana"),
            "son" => ("son", "hijo"),
            "daughter" => ("daughter", "hija"),
            "child" => ("child", "hijo o hija"),
            "grandfather" => ("grandfather", "abuelo"),
            "grandmother" => ("grandmother", "abuela"),
            "grandparent" => ("grandparent", "abuelo o abuela"),
            "uncle" => ("uncle", "tío"),
            "aunt" => ("aunt", "tía"),
            "uncle_or_aunt" => ("uncle or aunt", "tío o tía"),
            "cousin" => ("cousin", "primo o prima"),
            "ancestor" => ("ancestor", "antepasado"),
            _ => ("descendant", "descendiente"),
        };
        match lang {
            Lang::En => en,
            Lang::Es => es,
        }
    }

    /// The name of the relation for answers, in a language.
    pub fn name(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::En => self.en,
            Lang::Es => self.es,
        }
    }
}

/// All the relations. The more exact relations come first.
pub const RELATIONS: &[Rel] = &[
    rel(
        "father",
        "hasFather",
        &["father", "fathers", "dad", "padre", "papa"],
        "fathers",
        "padres (hombres)",
    ),
    rel(
        "mother",
        "hasMother",
        &["mother", "mothers", "mom", "mum", "madre", "madres", "mama"],
        "mothers",
        "madres",
    ),
    rel(
        "parent",
        "hasParent",
        &["parent", "parents", "padres"],
        "parents",
        "padres",
    ),
    rel(
        "brother",
        "hasBrother",
        &["brother", "brothers", "hermano"],
        "brothers",
        "hermanos (hombres)",
    ),
    rel(
        "sister",
        "hasSister",
        &["sister", "sisters", "hermana", "hermanas"],
        "sisters",
        "hermanas",
    ),
    rel(
        "sibling",
        "hasSibling",
        &["sibling", "siblings", "hermanos"],
        "siblings",
        "hermanos",
    ),
    rel("son", "hasSon", &["son", "sons", "hijo"], "sons", "hijos (hombres)"),
    rel(
        "daughter",
        "hasDaughter",
        &["daughter", "daughters", "hija", "hijas"],
        "daughters",
        "hijas",
    ),
    rel(
        "child",
        "hasChild",
        &["child", "children", "kids", "hijos"],
        "children",
        "hijos",
    ),
    rel(
        "grandfather",
        "hasGrandfather",
        &["grandfather", "grandfathers", "grandpa", "abuelo"],
        "grandfathers",
        "abuelos (hombres)",
    ),
    rel(
        "grandmother",
        "hasGrandmother",
        &["grandmother", "grandmothers", "grandma", "abuela", "abuelas"],
        "grandmothers",
        "abuelas",
    ),
    rel(
        "grandparent",
        "hasGrandparent",
        &["grandparent", "grandparents", "abuelos"],
        "grandparents",
        "abuelos",
    ),
    rel(
        "uncle",
        "hasUncle",
        &["uncle", "uncles", "tio"],
        "uncles",
        "tíos (hombres)",
    ),
    rel("aunt", "hasAunt", &["aunt", "aunts", "tia", "tias"], "aunts", "tías"),
    rel("uncle_or_aunt", "hasUncleOrAunt", &["tios"], "uncles and aunts", "tíos"),
    rel(
        "cousin",
        "hasCousin",
        &["cousin", "cousins", "primo", "prima", "primos", "primas"],
        "cousins",
        "primos",
    ),
    rel(
        "ancestor",
        "hasAncestor",
        &["ancestor", "ancestors", "antepasado", "antepasados"],
        "ancestors",
        "antepasados",
    ),
    rel(
        "descendant",
        "hasDescendant",
        &["descendant", "descendants", "descendiente", "descendientes"],
        "descendants",
        "descendientes",
    ),
];

const fn rel(
    key: &'static str,
    property: &'static str,
    words: &'static [&'static str],
    en: &'static str,
    es: &'static str,
) -> Rel {
    Rel {
        key,
        property,
        words,
        en,
        es,
    }
}

/// Find a relation by its key, for example `grandmother`.
pub fn relation_by_key(key: &str) -> Option<Rel> {
    let key = normalize(key).replace(' ', "_");
    RELATIONS.iter().copied().find(|r| r.key == key)
}

/// What a question asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Intent {
    /// Who was born in a place. With a relation: which students have a relative born in the place.
    /// With `students_only`, only the students count.
    BornIn {
        place: String,
        relation: Option<Rel>,
        students_only: bool,
    },
    /// Where a person was born.
    BirthPlace { person: String },
    /// The relatives of a person, of one type.
    Relatives { person: String, relation: Rel },
    /// All the relatives of a person.
    Family { person: String },
    /// Who is in the class.
    Students,
    /// A question that needs no class data.
    General,
    /// A question about the class with no fixed query.
    Other,
}

impl Intent {
    /// A short text for the trace.
    pub fn describe(&self) -> String {
        match self {
            Intent::BornIn {
                place,
                relation,
                students_only,
            } => {
                let mut text = format!("born_in: place = {place}");
                if let Some(r) = relation {
                    text += &format!(", relation = {}", r.key);
                }
                if *students_only {
                    text += ", only students";
                }
                text
            }
            Intent::BirthPlace { person } => format!("birth_place: person = {person}"),
            Intent::Relatives { person, relation } => {
                format!("relatives: person = {person}, relation = {}", relation.key)
            }
            Intent::Family { person } => format!("family: person = {person}"),
            Intent::Students => "students".into(),
            Intent::General => "general".into(),
            Intent::Other => "other".into(),
        }
    }
}

/// The names and words that the code found in a question.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Found {
    /// First names of persons in the graph, as the graph writes them.
    pub persons: Vec<String>,
    /// Names of places in the graph, as the question writes them.
    pub places: Vec<String>,
    pub relations: Vec<Rel>,
    /// The question asks about birth: "born", "nació", "where".
    pub birth: bool,
    /// The question asks about the whole family: "family", "familia".
    pub family: bool,
    /// The question asks about the class: "class", "students", "clase".
    pub class: bool,
    /// The words that the code does not understand.
    pub unknown: Vec<String>,
}

impl Found {
    /// A short text for the trace.
    pub fn describe(&self) -> String {
        let rels: Vec<&str> = self.relations.iter().map(|r| r.key).collect();
        format!(
            "persons: [{}], places: [{}], relations: [{}], unknown words: [{}]",
            self.persons.join(", "),
            self.places.join(", "),
            rels.join(", "),
            self.unknown.join(", ")
        )
    }

    /// The intent, if the question is clear. Else `None`, and the LLM reads the question.
    /// The question is clear only if the code knows all its words.
    /// For example, in "What is the capital of Peru?", the code does not know "capital".
    pub fn intent(&self) -> Option<Intent> {
        if !self.unknown.is_empty() {
            return None;
        }
        match (
            self.persons.as_slice(),
            self.places.as_slice(),
            self.relations.as_slice(),
        ) {
            ([], [place], []) if self.birth => Some(Intent::BornIn {
                place: place.clone(),
                relation: None,
                students_only: self.class,
            }),
            ([], [place], [r]) if self.birth => Some(Intent::BornIn {
                place: place.clone(),
                relation: Some(*r),
                students_only: true,
            }),
            ([person], [], [r]) => Some(Intent::Relatives {
                person: person.clone(),
                relation: *r,
            }),
            ([person], [], []) if self.birth => Some(Intent::BirthPlace { person: person.clone() }),
            ([person], [], []) if self.family => Some(Intent::Family { person: person.clone() }),
            ([], [], []) if self.class && !self.birth => Some(Intent::Students),
            _ => None,
        }
    }
}

const BIRTH_WORDS: &[&str] = &[
    "born",
    "birth",
    "birthplace",
    "where",
    "from",
    "nacio",
    "nacieron",
    "nacido",
    "nacida",
    "nacidos",
    "nacidas",
    "nacimiento",
    "donde",
];
const FAMILY_WORDS: &[&str] = &["family", "relatives", "familia", "familiares", "parientes"];
const CLASS_WORDS: &[&str] = &[
    "class",
    "students",
    "classmates",
    "clase",
    "estudiantes",
    "alumnos",
    "alumnas",
];

/// The longest place name, in words, that the code looks for.
const MAX_PLACE_WORDS: usize = 5;

/// Find the names of persons and places of the graph, and the relation words, in a question.
pub fn find_in_question(engine: &ChatEngine, question: &str) -> Found {
    let words: Vec<String> = normalize(question).split(' ').map(String::from).collect();
    // In Spanish, "son" is the verb "are", not a relation.
    let spanish = detect_lang(question) == Lang::Es;
    let mut found = Found::default();
    let mut used = vec![false; words.len()];
    // Places first, the longest names first. "Community of Madrid" is one place, not "Madrid".
    for size in (1..=MAX_PLACE_WORDS.min(words.len())).rev() {
        for start in 0..=words.len() - size {
            if used[start..start + size].iter().any(|u| *u) {
                continue;
            }
            let text = words[start..start + size].join(" ");
            if text.len() < 3 || is_common_word(&text) {
                continue;
            }
            if !engine.graph.places_named(&text).is_empty() {
                used[start..start + size].iter_mut().for_each(|u| *u = true);
                if !found.places.contains(&text) {
                    found.places.push(text);
                }
            }
        }
    }
    for (i, word) in words.iter().enumerate() {
        if used[i] {
            continue;
        }
        if spanish && word == "son" {
            continue;
        }
        if let Some(rel) = RELATIONS.iter().find(|r| r.words.contains(&word.as_str())) {
            if !found.relations.contains(rel) {
                found.relations.push(*rel);
            }
            continue;
        }
        let w = word.as_str();
        if BIRTH_WORDS.contains(&w) {
            found.birth = true;
        } else if FAMILY_WORDS.contains(&w) {
            found.family = true;
        } else if CLASS_WORDS.contains(&w) {
            found.class = true;
        } else if is_common_word(w) || w.is_empty() {
            // A word with no meaning for the query, like "the" or "de".
        } else if let Some(person) = engine.graph.persons_named(w).first() {
            let name = person.display_name();
            if !found.persons.contains(&name) {
                found.persons.push(name);
            }
        } else if !found.unknown.contains(word) {
            found.unknown.push(word.clone());
        }
    }
    found
}

/// Words that do not change the query, and are never names of persons or places.
fn is_common_word(word: &str) -> bool {
    const COMMON: &[&str] = &[
        // English
        "a", "an", "the", "who", "whom", "whose", "was", "were", "is", "are", "be", "and", "or", "of", "in", "at",
        "her", "his", "their", "its", "what", "which", "how", "many", "much", "with", "has", "have", "had", "do",
        "does", "did", "all", "any", "some", "people", "person", "persons", "someone", "anyone", "tell", "me", "list",
        "show", "give", "please", "s", "there", "name", "names", // Spanish
        "que", "quien", "quienes", "de", "del", "la", "el", "los", "las", "un", "una", "unos", "unas", "en", "y", "o",
        "su", "sus", "con", "tiene", "tienen", "tenia", "cual", "cuales", "cuantos", "cuantas", "es", "son", "fue",
        "fueron", "esta", "estan", "hay", "personas", "persona", "gente", "alguien", "todos", "todas", "dime",
        "muestra", "lista", "por", "favor", "nombre", "nombres", "se", "llama", "llaman",
    ];
    COMMON.contains(&word)
}

/// Guess the language of a question: Spanish or English.
pub fn detect_lang(question: &str) -> Lang {
    if question.contains(['¿', '¡', 'ñ', 'Ñ']) {
        return Lang::Es;
    }
    const ES: &[&str] = &[
        "quien",
        "quienes",
        "que",
        "donde",
        "cuantos",
        "cuantas",
        "nacio",
        "nacieron",
        "de",
        "del",
        "en",
        "el",
        "la",
        "los",
        "las",
        "y",
        "es",
        "son",
        "tiene",
        "tienen",
        "estudiantes",
        "alumnos",
        "clase",
        "abuela",
        "abuelo",
        "madre",
        "padre",
        "hermana",
        "hermano",
        "familia",
    ];
    const EN: &[&str] = &[
        "who", "what", "where", "how", "many", "was", "were", "born", "in", "the", "of", "is", "are", "have", "has",
        "which", "students", "class", "and", "family",
    ];
    let text = normalize(question);
    let words: Vec<&str> = text.split(' ').collect();
    let count = |list: &[&str]| words.iter().filter(|w| list.contains(w)).count();
    if count(ES) > count(EN) { Lang::Es } else { Lang::En }
}

/// The instructions for the LLM when it reads the question.
pub const INTENT_PROMPT: &str = r#"You read a question about a class of students and their families. Do not answer the question.
Write one JSON object that tells what the question asks. The question can be in English or in Spanish.
Use the earlier questions to understand words like "she", "he", "they" or "And her mother?".

The fields:
- "intent": one of these texts:
  "born_in"     Who was born in a place. Also: which students have a relative born in a place.
  "birth_place" Where one person was born.
  "relatives"   The relatives of one person, of one type (for example, the grandmothers of Ana).
  "family"      All the relatives of one person.
  "students"    Who is in the class, or how many students there are.
  "general"     A question that needs no data about the class (for example, about a city or a word).
  "other"       Any other question about the class.
- "person": a first name, or null.
- "place": the name of a place as the question writes it, or null.
- "relation": one of father, mother, parent, brother, sister, sibling, son, daughter, child,
  grandfather, grandmother, grandparent, uncle, aunt, uncle_or_aunt, cousin, ancestor, descendant. Or null.
- "students_only": true if the question asks only about the students. Else false.

Write only the JSON object.

Examples:
Question: Who was born in Andalucía?
{"intent": "born_in", "person": null, "place": "Andalucía", "relation": null, "students_only": false}
Question: How many students come from Galicia?
{"intent": "born_in", "person": null, "place": "Galicia", "relation": null, "students_only": true}
Question: ¿Qué estudiantes tienen una abuela nacida en Francia?
{"intent": "born_in", "person": null, "place": "Francia", "relation": "grandmother", "students_only": true}
Question: Where was Ana born?
{"intent": "birth_place", "person": "Ana", "place": null, "relation": null}
Question: ¿Quiénes son los primos de Luis?
{"intent": "relatives", "person": "Luis", "place": null, "relation": "cousin"}
Question: What is the capital of Peru?
{"intent": "general", "person": null, "place": "Peru", "relation": null}"#;

/// Read the JSON object of the LLM. Return `None` if the text has no valid object.
pub fn parse_intent(text: &str) -> Option<Intent> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    let json: Value = serde_json::from_str(text.get(start..=end)?).ok()?;
    let field = |name: &str| {
        json[name]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && !s.eq_ignore_ascii_case("null"))
            .map(String::from)
    };
    let relation = field("relation").and_then(|r| relation_by_key(&r));
    let intent = match field("intent")?.as_str() {
        "born_in" => Intent::BornIn {
            place: field("place")?,
            relation,
            students_only: json["students_only"].as_bool().unwrap_or(false) || relation.is_some(),
        },
        "birth_place" => Intent::BirthPlace {
            person: field("person")?,
        },
        "relatives" => Intent::Relatives {
            person: field("person")?,
            relation: relation?,
        },
        "family" => Intent::Family {
            person: field("person")?,
        },
        "students" => Intent::Students,
        "general" => Intent::General,
        _ => Intent::Other,
    };
    Some(intent)
}

/// The places that a question is about. They come from the graph or from Wikidata.
pub(crate) struct Where {
    /// The name for the answer.
    pub(crate) name: String,
    /// The SPARQL pattern that gives the birth places in this place, as `?place`.
    pub(crate) pattern: String,
}

/// The results of a fixed query, and the text of the answer.
struct Outcome {
    answer: String,
    table: Option<Table>,
    sparql: Option<String>,
}

impl ChatEngine {
    /// The graph-first method. See the module documentation.
    pub(crate) async fn ask_graph_first(&self, history: &[Turn], question: &str) -> Result<Turn> {
        let started = Instant::now();
        let recent = &history[history.len().saturating_sub(MAX_HISTORY)..];
        let lang = detect_lang(question);
        let mut trace = Trace {
            llm: self.llm.name(),
            mode: Mode::Graph,
            ..Trace::default()
        };

        // Step 1: the code reads the question.
        let step = Instant::now();
        let found = find_in_question(self, question);
        trace.time("Code reads the question", step, found.describe());
        // A follow-up question like "And her mother?" has no name. Thus the LLM reads it.
        let by_code = found.intent();

        // Step 2: if the question is not clear, the LLM reads it.
        let intent = match by_code {
            Some(intent) => {
                trace.understood = Some(format!("{} (by the code, with no LLM call)", intent.describe()));
                intent
            }
            None => {
                let mut messages = vec![Message::system(INTENT_PROMPT)];
                for turn in recent {
                    messages.push(Message::user(format!("Question: {}", turn.question)));
                    messages.push(Message::assistant(turn.trace.intent_json.clone().unwrap_or_default()));
                }
                let mut ask = format!("Question: {question}");
                if !found.persons.is_empty() || !found.places.is_empty() {
                    ask += &format!("\n(The graph has these names in the question: {})", found.describe());
                }
                messages.push(Message::user(ask));
                let step = Instant::now();
                let reply = self.llm.chat(&messages).await?;
                trace.time("LLM reads the question", step, reply.usage.summary());
                let intent = parse_intent(&reply.text).unwrap_or(Intent::Other);
                trace.intent_json = Some(reply.text.trim().to_string());
                trace.understood = Some(format!("{} (by the LLM)", intent.describe()));
                intent
            }
        };
        if trace.intent_json.is_none() {
            trace.intent_json = Some(intent_json(&intent));
        }

        // Step 3: find the answer.
        let found = match &intent {
            Intent::General => {
                let mut messages = vec![Message::system(ANSWER_PROMPT)];
                for turn in recent {
                    messages.push(Message::user(turn.question.clone()));
                    messages.push(Message::assistant(turn.answer.clone()));
                }
                messages.push(Message::user(format!(
                    "QUESTION: {question}\n\nCLASS GRAPH\nNo query. The question does not need class data.\n\nNow answer the QUESTION."
                )));
                let step = Instant::now();
                let reply = self.llm.chat(&messages).await?;
                trace.time("LLM writes the answer", step, reply.usage.summary());
                Outcome {
                    answer: reply.text.trim().to_string(),
                    table: None,
                    sparql: None,
                }
            }
            Intent::Other => {
                // No fixed query. The SPARQL method tries.
                let mut turn = self.ask_with_sparql(history, question).await?;
                let mut timings = std::mem::take(&mut trace.timings);
                timings.append(&mut turn.trace.timings);
                turn.trace.timings = timings;
                turn.trace.understood = trace.understood;
                turn.trace.intent_json = trace.intent_json;
                turn.trace.total_ms = started.elapsed().as_millis() as u64;
                return Ok(turn);
            }
            Intent::BornIn {
                place,
                relation,
                students_only,
            } => self.born_in(place, *relation, *students_only, lang, &mut trace).await?,
            Intent::BirthPlace { person } => self.birth_place(person, lang, &mut trace)?,
            Intent::Relatives { person, relation } => self.relatives_of(person, *relation, lang, &mut trace)?,
            Intent::Family { person } => self.family_of(person, lang, &mut trace)?,
            Intent::Students => self.students_answer(lang, &mut trace)?,
        };
        trace.sparql = found.sparql;
        trace.table = found.table;
        trace.total_ms = started.elapsed().as_millis() as u64;
        Ok(Turn {
            question: question.to_string(),
            answer: found.answer,
            trace,
        })
    }

    /// The names that a complete answer must have, if the code understands the question.
    /// The grounding phase uses them to find missing people. Also returns the fixed query.
    pub(crate) async fn expected_names(&self, question: &str) -> Result<Option<(Vec<String>, String)>> {
        let lang = detect_lang(question);
        let mut scratch = Trace::default();
        let (outcome, column) = match find_in_question(self, question).intent() {
            Some(Intent::BornIn {
                place,
                relation,
                students_only,
            }) => (
                self.born_in(&place, relation, students_only, lang, &mut scratch)
                    .await?,
                1,
            ),
            Some(Intent::Relatives { person, relation }) => {
                (self.relatives_of(&person, relation, lang, &mut scratch)?, 2)
            }
            Some(Intent::Students) => (self.students_answer(lang, &mut scratch)?, 1),
            _ => return Ok(None),
        };
        let (Some(table), Some(sparql)) = (outcome.table, outcome.sparql) else {
            return Ok(None);
        };
        let mut names: Vec<String> = table
            .rows
            .iter()
            .filter_map(|r| r.get(column))
            .filter(|n| !n.is_empty())
            .cloned()
            .collect();
        names.sort();
        names.dedup();
        Ok(Some((names, sparql)))
    }

    /// Run a fixed query and keep the time in the trace.
    fn fixed_query(&self, source: &'static str, sparql: &str, trace: &mut Trace) -> Result<Table> {
        let step = Instant::now();
        let table = self.graph.query_logged(source, sparql)?;
        trace.time(
            "Graph runs a fixed SPARQL query",
            step,
            format!("{} rows", table.rows.len()),
        );
        Ok(table)
    }

    /// Find a place: first in the graph, then in Wikidata.
    pub(crate) async fn find_place(&self, name: &str, lang: Lang, trace: &mut Trace) -> Result<Option<Where>> {
        let local = self.graph.places_named(name);
        if !local.is_empty() {
            let iris: Vec<String> = local.iter().map(|p| format!("<{}>", p.iri)).collect();
            return Ok(Some(Where {
                name: local[0].label_in(lang).to_string(),
                pattern: format!(
                    "VALUES ?where {{ {} }}\n  ?place (kg:locatedIn|kg:country)* ?where .",
                    iris.join(" ")
                ),
            }));
        }
        // The place is not in the graph. Wikidata tells which birth places are in it.
        let step = Instant::now();
        let candidates = self.places.search_in(name, lang).await.unwrap_or_default();
        let Some(best) = candidates.into_iter().find(|c| is_qid(&c.qid)) else {
            trace.time("Wikidata finds the place", step, format!("'{name}': not found"));
            return Ok(None);
        };
        trace.time(
            "Wikidata finds the place",
            step,
            format!("{} = wd:{}", best.label, best.qid),
        );
        trace
            .wikidata
            .push(format!("wd:{} = {}. {}", best.qid, best.label, best.description));
        let birth_places = self.birth_place_qids()?;
        let mut inside: Vec<String> = Vec::new();
        if !birth_places.is_empty() {
            let query = membership_query(&birth_places, &best.qid);
            let step = Instant::now();
            let result = self.places.sparql(&query).await;
            self.graph.query_log().record(LoggedQuery {
                source: "Graph first: the birth places in a place",
                target: Target::Wikidata,
                query: query.clone(),
                ms: step.elapsed().as_millis() as u64,
                outcome: result.as_ref().map(|t| t.rows.len()).map_err(|e| e.0.clone()),
            });
            let table = result?;
            inside = table
                .rows
                .iter()
                .flatten()
                .filter_map(|cell| {
                    let qid = cell.strip_prefix("wd:").or_else(|| qid_from_iri(cell))?;
                    is_qid(qid).then(|| qid.to_string())
                })
                .collect();
            trace.time(
                "Wikidata tells which birth places are in the place",
                step,
                format!("{} of {} birth places", inside.len(), birth_places.len()),
            );
        }
        let values: Vec<String> = inside.iter().map(|q| format!("wd:{q}")).collect();
        Ok(Some(Where {
            name: best.label,
            pattern: format!("VALUES ?place {{ {} }}", values.join(" ")),
        }))
    }

    /// The Wikidata identifiers of all the birth places in the graph.
    fn birth_place_qids(&self) -> Result<Vec<String>> {
        let table = self
            .graph
            .query("SELECT DISTINCT ?place WHERE { ?p kg:bornIn ?place }")?;
        Ok(table
            .rows
            .iter()
            .filter_map(|r| r.first())
            .filter_map(|c| c.strip_prefix("wd:"))
            .filter(|q| is_qid(q))
            .map(String::from)
            .collect())
    }

    async fn born_in(
        &self,
        place: &str,
        relation: Option<Rel>,
        students_only: bool,
        lang: Lang,
        trace: &mut Trace,
    ) -> Result<Outcome> {
        let Some(place) = self.find_place(place, lang, trace).await? else {
            return Ok(answer_only(trf(
                lang,
                "I do not find the place {place} in the graph or in Wikidata.",
                &[("place", place)],
            )));
        };
        let label = |var: &str| {
            format!(
                "OPTIONAL {{ ?{var} rdfs:label ?{var}En FILTER(LANG(?{var}En) = \"en\") }}\n  OPTIONAL {{ ?{var} rdfs:label ?{var}Es FILTER(LANG(?{var}Es) = \"es\") }}"
            )
        };
        match relation {
            None => {
                let only = if students_only {
                    "\n  ?person a kg:Student ."
                } else {
                    ""
                };
                let sparql = format!(
                    "SELECT DISTINCT ?person ?name ?student ?place ?placeEn ?placeEs WHERE {{\n  {}{only}\n  ?person kg:bornIn ?place .\n  OPTIONAL {{ ?person kg:name ?name }}\n  BIND(EXISTS {{ ?person a kg:Student }} AS ?student)\n  {}\n}}\nORDER BY DESC(?student) ?name",
                    place.pattern,
                    label("place")
                );
                let table = self.fixed_query("Graph first: who was born in a place", &sparql, trace)?;
                let mut lines = String::new();
                for row in &table.rows {
                    let student = if row[2] == "true" {
                        format!(" ({})", tr(lang, "student"))
                    } else {
                        String::new()
                    };
                    lines += &format!(
                        "\n- {}{student}: {}",
                        name_or_unknown(&row[1], lang),
                        pick(&row[4], &row[5], lang)
                    );
                }
                let n = table.rows.len().to_string();
                let values = [("place", place.name.as_str()), ("n", n.as_str())];
                let answer = match (table.rows.is_empty(), students_only) {
                    (true, false) => trf(lang, "Nobody in the graph was born in {place}.", &values),
                    (true, true) => trf(lang, "No student was born in {place}.", &values),
                    (false, false) => trf(lang, "People born in {place}: {n}.", &values) + &lines,
                    (false, true) => trf(lang, "Students born in {place}: {n}.", &values) + &lines,
                };
                Ok(Outcome {
                    answer,
                    table: Some(table),
                    sparql: Some(sparql),
                })
            }
            Some(rel) => {
                let sparql = format!(
                    "SELECT DISTINCT ?person ?name ?relative ?relativeName ?place ?placeEn ?placeEs WHERE {{\n  {}\n  ?person a kg:Student ; kg:{} ?relative .\n  ?relative kg:bornIn ?place .\n  OPTIONAL {{ ?person kg:name ?name }}\n  OPTIONAL {{ ?relative kg:name ?relativeName }}\n  {}\n}}\nORDER BY ?name ?relativeName",
                    place.pattern,
                    rel.property,
                    label("place")
                );
                let table = self.fixed_query("Graph first: relatives born in a place", &sparql, trace)?;
                let mut lines = String::new();
                for row in &table.rows {
                    lines += &format!(
                        "\n- {}: {} ({})",
                        name_or_unknown(&row[1], lang),
                        name_or_unknown(&row[3], lang),
                        pick(&row[5], &row[6], lang)
                    );
                }
                let students = distinct(table.rows.iter().map(|r| r[0].clone())).to_string();
                let answer = if table.rows.is_empty() {
                    trf(
                        lang,
                        "No student has {relation} born in {place}.",
                        &[("relation", rel.name(lang)), ("place", &place.name)],
                    )
                } else {
                    trf(
                        lang,
                        "Students with {relation} born in {place}: {n}.",
                        &[("relation", rel.name(lang)), ("place", &place.name), ("n", &students)],
                    ) + &lines
                };
                Ok(Outcome {
                    answer,
                    table: Some(table),
                    sparql: Some(sparql),
                })
            }
        }
    }

    /// The persons with a first name. Students first.
    fn persons(&self, name: &str) -> Vec<Person> {
        let mut persons = self.graph.persons_named(name);
        persons.sort_by_key(|p| !p.is_student);
        persons
    }

    fn birth_place(&self, name: &str, lang: Lang, trace: &mut Trace) -> Result<Outcome> {
        let persons = self.persons(name);
        if persons.is_empty() {
            return Ok(nobody(name, lang));
        }
        let step = Instant::now();
        let mut lines: Vec<String> = Vec::new();
        for person in &persons {
            let who = person.display_name();
            lines.push(match &person.birth_place {
                Some(place) => {
                    let regions: Vec<String> = self
                        .graph
                        .place_ancestors(&place.iri)
                        .iter()
                        .map(|p| p.label_in(lang).to_string())
                        .collect();
                    let place = if regions.is_empty() {
                        place.label_in(lang).to_string()
                    } else {
                        format!("{} ({})", place.label_in(lang), regions.join(", "))
                    };
                    trf(
                        lang,
                        "{name} was born in {place}.",
                        &[("name", &who), ("place", &place)],
                    )
                }
                None => trf(
                    lang,
                    "The graph does not have the birth place of {name}.",
                    &[("name", &who)],
                ),
            });
        }
        trace.time(
            "Graph gives the birth place and its regions",
            step,
            format!("{} persons", persons.len()),
        );
        Ok(answer_only(lines.join("\n")))
    }

    fn relatives_of(&self, name: &str, rel: Rel, lang: Lang, trace: &mut Trace) -> Result<Outcome> {
        let persons = self.persons(name);
        if persons.is_empty() {
            return Ok(nobody(name, lang));
        }
        let ids: Vec<String> = persons.iter().map(|p| format!("person:{}", p.id)).collect();
        let sparql = format!(
            "SELECT DISTINCT ?person ?relative ?relativeName ?place ?placeEn ?placeEs WHERE {{\n  VALUES ?person {{ {} }}\n  ?person kg:{} ?relative .\n  OPTIONAL {{ ?relative kg:name ?relativeName }}\n  OPTIONAL {{ ?relative kg:bornIn ?place\n    OPTIONAL {{ ?place rdfs:label ?placeEn FILTER(LANG(?placeEn) = \"en\") }}\n    OPTIONAL {{ ?place rdfs:label ?placeEs FILTER(LANG(?placeEs) = \"es\") }} }}\n}}\nORDER BY ?relativeName",
            ids.join(" "),
            rel.property
        );
        let table = self.fixed_query("Graph first: the relatives of a person", &sparql, trace)?;
        let who = persons[0].display_name();
        let answer = if table.rows.is_empty() {
            trf(
                lang,
                "The graph has no {relation} of {name}.",
                &[("relation", rel.name(lang)), ("name", &who)],
            )
        } else {
            let mut text = trf(
                lang,
                "The {relation} of {name}: {n}.",
                &[
                    ("relation", rel.name(lang)),
                    ("name", &who),
                    ("n", &table.rows.len().to_string()),
                ],
            );
            for row in &table.rows {
                text += &format!(
                    "\n- {}, {}",
                    name_or_unknown(&row[2], lang),
                    born_text(&row[4], &row[5], lang)
                );
            }
            text
        };
        Ok(Outcome {
            answer,
            table: Some(table),
            sparql: Some(sparql),
        })
    }

    fn family_of(&self, name: &str, lang: Lang, trace: &mut Trace) -> Result<Outcome> {
        let persons = self.persons(name);
        let Some(person) = persons.first() else {
            return Ok(nobody(name, lang));
        };
        let step = Instant::now();
        let relatives = self.graph.relatives(&person.id)?;
        trace.time(
            "Graph gives the relatives (with the family rules)",
            step,
            format!("{} relatives", relatives.len()),
        );
        if relatives.is_empty() {
            return Ok(answer_only(trf(
                lang,
                "The graph has no relatives of {name}.",
                &[("name", &person.display_name())],
            )));
        }
        let mut text = trf(
            lang,
            "The family of {name} in the graph:",
            &[("name", &person.display_name())],
        );
        for r in &relatives {
            let place = match &r.person.birth_place {
                Some(p) => born_text(p.label_in(Lang::En), p.label_in(Lang::Es), lang),
                None => tr(lang, "birth place unknown").to_string(),
            };
            text += &format!(
                "\n- {}: {}, {place}",
                r.relation.label_in(lang),
                name_or_unknown(r.person.name.as_deref().unwrap_or(""), lang)
            );
        }
        Ok(answer_only(text))
    }

    fn students_answer(&self, lang: Lang, trace: &mut Trace) -> Result<Outcome> {
        let sparql = "SELECT ?student ?name WHERE { ?student a kg:Student . OPTIONAL { ?student kg:name ?name } } ORDER BY ?name";
        let table = self.fixed_query("Graph first: the students", sparql, trace)?;
        let names: Vec<String> = table.rows.iter().map(|r| name_or_unknown(&r[1], lang)).collect();
        let answer = trf(
            lang,
            "There are {n} students in the class: {names}.",
            &[("n", &names.len().to_string()), ("names", &names.join(", "))],
        );
        Ok(Outcome {
            answer,
            table: Some(table),
            sparql: Some(sparql.to_string()),
        })
    }
}

/// The SPARQL query for Wikidata: which of these places are in a larger place.
pub fn membership_query(places: &[String], region: &str) -> String {
    let values: Vec<String> = places.iter().filter(|q| is_qid(q)).map(|q| format!("wd:{q}")).collect();
    format!(
        "SELECT DISTINCT ?place WHERE {{\n  VALUES ?place {{ {} }}\n  ?place (wdt:P131|wdt:P17|wdt:P30|wdt:P361)* wd:{region} .\n}}",
        values.join(" ")
    )
}

/// The intent as JSON, like the LLM writes it. The LLM sees it for the earlier questions.
fn intent_json(intent: &Intent) -> String {
    let (kind, person, place, relation) = match intent {
        Intent::BornIn { place, relation, .. } => ("born_in", None, Some(place), relation.map(|r| r.key)),
        Intent::BirthPlace { person } => ("birth_place", Some(person), None, None),
        Intent::Relatives { person, relation } => ("relatives", Some(person), None, Some(relation.key)),
        Intent::Family { person } => ("family", Some(person), None, None),
        Intent::Students => ("students", None, None, None),
        Intent::General => ("general", None, None, None),
        Intent::Other => ("other", None, None, None),
    };
    let students_only = matches!(
        intent,
        Intent::BornIn {
            students_only: true,
            ..
        }
    );
    serde_json::json!({"intent": kind, "person": person, "place": place, "relation": relation, "students_only": students_only})
        .to_string()
}

fn answer_only(answer: String) -> Outcome {
    Outcome {
        answer,
        table: None,
        sparql: None,
    }
}

fn nobody(name: &str, lang: Lang) -> Outcome {
    answer_only(trf(
        lang,
        "There is nobody called {name} in the graph.",
        &[("name", name)],
    ))
}

fn name_or_unknown(name: &str, lang: Lang) -> String {
    if name.is_empty() {
        tr(lang, "(no name)").to_string()
    } else {
        name.to_string()
    }
}

/// The place name in the language of the answer, if the graph has it.
fn pick(en: &str, es: &str, lang: Lang) -> String {
    match lang {
        Lang::Es if !es.is_empty() => es.to_string(),
        _ if !en.is_empty() => en.to_string(),
        _ => es.to_string(),
    }
}

fn born_text(en: &str, es: &str, lang: Lang) -> String {
    let place = pick(en, es, lang);
    if place.is_empty() {
        tr(lang, "birth place unknown").to_string()
    } else {
        trf(lang, "born in {place}", &[("place", &place)])
    }
}

fn distinct(items: impl Iterator<Item = String>) -> usize {
    let mut seen: Vec<String> = items.collect();
    seen.sort();
    seen.dedup();
    seen.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Mode;
    use crate::fakes::{FakeLlm, FakeWikidata, lima, madrid, seville};
    use crate::graph::FamilyGraph;
    use crate::relation::{Gender, Kind, Relation, Side};
    use std::sync::Arc;

    /// A class: Ana (born in Seville), Luis (born in Madrid), Eva (born in Lima).
    /// Ana has a grandmother Rosa, born in Seville, and a father Juan, born in Madrid.
    fn class_graph() -> FamilyGraph {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        let luis = g.add_student("Luis").unwrap();
        let eva = g.add_student("Eva").unwrap();
        g.set_birth_place(&ana, &seville()).unwrap();
        g.set_birth_place(&luis, &madrid()).unwrap();
        g.set_birth_place(&eva, &lima()).unwrap();
        let rosa = g
            .add_relative(
                &ana,
                Relation::new(Kind::Grandparent(Side::Mother), Gender::Female),
                Some("Rosa"),
            )
            .unwrap();
        g.set_birth_place(&rosa, &seville()).unwrap();
        let juan = g
            .add_relative(&ana, Relation::new(Kind::Parent, Gender::Male), Some("Juan"))
            .unwrap();
        g.set_birth_place(&juan, &madrid()).unwrap();
        g
    }

    fn engine(llm: Arc<FakeLlm>) -> ChatEngine {
        ChatEngine::new(class_graph(), llm, Arc::new(FakeWikidata::default()))
    }

    async fn ask(engine: &ChatEngine, question: &str) -> Turn {
        engine.ask_with(&[], question, Mode::Graph).await.unwrap()
    }

    #[test]
    fn we_detect_the_language_of_a_question() {
        assert_eq!(detect_lang("¿Quién nació en Andalucía?"), Lang::Es);
        assert_eq!(detect_lang("Quien nacio en Sevilla"), Lang::Es);
        assert_eq!(detect_lang("Who was born in Andalucía?"), Lang::En);
        assert_eq!(detect_lang("Where was Ana born?"), Lang::En);
    }

    #[test]
    fn we_read_the_json_of_the_llm() {
        let text = r#"Sure: {"intent": "born_in", "person": null, "place": "France", "relation": "grandmother"}"#;
        let Some(Intent::BornIn { place, relation, .. }) = parse_intent(text) else {
            panic!("no intent")
        };
        assert_eq!(place, "France");
        assert_eq!(relation.unwrap().property, "hasGrandmother");
        assert_eq!(parse_intent("no json"), None);
        // A relative question with no relation is not valid.
        assert_eq!(parse_intent(r#"{"intent": "relatives", "person": "Ana"}"#), None);
        assert_eq!(parse_intent(r#"{"intent": "what?"}"#), Some(Intent::Other));
    }

    #[test]
    fn the_wikidata_query_checks_the_birth_places() {
        let q = membership_query(&["Q8717".into(), "bad id".into()], "Q5783");
        assert!(q.contains("VALUES ?place { wd:Q8717 }"), "{q}");
        assert!(q.contains("wd:Q5783"));
    }

    #[tokio::test]
    async fn a_region_question_needs_no_llm_and_finds_the_cities_in_the_region() {
        // The LLM has no replies. A call to the LLM would fail.
        let engine = engine(FakeLlm::new(&[]));
        let turn = ask(&engine, "Who was born in Andalucía?").await;
        assert_eq!(
            turn.answer,
            "People born in Andalusia: 2.\n- Ana (student): Seville\n- Rosa: Seville"
        );
        assert!(turn.trace.understood.as_deref().unwrap().contains("by the code"));
        assert!(turn.trace.sparql.as_deref().unwrap().contains("kg:locatedIn"));
        assert_eq!(turn.trace.llm_ms(), 0);
    }

    #[tokio::test]
    async fn the_answer_is_in_the_language_of_the_question() {
        let engine = engine(FakeLlm::new(&[]));
        let turn = ask(&engine, "¿Quién nació en Andalucía?").await;
        assert_eq!(
            turn.answer,
            "Personas nacidas en Andalucía: 2.\n- Ana (estudiante): Sevilla\n- Rosa: Sevilla"
        );
        let turn = ask(&engine, "¿Quién nació en Europa?").await;
        assert!(
            turn.answer.starts_with("Personas nacidas en Europa: 4."),
            "{}",
            turn.answer
        );
    }

    #[tokio::test]
    async fn a_relation_and_a_place_give_the_students() {
        let engine = engine(FakeLlm::new(&[]));
        let turn = ask(&engine, "Which students have a grandmother born in Spain?").await;
        assert_eq!(
            turn.answer,
            "Students with grandmothers born in Spain: 1.\n- Ana: Rosa (Seville)"
        );
        let turn = ask(&engine, "Which students have a grandmother born in Peru?").await;
        assert_eq!(turn.answer, "No student has grandmothers born in Peru.");
    }

    #[tokio::test]
    async fn the_code_answers_questions_about_one_person() {
        let engine = engine(FakeLlm::new(&[]));
        let turn = ask(&engine, "Where was Ana born?").await;
        assert_eq!(turn.answer, "Ana was born in Seville (Andalusia, Spain, Europe).");
        let turn = ask(&engine, "¿Quién es la abuela de Ana?").await;
        assert_eq!(turn.answer, "Los abuelas de Ana: 1.\n- Rosa, nació en Sevilla");
        let turn = ask(&engine, "¿Quiénes son los primos de Ana?").await;
        assert_eq!(turn.answer, "El grafo no tiene primos de Ana.");
        let turn = ask(&engine, "Who is the father of Ana?").await;
        assert_eq!(turn.answer, "The fathers of Ana: 1.\n- Juan, born in Madrid");
        let turn = ask(&engine, "Who is in the class?").await;
        assert_eq!(turn.answer, "There are 3 students in the class: Ana, Eva, Luis.");
    }

    #[tokio::test]
    async fn the_llm_reads_a_question_that_the_code_does_not_understand() {
        // "Iberia" is not in the graph. The LLM tells that it is a place.
        let llm = FakeLlm::new(&[r#"{"intent": "born_in", "person": null, "place": "Madrid", "relation": null}"#]);
        let engine = engine(llm.clone());
        let turn = ask(&engine, "Which people come from the capital?").await;
        assert_eq!(llm.calls().len(), 1);
        assert!(turn.trace.understood.as_deref().unwrap().contains("by the LLM"));
        assert_eq!(
            turn.answer,
            "People born in Madrid: 2.\n- Luis (student): Madrid\n- Juan: Madrid"
        );
    }

    #[tokio::test]
    async fn a_follow_up_question_goes_to_the_llm_with_the_earlier_question() {
        let llm = FakeLlm::new(&[r#"{"intent": "relatives", "person": "Ana", "place": null, "relation": "father"}"#]);
        let engine = engine(llm.clone());
        let first = ask(&engine, "Where was Ana born?").await;
        let turn = engine.ask_with(&[first], "And her father?", Mode::Graph).await.unwrap();
        assert_eq!(turn.answer, "The fathers of Ana: 1.\n- Juan, born in Madrid");
        // The LLM saw the earlier question and what it asked, as JSON.
        let call = &llm.calls()[0];
        assert!(call.iter().any(|m| m.content.contains("Where was Ana born?")));
        assert!(call.iter().any(|m| m.content.contains(r#""intent":"birth_place""#)));
    }

    #[tokio::test]
    async fn a_place_that_is_not_in_the_graph_comes_from_wikidata() {
        // The fake Wikidata knows Madrid. It says that Madrid (wd:Q2807) is in the place.
        let llm = FakeLlm::new(&[r#"{"intent": "born_in", "person": null, "place": "Madrid area", "relation": null}"#]);
        let engine = engine(llm);
        let turn = ask(&engine, "Who was born in the Madrid area?").await;
        assert_eq!(
            turn.answer,
            "People born in Madrid: 2.\n- Luis (student): Madrid\n- Juan: Madrid"
        );
        assert!(turn.trace.wikidata[0].starts_with("wd:Q2807"));
        let log = engine.graph.query_log().recent();
        assert!(
            log.iter()
                .any(|q| q.source == "Graph first: the birth places in a place")
        );
    }

    #[tokio::test]
    async fn unknown_names_get_a_clear_answer() {
        let llm = FakeLlm::new(&[r#"{"intent": "birth_place", "person": "Zoe", "place": null, "relation": null}"#]);
        let engine = engine(llm);
        let turn = ask(&engine, "Where was Zoe born?").await;
        assert_eq!(turn.answer, "There is nobody called Zoe in the graph.");
    }

    #[tokio::test]
    async fn a_general_question_goes_to_the_llm() {
        let llm = FakeLlm::new(&[r#"{"intent": "general"}"#, "Lima is the capital of Peru."]);
        let engine = engine(llm.clone());
        let turn = ask(&engine, "What is the capital of Peru?").await;
        assert_eq!(turn.answer, "Lima is the capital of Peru.");
        assert_eq!(llm.calls().len(), 2);
    }

    #[tokio::test]
    async fn a_question_with_no_fixed_query_uses_the_sparql_method() {
        let query = "```sparql\nSELECT ?name WHERE { ?s a kg:Student ; kg:name ?name }\n```";
        let llm = FakeLlm::new(&[r#"{"intent": "other"}"#, query, "Three students."]);
        let engine = engine(llm);
        let turn = ask(&engine, "Which students share a birthday?").await;
        assert_eq!(turn.answer, "Three students.");
        assert_eq!(turn.trace.mode, Mode::Sparql);
        assert!(turn.trace.understood.as_deref().unwrap().starts_with("other"));
    }
}
