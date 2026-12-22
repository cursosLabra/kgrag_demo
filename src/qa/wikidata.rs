//! The Wikidata SPARQL method: the LLM writes a query for Wikidata, with help from the code.
//!
//! Small models often invent Wikidata identifiers. Thus the code helps in four steps:
//!
//! 1. The code links the names to identifiers, before the LLM writes the query:
//!    - the birth places of the class graph, with the names of the people born there;
//!    - the other names in the question, with the Wikidata search;
//!    - the properties, with the Wikidata search for the words of the question,
//!      and a short list of common properties.
//! 2. The LLM writes the query. It can use only the linked items.
//! 3. The code checks the query before Wikidata runs it: the syntax, and the identifiers.
//!    If the query has an error, or Wikidata gives no results, the LLM gets the problem
//!    and writes the query again (two times at most).
//! 4. The LLM writes the answer with the class facts and the results from Wikidata.

use crate::error::Result;
use crate::graph::normalize;
use crate::i18n::Lang;
use crate::llm::Message;
use crate::qa::graph_first::detect_lang;
use crate::qa::sparql::extract_sparql;
use crate::qa::{ChatEngine, Mode, Trace, Turn};
use crate::wikidata::{check_query, is_pid, is_qid};
use std::collections::BTreeSet;
use std::time::Instant;

/// The number of corrections of the query, after the first query.
const MAX_CORRECTIONS: usize = 2;
/// The maximum number of names in the question that we search in Wikidata.
const MAX_NAMES: usize = 4;
/// The maximum number of words that we search as properties.
const MAX_PROPERTY_WORDS: usize = 5;
/// The longest text of class facts for the answer.
const MAX_FACTS_CHARS: usize = 12_000;

/// Properties that many questions about places need.
pub const COMMON_PROPERTIES: [(&str, &str); 10] = [
    ("P31", "instance of"),
    ("P17", "country"),
    ("P131", "located in the administrative territorial entity"),
    ("P30", "continent"),
    ("P36", "capital"),
    ("P1082", "population"),
    ("P2046", "area"),
    ("P2044", "elevation above sea level"),
    ("P571", "inception (date of foundation)"),
    ("P625", "coordinate location"),
];

/// Words that are not names and not properties.
const SKIP_WORDS: &[&str] = &[
    "who",
    "which",
    "what",
    "how",
    "where",
    "when",
    "why",
    "is",
    "are",
    "was",
    "were",
    "do",
    "does",
    "did",
    "the",
    "a",
    "an",
    "of",
    "in",
    "on",
    "and",
    "or",
    "with",
    "than",
    "more",
    "less",
    "many",
    "much",
    "have",
    "has",
    "born",
    "people",
    "person",
    "students",
    "student",
    "list",
    "tell",
    "give",
    "show",
    "me",
    "their",
    "quien",
    "quienes",
    "que",
    "cual",
    "cuales",
    "cuantos",
    "cuantas",
    "donde",
    "cuando",
    "como",
    "el",
    "la",
    "los",
    "las",
    "de",
    "del",
    "en",
    "y",
    "con",
    "nacio",
    "nacieron",
    "estudiantes",
];

/// The system prompt for the query.
pub const WIKIDATA_SPARQL_PROMPT: &str = r#"You write one SPARQL query for the Wikidata Query Service.

RULES
- Use ONLY the items in LINKED ITEMS (wd:Q...). Do not use other wd:Q identifiers.
- Use the properties in PROPERTIES (wdt:P...). Use wdt: for simple values.
- The prefixes wd:, wdt:, p:, ps:, pq:, wikibase:, bd:, rdfs:, schema: are known. Do not declare them.
- For the class places, use VALUES, for example: VALUES ?place { wd:Q2807 wd:Q8717 }
- To get names, add: SERVICE wikibase:label { bd:serviceParam wikibase:language "en,es". }
  Then ?placeLabel is the name of ?place.
- Add LIMIT 50.
- Write only the query in a ```sparql code block.

EXAMPLE
Question: Which students were born in a city with more than 1 million people?
LINKED ITEMS: wd:Q2807 = Madrid. Born there: Ana. | wd:Q8717 = Seville. Born there: Paco.
```sparql
SELECT ?place ?placeLabel ?population WHERE {
  VALUES ?place { wd:Q2807 wd:Q8717 }
  ?place wdt:P1082 ?population .
  FILTER(?population > 1000000)
  SERVICE wikibase:label { bd:serviceParam wikibase:language "en,es". }
} LIMIT 50
```"#;

/// The system prompt for the answer.
pub const WIKIDATA_ANSWER_PROMPT: &str = r#"You answer questions about a class of students, their families and their birth places.
You get the class facts, the linked Wikidata items, and the results of a Wikidata query.
Use only these facts. Join them: the linked items tell which people were born in which place.
If the facts do not give the answer, say so. Do not invent facts.
Answer in the language of the question. Write short and clear sentences."#;

/// The names and the properties that the code linked to Wikidata identifiers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Linked {
    /// One line for each item, for example `wd:Q2807 = Madrid. Born there: Ana.`
    pub items: Vec<String>,
    /// One line for each property, for example `wdt:P1082 = population`.
    pub properties: Vec<String>,
    /// The item identifiers, like `Q2807`. The query can use only these.
    pub ids: BTreeSet<String>,
}

impl Linked {
    /// The text for the LLM.
    pub fn to_prompt(&self) -> String {
        format!(
            "LINKED ITEMS\n{}\n\nPROPERTIES\n{}\n",
            self.items.join("\n"),
            self.properties.join("\n")
        )
    }
}

/// The groups of words with a capital letter, for example "South America" or "Andalucía".
/// The question words like "Who" are not names.
pub fn names_in(question: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    for word in question.split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '\'')) {
        let is_name =
            word.chars().next().is_some_and(char::is_uppercase) && !SKIP_WORDS.contains(&normalize(word).as_str());
        if is_name {
            current.push(word);
        } else if !current.is_empty() {
            names.push(current.join(" "));
            current.clear();
        }
    }
    if !current.is_empty() {
        names.push(current.join(" "));
    }
    names.dedup();
    names
}

/// The words of the question that can be properties, for example "population".
pub fn property_words(question: &str, names: &[String]) -> Vec<String> {
    let in_names: Vec<String> = names.iter().flat_map(|n| n.split(' ')).map(normalize).collect();
    let mut words = Vec::new();
    for word in question.split(|c: char| !c.is_alphanumeric()) {
        let w = normalize(word);
        if w.chars().count() >= 4
            && !w.chars().all(|c| c.is_ascii_digit())
            && !SKIP_WORDS.contains(&w.as_str())
            && !in_names.contains(&w)
            && !words.contains(&w)
        {
            words.push(w);
        }
    }
    words.truncate(MAX_PROPERTY_WORDS);
    words
}

/// Find the `wd:Q...` identifiers in a query that are not in the linked items.
pub fn unknown_ids(query: &str, linked: &Linked) -> Vec<String> {
    let mut unknown = Vec::new();
    for part in query.split("wd:").skip(1) {
        let id: String = part.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
        if is_qid(&id) && !linked.ids.contains(&id) && !unknown.contains(&id) {
            unknown.push(id);
        }
    }
    unknown
}

impl ChatEngine {
    /// Link the class places, the names and the property words to Wikidata identifiers.
    pub async fn link(&self, question: &str, lang: Lang) -> Result<Linked> {
        let mut linked = Linked::default();
        // 1. The birth places of the class, with the people born there.
        let table = self.graph.query(
            r#"SELECT ?place (SAMPLE(?l) AS ?label) (GROUP_CONCAT(DISTINCT ?name; separator=", ") AS ?names)
            WHERE { ?p kg:bornIn ?place ; kg:name ?name . OPTIONAL { ?place rdfs:label ?l FILTER(LANG(?l) = "en") } }
            GROUP BY ?place ORDER BY ?label"#,
        )?;
        for row in &table.rows {
            let Some(id) = row[0].strip_prefix("wd:").filter(|q| is_qid(q)) else {
                continue;
            };
            let label = if row[1].is_empty() { id } else { row[1].as_str() };
            linked.items.push(format!("wd:{id} = {label}. Born there: {}.", row[2]));
            linked.ids.insert(id.to_string());
        }
        // 2. The other names in the question. People of the class are not Wikidata items.
        let names: Vec<String> = names_in(question)
            .into_iter()
            .filter(|n| self.graph.persons_named(n).is_empty())
            .take(MAX_NAMES)
            .collect();
        for name in &names {
            if let Some(found) = self.resolve(name, lang).await
                && let Some(id) = found.qid
                && linked.ids.insert(id.clone())
            {
                linked
                    .items
                    .push(format!("wd:{id} = {} (from the question: {name})", found.label));
            }
        }
        // 3. The properties: the words of the question, then the common properties.
        let mut pids: BTreeSet<String> = BTreeSet::new();
        for word in property_words(question, &names) {
            for c in self.places.search_property(&word, lang).await.unwrap_or_default() {
                if is_pid(&c.qid) && pids.insert(c.qid.clone()) {
                    let about = if c.description.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", c.description)
                    };
                    linked.properties.push(format!("wdt:{} = {}{about}", c.qid, c.label));
                }
            }
        }
        for (pid, label) in COMMON_PROPERTIES {
            if pids.insert(pid.to_string()) {
                linked.properties.push(format!("wdt:{pid} = {label}"));
            }
        }
        Ok(linked)
    }

    /// Answer a question with a Wikidata query that the LLM writes. See the module documentation.
    pub(crate) async fn ask_wikidata(&self, history: &[Turn], question: &str) -> Result<Turn> {
        let started = Instant::now();
        let lang = detect_lang(question);
        let mut trace = Trace {
            llm: self.llm.name(),
            mode: Mode::Wikidata,
            ..Trace::default()
        };

        // Step 1: the code links the names.
        let step = Instant::now();
        let linked = self.link(question, lang).await?;
        trace.time(
            "Code links the names to Wikidata identifiers",
            step,
            format!("{} items, {} properties", linked.items.len(), linked.properties.len()),
        );
        trace.linked = linked.items.clone();
        trace.linked.extend(linked.properties.iter().cloned());

        // Steps 2 and 3: the LLM writes the query. The code checks it and Wikidata runs it.
        let mut messages = vec![Message::system(WIKIDATA_SPARQL_PROMPT)];
        if let Some(last) = history.last() {
            messages.push(Message::user(format!("Earlier question: {}", last.question)));
            messages.push(Message::assistant(last.answer.clone()));
        }
        messages.push(Message::user(format!("{}\nQuestion: {question}", linked.to_prompt())));
        for attempt in 0..=MAX_CORRECTIONS {
            let step = Instant::now();
            let reply = self.llm.chat(&messages).await?;
            let name = if attempt == 0 {
                "LLM writes the Wikidata query"
            } else {
                "LLM corrects the Wikidata query"
            };
            trace.time(name, step, reply.usage.summary());
            let problem = match extract_sparql(&reply.text) {
                None => "There is no SPARQL query in the answer.".to_string(),
                Some(query) => {
                    trace.sparql = Some(query.clone());
                    let unknown = unknown_ids(&query, &linked);
                    if let Err(e) = check_query(&query) {
                        format!("The query has a syntax error: {e}")
                    } else if !unknown.is_empty() {
                        let list: Vec<String> = unknown.iter().map(|q| format!("wd:{q}")).collect();
                        format!(
                            "The query uses identifiers that are not in LINKED ITEMS: {}. Use only the linked items.",
                            list.join(", ")
                        )
                    } else {
                        let step = Instant::now();
                        let result = self.wikidata("Wikidata method: the query of the LLM", &query).await;
                        let detail = match &result {
                            Ok(t) => format!("{} rows", t.rows.len()),
                            Err(e) => e.0.clone(),
                        };
                        trace.time("Wikidata runs the query", step, detail);
                        match result {
                            Ok(table) if !table.rows.is_empty() || attempt == MAX_CORRECTIONS => {
                                trace.table = Some(table);
                                break;
                            }
                            Ok(table) => {
                                trace.table = Some(table);
                                "The query gave no results. Check the properties, the direction of the triples and the filters.".to_string()
                            }
                            Err(e) => format!("Wikidata gave an error: {}", e.0),
                        }
                    }
                }
            };
            trace.errors.push(problem.clone());
            messages.push(Message::assistant(reply.text));
            messages.push(Message::user(format!("PROBLEM: {problem}\nWrite the corrected query.")));
        }

        // Step 4: the LLM writes the answer.
        let facts = self.graph.facts_text()?;
        let mut request = format!("QUESTION: {question}\n\n");
        if facts.len() <= MAX_FACTS_CHARS {
            request += &format!("CLASS FACTS\n{facts}\n\n");
        }
        request += &linked.to_prompt();
        match (&trace.sparql, &trace.table) {
            (Some(q), Some(t)) => {
                request += &format!("\nWIKIDATA QUERY\n{q}\nRESULTS\n{}\n", t.to_markdown());
            }
            _ => request += "\nWIKIDATA\nThe query did not work.\n",
        }
        request += "\nNow answer the QUESTION.";
        let step = Instant::now();
        let reply = self
            .llm
            .chat(&[Message::system(WIKIDATA_ANSWER_PROMPT), Message::user(request)])
            .await?;
        trace.time("LLM writes the answer", step, reply.usage.summary());
        trace.total_ms = started.elapsed().as_millis() as u64;
        Ok(Turn {
            question: question.to_string(),
            answer: reply.text.trim().to_string(),
            trace,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeLlm, FakeWikidata, fake_hierarchy, lima, madrid, seville};
    use crate::graph::FamilyGraph;
    use std::sync::Arc;

    fn engine(llm: Arc<FakeLlm>) -> ChatEngine {
        let g = FamilyGraph::in_memory().unwrap();
        for (name, place) in [("Ana", madrid()), ("Paco", seville()), ("Luis", lima())] {
            let id = g.add_student(name).unwrap();
            g.set_birth_place(&id, &place).unwrap();
        }
        g.add_hierarchy(&fake_hierarchy()).unwrap();
        ChatEngine::new(g, llm, Arc::new(FakeWikidata::default()))
    }

    const GOOD: &str = "```sparql\nSELECT ?place ?population WHERE { VALUES ?place { wd:Q2807 wd:Q8717 wd:Q2868 } ?place wdt:P1082 ?population . FILTER(?population > 1000000) } LIMIT 50\n```";

    #[test]
    fn we_find_the_names_and_the_property_words() {
        let q = "Who was born in South America or in Andalucía?";
        assert_eq!(names_in(q), ["South America", "Andalucía"]);
        let q = "¿Qué estudiantes nacieron en una ciudad con más población que Lima?";
        let names = names_in(q);
        assert_eq!(names, ["Lima"]);
        assert_eq!(property_words(q, &names), ["ciudad", "poblacion"]);
    }

    #[tokio::test]
    async fn the_code_links_the_places_the_names_and_the_properties() {
        let engine = engine(FakeLlm::new(&[]));
        let linked = engine
            .link(
                "Which students were born in a city with a bigger population than Peru?",
                Lang::En,
            )
            .await
            .unwrap();
        // The class places come first, in the order of their names.
        assert_eq!(
            linked.items,
            [
                "wd:Q2868 = Lima. Born there: Luis.",
                "wd:Q2807 = Madrid. Born there: Ana.",
                "wd:Q8717 = Seville. Born there: Paco.",
                "wd:Q419 = Peru (from the question: Peru)",
            ]
        );
        assert!(linked.ids.contains("Q419"));
        // The word "population" gives P1082 first. The common properties come after.
        assert_eq!(linked.properties[0], "wdt:P1082 = population");
        assert_eq!(
            linked.properties.iter().filter(|p| p.starts_with("wdt:P1082")).count(),
            1
        );
    }

    #[test]
    fn the_code_finds_invented_identifiers() {
        let mut linked = Linked::default();
        linked.ids.insert("Q2807".into());
        assert_eq!(
            unknown_ids("SELECT * WHERE { wd:Q2807 wdt:P17 wd:Q99 . wd:Q99 wdt:P1 ?x }", &linked),
            ["Q99"]
        );
    }

    #[tokio::test]
    async fn a_good_query_needs_two_llm_calls() {
        let llm = FakeLlm::new(&[GOOD, "Ana and Luis."]);
        let engine = engine(llm.clone());
        let turn = engine
            .ask_with(
                &[],
                "Which students were born in a city with more than 1 million people?",
                Mode::Wikidata,
            )
            .await
            .unwrap();
        assert_eq!(turn.answer, "Ana and Luis.");
        let table = turn.trace.table.clone().unwrap();
        assert_eq!(table.rows.len(), 3);
        assert!(turn.trace.errors.is_empty());
        let calls = llm.calls();
        assert!(calls[0][1].content.contains("wd:Q2807 = Madrid. Born there: Ana."));
        assert!(calls[0][1].content.contains("wdt:P1082 = population"));
        // The answer prompt has the class facts and the results.
        assert!(calls[1][1].content.contains("CLASS FACTS"));
        assert!(calls[1][1].content.contains("9700000"));
        let steps: Vec<&str> = turn.trace.timings.iter().map(|t| t.step.as_str()).collect();
        assert!(steps.contains(&"Code links the names to Wikidata identifiers"));
        assert!(steps.contains(&"Wikidata runs the query"));
    }

    #[tokio::test]
    async fn the_llm_corrects_invented_identifiers_and_syntax_errors() {
        let invented = "```sparql\nSELECT ?p WHERE { VALUES ?p { wd:Q1234567 } ?p wdt:P1082 ?n }\n```";
        let broken = "```sparql\nSELECT ?p WHERE { ?p wdt:P1082 }\n```";
        let llm = FakeLlm::new(&[invented, broken, GOOD, "Ana and Luis."]);
        let engine = engine(llm.clone());
        let turn = engine
            .ask_with(&[], "Born in a big city?", Mode::Wikidata)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Ana and Luis.");
        assert_eq!(turn.trace.errors.len(), 2);
        assert!(turn.trace.errors[0].contains("wd:Q1234567"), "{:?}", turn.trace.errors);
        assert!(turn.trace.errors[1].starts_with("The query has a syntax error"));
        let calls = llm.calls();
        assert!(
            calls[1]
                .last()
                .unwrap()
                .content
                .starts_with("PROBLEM: The query uses identifiers")
        );
        // Wikidata ran only the good query.
        let wikidata_runs = turn
            .trace
            .timings
            .iter()
            .filter(|t| t.step == "Wikidata runs the query")
            .count();
        assert_eq!(wikidata_runs, 1);
    }
}
