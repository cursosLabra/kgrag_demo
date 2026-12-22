//! The chat engine.
//!
//! For each question, the engine does these steps:
//!
//! 1. The LLM writes a SPARQL query for the class graph.
//! 2. The engine runs the query on the graph.
//!    If the query fails, the LLM gets the error and tries one more time.
//! 3. The engine gets facts from Wikidata about the places in the results.
//! 4. If the query gives no results, the engine adds all the facts of the
//!    class graph as text. This is a backup.
//! 5. The LLM writes the answer. It uses the results, the Wikidata facts
//!    and its own general knowledge.
//!
//! The engine keeps a `Trace` of each step. The web page shows it.

use crate::checks::{Check, Verdict, add_regions, check_all, report, split_claims};
use crate::error::Result;
use crate::graph::{FamilyGraph, Table};
use crate::llm::{Llm, Message, seconds};
use crate::wikidata::{Place, PlaceService, is_qid};
use futures::future::join_all;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The maximum number of earlier turns that we send to the LLM.
pub const MAX_HISTORY: usize = 6;
/// The maximum number of places that we look up in Wikidata for one answer.
pub const MAX_WIKIDATA_PLACES: usize = 6;
/// We send all the facts as a backup only if the text is not too long.
pub const MAX_BACKUP_CHARS: usize = 12_000;
/// In the fast mode, we send all the facts if the text is not too long.
pub const MAX_FACTS_MODE_CHARS: usize = 24_000;

/// The instructions for step 1: write a SPARQL query.
pub const SPARQL_PROMPT: &str = r#"You write SPARQL queries for a Knowledge Graph about a class of students and their families.
The questions can be in English or in Spanish.

The prefixes kg:, rdfs:, wd:, person: are already declared. Do not write PREFIX lines.

The data model:
- ?p a kg:Person .            Every person.
- ?p a kg:Student .           Only the students.
- ?p kg:name ?firstName .     The first name (a text). It can be missing.
- ?p kg:gender ?g .           The text "male" or "female".
- ?p kg:hasParent ?parent .   A father or a mother.
- ?p kg:hasSibling ?sibling . A brother or a sister.
- ?p kg:bornIn ?place .       The birth place. Places are Wikidata items, like wd:Q2807.
- ?place rdfs:label ?name .   The name of a place, in English (@en) and in Spanish (@es).
- ?place kg:country ?country . The country of a place. The country also has rdfs:label.
- ?place kg:locatedIn ?region . A larger place that contains the place: a province, a region, a country or a continent.

Family rules add these links. Use them. They are simpler than paths.
- ?p kg:hasFather ?f .  ?p kg:hasMother ?m .
- ?p kg:hasChild ?c .  ?p kg:hasSon ?c .  ?p kg:hasDaughter ?c .
- ?p kg:hasBrother ?b .  ?p kg:hasSister ?s .
- ?p kg:hasGrandparent ?g .  ?p kg:hasGrandfather ?g .  ?p kg:hasGrandmother ?g .
- ?p kg:hasGrandparentFatherSide ?g .  ?p kg:hasGrandparentMotherSide ?g .
- ?p kg:hasUncleOrAunt ?u .  ?p kg:hasUncle ?u .  ?p kg:hasAunt ?u .
- ?p kg:hasUncleOrAuntFatherSide ?u .  ?p kg:hasUncleOrAuntMotherSide ?u .
- ?p kg:hasCousin ?c .
- ?p kg:hasAncestor ?a .  ?p kg:hasDescendant ?d .   All generations.

Useful patterns:
- Born in a city, a region, a country or a continent: ?p kg:bornIn ?place . ?place (kg:country|kg:locatedIn)* ?where . (see Example 1)
- Compare names with no case: FILTER(LCASE(STR(?name)) = "madrid")

Rules:
- Write exactly one SELECT query in a ```sparql code block.
- Always select the names (kg:name, rdfs:label), not only the IRIs.
- Also select the place IRIs (like ?place), because we use them to get facts from Wikidata.
- Use DISTINCT.
- Most places are cities. Their regions and country are in kg:locatedIn and kg:country. Thus, for a place name, always use the pattern of Example 1.
- Use OPTIONAL for data that can be missing.
- If the question needs no data about the students or their families, write only the word NONE.

Example 1. This pattern works for a city, a region (like Andalusia), a country and a continent.
Question: Who was born in Spain?
```sparql
SELECT DISTINCT ?person ?name ?isStudent ?place ?placeName WHERE {
  ?person kg:bornIn ?place .
  ?place (kg:country|kg:locatedIn)* ?where .
  ?where rdfs:label ?whereName .
  FILTER(LCASE(STR(?whereName)) IN ("spain", "españa"))
  OPTIONAL { ?person kg:name ?name }
  OPTIONAL { ?place rdfs:label ?placeName FILTER(LANG(?placeName) = "en") }
  BIND(EXISTS { ?person a kg:Student } AS ?isStudent)
}
```

Example 2.
Question: ¿Qué estudiantes tienen un abuelo nacido en España?
```sparql
SELECT DISTINCT ?studentName ?grandfatherName ?place ?placeName WHERE {
  ?student a kg:Student ; kg:name ?studentName ; kg:hasGrandfather ?gf .
  ?gf kg:bornIn ?place .
  ?place (kg:country|kg:locatedIn)* ?country .
  ?country rdfs:label ?countryName .
  FILTER(LCASE(STR(?countryName)) IN ("spain", "españa"))
  OPTIONAL { ?gf kg:name ?grandfatherName }
  OPTIONAL { ?place rdfs:label ?placeName FILTER(LANG(?placeName) = "en") }
}
```

Example 3.
Question: How many students were born in each country?
```sparql
SELECT ?countryName (COUNT(DISTINCT ?s) AS ?students) WHERE {
  ?s a kg:Student ; kg:bornIn/kg:country? ?country .
  ?country a kg:Country ; rdfs:label ?countryName .
  FILTER(LANG(?countryName) = "en")
} GROUP BY ?countryName ORDER BY DESC(?students)
```

Example 4.
Question: Where were the mothers of the students born?
```sparql
SELECT DISTINCT ?studentName ?motherName ?place ?placeName WHERE {
  ?s a kg:Student ; kg:name ?studentName ; kg:hasMother ?m .
  OPTIONAL { ?m kg:name ?motherName }
  OPTIONAL { ?m kg:bornIn ?place . ?place rdfs:label ?placeName FILTER(LANG(?placeName) = "en") }
}
```

Example 5.
Question: What is the capital of France?
NONE
"#;

/// The instructions for step 5: write the answer.
pub const ANSWER_PROMPT: &str = r#"You are a friendly assistant in a classroom demo.
The demo shows how a Knowledge Graph and a Large Language Model work together.
You answer questions about a class of students and their families.

You get some of these sources:
- CLASS GRAPH: results of a SPARQL query on the class Knowledge Graph.
- WIKIDATA: facts about places from Wikidata.
- ALL CLASS FACTS: a backup list of all the facts in the class graph.
  At the end, PLACES gives the larger places (regions, countries, continents) that contain each birth place.

Rules:
- Answer in the same language as the question (English or Spanish).
- Use simple and short sentences.
- For facts about the students, use only the class sources. Do not invent students or relatives.
- If the class sources do not have the answer, say that the class graph does not have this information.
- You can add general knowledge, for example about a city. Then start that sentence with "General knowledge:" (or "Conocimiento general:" in Spanish).
- Do not show internal identifiers like person:p3 or wd:Q29.
"#;

/// The extra instructions for the verified mode. The LLM must list the facts that it uses.
pub const CLAIMS_PROMPT: &str = r#"
STRICT RULES (verified method):
- A person was born in a region only if PLACES shows that the birth place is in that region.
- Do not guess which region or country contains a place.
- After the answer, write a line with only the word CLAIMS.
- Then write each fact about birth places that the answer uses, one fact on each line, with this format:
  BORN | <first name> | <place, region, country or continent>
  IN | <place> | <larger place>
- Use the names as they are in the facts. Write no other text after the claims.

Example:
Paco was born in Seville. Seville is in Andalusia.
CLAIMS
BORN | Paco | Andalusia
IN | Seville | Andalusia
"#;

/// The message for the LLM when the code found wrong facts.
pub fn correction_request(report: &str) -> String {
    format!(
        "The code checked your claims with the class graph and with Wikidata:\n{report}\n\n\
Write the answer again. Remove all the WRONG facts. Do not add new facts.\n\
Use the same language as the question. After the answer, write CLAIMS and the claims again."
    )
}

/// How the chat finds the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The code finds the answer in the graph and in Wikidata, with fixed queries.
    /// The LLM only reads the question, if the code does not understand it.
    /// See the module `graph_qa`.
    #[default]
    Graph,
    /// Two LLM calls: the LLM writes a SPARQL query, then the LLM writes the answer.
    /// It also uses Wikidata. It shows how a Knowledge Graph and an LLM work together.
    Sparql,
    /// One LLM call: the LLM gets all the class facts as text. It is faster.
    /// It does not use SPARQL or Wikidata.
    Facts,
    /// Like `Facts`, but the code checks each fact of the answer with Wikidata.
    /// If a fact is wrong, the LLM writes the answer again.
    Verified,
    /// RAG: a vector search finds texts made from the graph. The LLM answers with them.
    /// See the module `rag`.
    Rag,
}

impl Mode {
    pub fn all() -> [Mode; 5] {
        [Mode::Graph, Mode::Sparql, Mode::Rag, Mode::Facts, Mode::Verified]
    }

    /// A short key for web forms.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Graph => "graph",
            Mode::Sparql => "sparql",
            Mode::Facts => "facts",
            Mode::Verified => "verified",
            Mode::Rag => "rag",
        }
    }

    /// The name for people.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Graph => "Graph first: the code finds the answer in the graph and Wikidata (0 or 1 LLM calls)",
            Mode::Sparql => "Knowledge graph: the LLM writes SPARQL + Wikidata (2 LLM calls)",
            Mode::Facts => "Fast: all facts as text (1 LLM call)",
            Mode::Verified => "Strict: facts as text, then check the facts with Wikidata (1 or 2 LLM calls)",
            Mode::Rag => "RAG: a vector search finds texts made from the graph (1 LLM call)",
        }
    }

    /// Find the mode with this key. An unknown key gives the graph-first mode.
    pub fn from_key(key: &str) -> Mode {
        Mode::all().into_iter().find(|m| m.key() == key).unwrap_or_default()
    }
}

/// A short count of the checks, for example "3 claims: 2 verified, 1 wrong".
pub fn check_summary(checks: &[Check]) -> String {
    let count = |v: Verdict| checks.iter().filter(|c| c.verdict == v).count();
    format!(
        "{} claims: {} verified, {} wrong, {} cannot check",
        checks.len(),
        count(Verdict::Verified),
        count(Verdict::Wrong),
        count(Verdict::Unknown)
    )
}

/// The time of one step.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Timing {
    /// What the step did, for example "LLM writes the SPARQL query".
    pub step: String,
    /// The time of the step, in milliseconds.
    pub ms: u64,
    /// More data, for example the number of tokens.
    pub detail: String,
}

/// The record of the steps for one question.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Trace {
    /// The SPARQL query that we ran (the last one, if there was a retry).
    pub sparql: Option<String>,
    /// The results of the query.
    pub table: Option<Table>,
    /// Errors from the query steps.
    pub errors: Vec<String>,
    /// The facts from Wikidata, one fact on each line.
    pub wikidata: Vec<String>,
    /// `true` if we sent all the class facts as a backup.
    pub used_backup: bool,
    /// The name of the LLM.
    pub llm: String,
    /// The time of each step, in order.
    pub timings: Vec<Timing>,
    /// The time of all the steps, in milliseconds.
    pub total_ms: u64,
    /// How the chat found the answer.
    pub mode: Mode,
    /// The checks of the facts in the answer (verified mode only).
    pub checks: Vec<Check>,
    /// `true` if the LLM wrote the answer again because some facts were wrong.
    pub corrected: bool,
    /// The first answer, before the correction.
    pub first_answer: Option<String>,
    /// What the question asks, and who understood it: the code or the LLM (graph-first mode).
    pub understood: Option<String>,
    /// The question as JSON (graph-first mode). The LLM sees it for the next questions.
    pub intent_json: Option<String>,
    /// The texts that the vector search found, with their similarity (RAG mode).
    pub retrieved: Vec<(f32, String)>,
}

impl Trace {
    pub(crate) fn time(&mut self, step: &str, started: Instant, detail: impl Into<String>) {
        self.timings.push(Timing {
            step: step.to_string(),
            ms: started.elapsed().as_millis() as u64,
            detail: detail.into(),
        });
    }

    /// The time of all the LLM calls, in milliseconds.
    pub fn llm_ms(&self) -> u64 {
        self.timings
            .iter()
            .filter(|t| t.step.starts_with("LLM"))
            .map(|t| t.ms)
            .sum()
    }
}

/// One question and its answer.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Turn {
    pub question: String,
    pub answer: String,
    pub trace: Trace,
}

/// Get the SPARQL query from the text of the LLM.
/// Return `None` if the LLM wrote `NONE` or wrote no query.
pub fn extract_sparql(text: &str) -> Option<String> {
    // First, look for a code block.
    if let Some(start) = text.find("```") {
        let after = &text[start + 3..];
        let body_start = after.find('\n').map(|i| i + 1).unwrap_or(0);
        let body = &after[body_start..];
        let end = body.find("```").unwrap_or(body.len());
        let query = body[..end].trim();
        if looks_like_query(query) {
            return Some(query.to_string());
        }
    }
    // Then, look for a query with no code block.
    let upper = text.to_uppercase();
    let start = ["PREFIX", "SELECT", "ASK"].iter().filter_map(|k| upper.find(k)).min()?;
    let query = text[start..].trim();
    looks_like_query(query).then(|| query.to_string())
}

fn looks_like_query(text: &str) -> bool {
    let upper = text.to_uppercase();
    (upper.contains("SELECT") || upper.contains("ASK")) && text.contains('{')
}

/// Find the Wikidata identifiers (like `wd:Q2807`) in a table.
pub fn wikidata_ids(table: &Table) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for cell in table.rows.iter().flatten() {
        if let Some(qid) = cell.strip_prefix("wd:").filter(|q| is_qid(q))
            && !ids.iter().any(|i| i == qid)
        {
            ids.push(qid.to_string());
        }
    }
    ids
}

/// The chat engine. See the module documentation.
pub struct ChatEngine {
    pub graph: FamilyGraph,
    pub llm: Arc<dyn Llm>,
    pub places: Arc<dyn PlaceService>,
    /// The places that we already got from Wikidata. Place facts change slowly.
    cache: Mutex<HashMap<String, Place>>,
    /// The birth places that we already asked Wikidata about, for their regions.
    regions_tried: tokio::sync::Mutex<HashSet<String>>,
    /// The vector index of the RAG method. `None` if there is no embedding model.
    pub rag: Option<crate::rag::VectorIndex>,
}

impl ChatEngine {
    pub fn new(graph: FamilyGraph, llm: Arc<dyn Llm>, places: Arc<dyn PlaceService>) -> Self {
        ChatEngine {
            graph,
            llm,
            places,
            cache: Mutex::new(HashMap::new()),
            regions_tried: tokio::sync::Mutex::new(HashSet::new()),
            rag: None,
        }
    }

    /// Use the RAG method with this embedding model. `index_file` keeps the vectors.
    pub fn with_rag(
        mut self,
        embedder: Arc<dyn crate::embed::Embedder>,
        index_file: Option<std::path::PathBuf>,
    ) -> Self {
        self.rag = Some(crate::rag::VectorIndex::new(embedder, index_file));
        self
    }

    /// Answer a question with the default mode (graph first). `history` has the earlier turns.
    pub async fn ask(&self, history: &[Turn], question: &str) -> Result<Turn> {
        self.ask_with(history, question, Mode::default()).await
    }

    /// Answer a question with the given mode.
    pub async fn ask_with(&self, history: &[Turn], question: &str, mode: Mode) -> Result<Turn> {
        let started = Instant::now();
        let regions = self.regions_step().await;
        let mut turn = match mode {
            Mode::Facts | Mode::Verified => {
                let facts = self.graph.facts_text()?;
                if facts.len() > MAX_FACTS_MODE_CHARS {
                    // There are too many facts for one prompt. We use the SPARQL mode.
                    self.ask_with_sparql(history, question).await?
                } else if mode == Mode::Verified {
                    self.ask_verified(history, question, facts).await?
                } else {
                    self.ask_with_facts(history, question, facts).await?
                }
            }
            Mode::Sparql => self.ask_with_sparql(history, question).await?,
            Mode::Graph => self.ask_graph_first(history, question).await?,
            Mode::Rag => self.ask_rag(history, question).await?,
        };
        if let Some(timing) = regions {
            turn.trace.timings.insert(0, timing);
            turn.trace.total_ms = started.elapsed().as_millis() as u64;
        }
        Ok(turn)
    }

    /// Get from Wikidata the regions of new birth places, one time for each place.
    /// Return a timing only if we asked Wikidata.
    async fn regions_step(&self) -> Option<Timing> {
        // We keep the lock during the Wikidata call.
        // Thus a second question at the same time waits, and then it sees the regions.
        let mut tried = self.regions_tried.lock().await;
        let missing: Vec<String> = self
            .graph
            .birth_places_without_hierarchy()
            .into_iter()
            .filter(|q| !tried.contains(q))
            .collect();
        if missing.is_empty() {
            return None;
        }
        tried.extend(missing.iter().cloned());
        let started = Instant::now();
        let detail = match add_regions(&self.graph, self.places.as_ref(), &missing).await {
            Ok(()) => format!("{} new birth places", missing.len()),
            Err(e) => format!("failed: {e}"),
        };
        Some(Timing {
            step: "Wikidata gives the regions of the birth places".into(),
            ms: started.elapsed().as_millis() as u64,
            detail,
        })
    }

    /// The verified mode. The LLM answers with all the facts and lists its claims.
    /// The code checks the claims with the graph and with Wikidata.
    /// If a claim is wrong, the LLM writes the answer again.
    async fn ask_verified(&self, history: &[Turn], question: &str, facts: String) -> Result<Turn> {
        let started = Instant::now();
        let recent = &history[history.len().saturating_sub(MAX_HISTORY)..];
        let mut trace = Trace {
            llm: self.llm.name(),
            mode: Mode::Verified,
            used_backup: true,
            ..Trace::default()
        };
        trace.time(
            "Graph gives all facts as text",
            started,
            format!("{} characters", facts.len()),
        );
        let mut messages = vec![Message::system(format!(
            "{}{CLAIMS_PROMPT}",
            facts_system_prompt(&facts)
        ))];
        for turn in recent {
            messages.push(Message::user(turn.question.clone()));
            messages.push(Message::assistant(turn.answer.clone()));
        }
        messages.push(Message::user(question));

        let step = Instant::now();
        let reply = self.llm.chat(&messages).await?;
        trace.time("LLM writes the answer and its claims", step, reply.usage.summary());
        let (mut answer, claims) = split_claims(&reply.text);

        let step = Instant::now();
        trace.checks = check_all(&self.graph, self.places.as_ref(), &claims).await;
        trace.time(
            "Code checks the claims with Wikidata",
            step,
            check_summary(&trace.checks),
        );

        if trace.checks.iter().any(|c| c.verdict == Verdict::Wrong) {
            messages.push(Message::assistant(reply.text.clone()));
            messages.push(Message::user(correction_request(&report(&trace.checks))));
            let step = Instant::now();
            let fixed = self.llm.chat(&messages).await?;
            trace.time("LLM corrects the answer", step, fixed.usage.summary());
            let (new_answer, new_claims) = split_claims(&fixed.text);
            trace.first_answer = Some(answer);
            trace.corrected = true;
            answer = new_answer;
            // We check the new claims too. The page shows the result.
            let step = Instant::now();
            trace.checks = check_all(&self.graph, self.places.as_ref(), &new_claims).await;
            trace.time("Code checks the new claims", step, check_summary(&trace.checks));
        }
        if trace.checks.iter().any(|c| c.verdict == Verdict::Wrong) {
            answer += "\n\n⚠ Some facts in this answer are still wrong. See the checks.";
        }
        trace.total_ms = started.elapsed().as_millis() as u64;
        Ok(Turn {
            question: question.to_string(),
            answer,
            trace,
        })
    }

    /// The fast mode: one LLM call with all the facts.
    /// The facts are in the system message, at the start of the prompt.
    /// Ollama keeps the start of the last prompt in a cache. Thus, for the next
    /// question, the LLM reads only the new part. This is much faster.
    async fn ask_with_facts(&self, history: &[Turn], question: &str, facts: String) -> Result<Turn> {
        let started = Instant::now();
        let recent = &history[history.len().saturating_sub(MAX_HISTORY)..];
        let mut trace = Trace {
            llm: self.llm.name(),
            mode: Mode::Facts,
            used_backup: true,
            ..Trace::default()
        };
        trace.time(
            "Graph gives all facts as text",
            started,
            format!("{} characters", facts.len()),
        );
        let mut messages = vec![Message::system(facts_system_prompt(&facts))];
        for turn in recent {
            messages.push(Message::user(turn.question.clone()));
            messages.push(Message::assistant(turn.answer.clone()));
        }
        messages.push(Message::user(question));
        let step_start = Instant::now();
        let reply = self.llm.chat(&messages).await?;
        trace.time("LLM writes the answer", step_start, reply.usage.summary());
        trace.total_ms = started.elapsed().as_millis() as u64;
        Ok(Turn {
            question: question.to_string(),
            answer: reply.text.trim().to_string(),
            trace,
        })
    }

    /// Load the model and read the start of the prompts before the first question.
    /// Only Ollama does something. Return a text for the console.
    pub async fn warm_up(&self) -> Result<String> {
        let started = Instant::now();
        let sparql = self
            .llm
            .warm_up(&[
                Message::system(SPARQL_PROMPT),
                Message::user("Question: Who is in the class?"),
            ])
            .await?;
        let facts = self.graph.facts_text()?;
        self.llm
            .warm_up(&[Message::system(facts_system_prompt(&facts)), Message::user("Hello")])
            .await?;
        let load = sparql.load_ms.map(seconds).unwrap_or_else(|| "?".into());
        Ok(format!(
            "LLM warm-up done in {} (model load {load}).",
            seconds(started.elapsed().as_millis() as u64)
        ))
    }

    /// The SPARQL mode. See the module documentation.
    pub(crate) async fn ask_with_sparql(&self, history: &[Turn], question: &str) -> Result<Turn> {
        let started = Instant::now();
        let recent = &history[history.len().saturating_sub(MAX_HISTORY)..];
        let mut trace = Trace {
            llm: self.llm.name(),
            mode: Mode::Sparql,
            ..Trace::default()
        };

        // Steps 1 and 2: write and run a SPARQL query.
        self.query_step(recent, question, &mut trace).await?;

        // Step 3: get facts from Wikidata.
        let ids = trace.table.as_ref().map(wikidata_ids).unwrap_or_default();
        if !ids.is_empty() {
            self.wikidata_step(&ids[..ids.len().min(MAX_WIKIDATA_PLACES)], &mut trace)
                .await;
        }

        // Step 4: the backup.
        let no_rows = trace.table.as_ref().is_none_or(|t| t.rows.is_empty());
        let mut backup = String::new();
        if no_rows {
            let step_start = Instant::now();
            let facts = self.graph.facts_text()?;
            if !facts.is_empty() && facts.len() <= MAX_BACKUP_CHARS {
                trace.time(
                    "Graph gives all facts as text",
                    step_start,
                    format!("{} characters", facts.len()),
                );
                backup = facts;
                trace.used_backup = true;
            }
        }

        // Step 5: write the answer.
        let mut messages = vec![Message::system(ANSWER_PROMPT)];
        for turn in recent {
            messages.push(Message::user(turn.question.clone()));
            messages.push(Message::assistant(turn.answer.clone()));
        }
        messages.push(Message::user(answer_request(question, &trace, &backup)));
        let step_start = Instant::now();
        let reply = self.llm.chat(&messages).await?;
        trace.time("LLM writes the answer", step_start, reply.usage.summary());
        trace.total_ms = started.elapsed().as_millis() as u64;
        Ok(Turn {
            question: question.to_string(),
            answer: reply.text.trim().to_string(),
            trace,
        })
    }

    async fn query_step(&self, recent: &[Turn], question: &str, trace: &mut Trace) -> Result<()> {
        let mut messages = vec![Message::system(SPARQL_PROMPT)];
        // The earlier questions help with questions like "And their mothers?".
        for turn in recent {
            messages.push(Message::user(format!("Question: {}", turn.question)));
            let earlier = match &turn.trace.sparql {
                Some(q) => format!("```sparql\n{q}\n```"),
                None => "NONE".to_string(),
            };
            messages.push(Message::assistant(earlier));
        }
        messages.push(Message::user(format!("Question: {question}")));

        // We try two times. The second time, the LLM sees the error.
        for attempt in 0..2 {
            let step_start = Instant::now();
            let reply = self.llm.chat(&messages).await?;
            let step = if attempt == 0 {
                "LLM writes the SPARQL query"
            } else {
                "LLM corrects the SPARQL query"
            };
            trace.time(step, step_start, reply.usage.summary());
            let Some(query) = extract_sparql(&reply.text) else {
                return Ok(());
            };
            trace.sparql = Some(query.clone());
            let step_start = Instant::now();
            let source = if attempt == 0 {
                "Chat: the query of the LLM"
            } else {
                "Chat: the corrected query of the LLM"
            };
            match self.graph.query_logged(source, &query) {
                Ok(table) => {
                    trace.time(
                        "Oxigraph runs the query",
                        step_start,
                        format!("{} rows", table.rows.len()),
                    );
                    trace.table = Some(table);
                    return Ok(());
                }
                Err(e) => {
                    trace.time("Oxigraph runs the query", step_start, "error");
                    trace.errors.push(format!("SPARQL error: {e}"));
                    messages.push(Message::assistant(reply.text));
                    messages.push(Message::user(format!(
                        "The query failed with this error:\n{e}\nWrite a correct query in a ```sparql code block."
                    )));
                }
            }
        }
        Ok(())
    }

    /// Get the facts about the places. We use the cache first.
    /// We ask Wikidata about all the other places at the same time.
    async fn wikidata_step(&self, ids: &[String], trace: &mut Trace) {
        let step_start = Instant::now();
        let cached: HashMap<String, Place> = {
            let cache = self.cache.lock().expect("the cache lock must work");
            ids.iter()
                .filter_map(|id| Some((id.clone(), cache.get(id)?.clone())))
                .collect()
        };
        let missing: Vec<&String> = ids.iter().filter(|id| !cached.contains_key(*id)).collect();
        let fetched = join_all(missing.iter().map(|id| self.places.place(id))).await;

        let mut failed = 0;
        {
            let mut cache = self.cache.lock().expect("the cache lock must work");
            for (id, result) in missing.iter().zip(fetched) {
                match result {
                    Ok(place) => {
                        cache.insert((*id).clone(), place);
                    }
                    Err(e) => {
                        // Usually all calls fail for the same reason. One message is sufficient.
                        if failed == 0 {
                            trace.errors.push(format!("Wikidata {id}: {e}"));
                        }
                        failed += 1;
                    }
                }
            }
            for id in ids {
                if let Some(place) = cache.get(id) {
                    trace.wikidata.push(place_fact(place));
                }
            }
        }
        let mut detail = format!(
            "{} places: {} from the cache, {} from Wikidata",
            ids.len(),
            cached.len(),
            missing.len() - failed
        );
        if failed > 0 {
            detail += &format!(", {failed} failed");
        }
        trace.time("Wikidata gives facts about places", step_start, detail);
    }
}

/// One line of facts about a place from Wikidata.
pub fn place_fact(place: &Place) -> String {
    let mut fact = format!("wd:{} = {}", place.qid().unwrap_or("?"), place.label);
    if let Some(es) = place.label_es.as_ref().filter(|es| **es != place.label) {
        fact += &format!(" (Spanish: {es})");
    }
    if let Some(d) = &place.description {
        fact += &format!(". Description: {d}");
    }
    if let Some(c) = &place.country {
        fact += &format!(". Country: {}", c.label);
    }
    if let Some(p) = place.population {
        fact += &format!(". Population: {p}");
    }
    fact + "."
}

/// The system message of the fast mode: the answer rules and all the class facts.
pub fn facts_system_prompt(facts: &str) -> String {
    format!("{ANSWER_PROMPT}\nALL CLASS FACTS\n{facts}")
}

/// The text with the question and all the sources for step 5.
fn answer_request(question: &str, trace: &Trace, backup: &str) -> String {
    let mut text = format!("QUESTION: {question}\n\n");
    match (&trace.sparql, &trace.table) {
        (Some(query), Some(table)) => {
            text += &format!("CLASS GRAPH\nQuery:\n{query}\nResults:\n{}\n", table.to_markdown());
        }
        (Some(_), None) => text += "CLASS GRAPH\nThe query did not work.\n\n",
        (None, _) => text += "CLASS GRAPH\nNo query. The question does not need class data.\n\n",
    }
    if !trace.wikidata.is_empty() {
        text += &format!("WIKIDATA\n{}\n\n", trace.wikidata.join("\n"));
    }
    if !backup.is_empty() {
        text += &format!("ALL CLASS FACTS\n{backup}\n");
    }
    text + "Now answer the QUESTION."
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeLlm, FakeWikidata, madrid};
    use crate::relation::{Gender, Kind, Relation, Side};
    use crate::wikidata::{Place, WD_ENTITY};

    fn class_graph() -> FamilyGraph {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.add_student("Luis").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let paco = g
            .add_relative(
                &ana,
                Relation::new(Kind::Grandparent(Side::Father), Gender::Male),
                Some("Paco"),
            )
            .unwrap();
        g.set_birth_place(&paco, &madrid()).unwrap();
        g
    }

    fn engine(llm: Arc<FakeLlm>) -> ChatEngine {
        ChatEngine::new(class_graph(), llm, Arc::new(FakeWikidata::default()))
    }

    const GOOD_QUERY: &str = "```sparql\nSELECT ?name ?place WHERE { ?s kg:name ?name ; kg:bornIn ?place }\n```";

    #[test]
    fn we_extract_a_query_from_a_code_block() {
        let text = "Here it is:\n```sparql\nSELECT ?x WHERE { ?x ?p ?o }\n```\nBye";
        assert_eq!(extract_sparql(text).unwrap(), "SELECT ?x WHERE { ?x ?p ?o }");
    }

    #[test]
    fn we_extract_a_query_with_no_code_block() {
        let text = "The query is SELECT ?x WHERE { ?x ?p ?o }";
        assert_eq!(extract_sparql(text).unwrap(), "SELECT ?x WHERE { ?x ?p ?o }");
    }

    #[test]
    fn none_gives_no_query() {
        assert_eq!(extract_sparql("NONE"), None);
        assert_eq!(extract_sparql("I do not know."), None);
    }

    #[test]
    fn we_find_wikidata_ids_once() {
        let table = Table {
            columns: vec!["a".into(), "b".into()],
            rows: vec![vec!["wd:Q1".into(), "x".into()], vec!["wd:Q1".into(), "wd:Q22".into()]],
        };
        assert_eq!(wikidata_ids(&table), ["Q1", "Q22"]);
    }

    #[test]
    fn a_place_fact_is_one_line() {
        let place = Place {
            iri: format!("{WD_ENTITY}Q90"),
            label: "Paris".into(),
            label_es: Some("París".into()),
            population: Some(2),
            ..Default::default()
        };
        assert_eq!(place_fact(&place), "wd:Q90 = Paris (Spanish: París). Population: 2.");
    }

    #[tokio::test]
    async fn when_wikidata_fails_we_report_it_one_time() {
        let graph = FamilyGraph::in_memory().unwrap();
        for (name, qid) in [("Ana", "Q90"), ("Luis", "Q220")] {
            let id = graph.add_student(name).unwrap();
            let place = Place {
                iri: format!("{WD_ENTITY}{qid}"),
                label: qid.into(),
                ..Default::default()
            };
            graph.set_birth_place(&id, &place).unwrap();
        }
        let llm = FakeLlm::new(&[GOOD_QUERY, "Answer"]);
        let engine = ChatEngine::new(graph, llm, Arc::new(FakeWikidata::default()));
        let turn = engine.ask_with(&[], "Who?", Mode::Sparql).await.unwrap();
        assert_eq!(turn.trace.table.as_ref().unwrap().rows.len(), 2);
        assert_eq!(turn.trace.errors.len(), 1);
        assert!(turn.trace.wikidata.is_empty());
    }

    #[tokio::test]
    async fn the_fast_mode_uses_one_llm_call_with_all_the_facts() {
        let llm = FakeLlm::new(&["Ana and Paco."]);
        let wikidata = Arc::new(FakeWikidata::default());
        let engine = ChatEngine::new(class_graph(), llm.clone(), wikidata.clone());
        let turn = engine
            .ask_with(&[], "Who was born in Madrid?", Mode::Facts)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Ana and Paco.");
        assert_eq!(turn.trace.mode, Mode::Facts);
        assert_eq!(turn.trace.sparql, None);
        let calls = llm.calls();
        assert_eq!(calls.len(), 1);
        assert!(calls[0][0].content.starts_with(ANSWER_PROMPT));
        assert!(calls[0][0].content.contains("Grandfather (father side) of Ana: Paco"));
        assert_eq!(calls[0].last().unwrap().content, "Who was born in Madrid?");
        assert_eq!(wikidata.place_calls.load(std::sync::atomic::Ordering::SeqCst), 0);
        let steps: Vec<&str> = turn.trace.timings.iter().map(|t| t.step.as_str()).collect();
        assert_eq!(
            steps,
            [
                "Wikidata gives the regions of the birth places",
                "Graph gives all facts as text",
                "LLM writes the answer"
            ]
        );
        // The next question does not ask Wikidata again.
        let turn = engine.ask_with(&[], "Again", Mode::Facts).await;
        assert!(turn.is_err(), "the fake LLM has no more replies");
        assert_eq!(wikidata.hierarchy_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn two_questions_at_the_same_time_both_see_the_regions() {
        let llm = FakeLlm::new(&["A1", "A2"]);
        let wikidata = Arc::new(FakeWikidata::default());
        let engine = ChatEngine::new(class_graph(), llm.clone(), wikidata.clone());
        let (a, b) = tokio::join!(
            engine.ask_with(&[], "Q1", Mode::Facts),
            engine.ask_with(&[], "Q2", Mode::Facts)
        );
        a.unwrap();
        b.unwrap();
        for call in llm.calls() {
            assert!(call[0].content.contains("is in: Community of Madrid"));
        }
        assert_eq!(wikidata.hierarchy_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_region_lookup_is_not_repeated() {
        let llm = FakeLlm::new(&["A1", "A2"]);
        let engine = ChatEngine::new(class_graph(), llm, Arc::new(crate::wikidata::NoPlaces));
        let first = engine.ask_with(&[], "Q1", Mode::Facts).await.unwrap();
        assert!(first.trace.timings[0].detail.starts_with("failed"));
        let second = engine.ask_with(&[], "Q2", Mode::Facts).await.unwrap();
        assert_eq!(second.trace.timings[0].step, "Graph gives all facts as text");
    }

    #[tokio::test]
    async fn the_fast_mode_keeps_the_start_of_the_prompt_the_same() {
        let llm = FakeLlm::new(&["A1", "A2"]);
        let engine = ChatEngine::new(class_graph(), llm.clone(), Arc::new(FakeWikidata::default()));
        let first = engine.ask_with(&[], "Q1", Mode::Facts).await.unwrap();
        engine.ask_with(&[first], "Q2", Mode::Facts).await.unwrap();
        let calls = llm.calls();
        // The same system message lets Ollama use its prompt cache.
        assert_eq!(calls[0][0], calls[1][0]);
        assert_eq!(calls[1][1].content, "Q1");
        assert_eq!(calls[1][2].content, "A1");
    }

    #[test]
    fn mode_keys_go_both_ways() {
        for mode in Mode::all() {
            assert_eq!(Mode::from_key(mode.key()), mode);
        }
        assert_eq!(Mode::from_key("x"), Mode::Graph);
    }

    #[tokio::test]
    async fn the_trace_has_the_time_of_each_step() {
        let llm = FakeLlm::new(&[GOOD_QUERY, "Answer"]);
        let turn = engine(llm).ask_with(&[], "Who?", Mode::Sparql).await.unwrap();
        let steps: Vec<&str> = turn.trace.timings.iter().map(|t| t.step.as_str()).collect();
        assert_eq!(
            steps,
            [
                "Wikidata gives the regions of the birth places",
                "LLM writes the SPARQL query",
                "Oxigraph runs the query",
                "Wikidata gives facts about places",
                "LLM writes the answer"
            ]
        );
        assert_eq!(turn.trace.timings[2].detail, "2 rows");
        assert_eq!(
            turn.trace.timings[3].detail,
            "1 places: 0 from the cache, 1 from Wikidata"
        );
        let sum: u64 = turn.trace.timings.iter().map(|t| t.ms).sum();
        assert!(turn.trace.total_ms >= sum);
    }

    #[tokio::test]
    async fn the_second_question_uses_the_wikidata_cache() {
        let llm = FakeLlm::new(&[GOOD_QUERY, "Answer 1", GOOD_QUERY, "Answer 2"]);
        let wikidata = Arc::new(FakeWikidata::default());
        let engine = ChatEngine::new(class_graph(), llm, wikidata.clone());
        engine.ask_with(&[], "Who?", Mode::Sparql).await.unwrap();
        let turn = engine.ask_with(&[], "Who again?", Mode::Sparql).await.unwrap();
        assert_eq!(wikidata.place_calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert_eq!(turn.trace.wikidata.len(), 1);
        assert_eq!(
            turn.trace.timings[2].detail,
            "1 places: 1 from the cache, 0 from Wikidata"
        );
    }

    #[tokio::test]
    async fn the_answer_uses_the_graph_and_wikidata() {
        let llm = FakeLlm::new(&[GOOD_QUERY, "Ana was born in Madrid."]);
        let turn = engine(llm.clone())
            .ask_with(&[], "Who was born in Madrid?", Mode::Sparql)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Ana was born in Madrid.");
        let rows = &turn.trace.table.as_ref().unwrap().rows;
        assert!(rows.contains(&vec!["Ana".to_string(), "wd:Q2807".to_string()]));
        // Two rows have Madrid. We ask Wikidata only one time.
        assert_eq!(turn.trace.wikidata.len(), 1);
        assert!(!turn.trace.used_backup);
        let calls = llm.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0][0].content, SPARQL_PROMPT);
        let request = calls[1].last().unwrap().content.clone();
        assert!(request.contains("QUESTION: Who was born in Madrid?"));
        assert!(request.contains("| Ana | wd:Q2807 |"));
        assert!(request.contains("Description: capital of Spain. Country: Spain. Population: 3000000."));
    }

    /// The examples in the prompt teach the LLM. They must be correct.
    #[test]
    fn the_example_queries_in_the_prompt_work() {
        let graph = class_graph();
        let blocks: Vec<&str> = SPARQL_PROMPT.split("```sparql\n").skip(1).collect();
        assert_eq!(blocks.len(), 4);
        let mut row_counts = Vec::new();
        for block in blocks {
            let query = extract_sparql(&format!("```sparql\n{block}")).unwrap();
            let table = graph.query(&query).unwrap_or_else(|e| panic!("{e}\n{query}"));
            row_counts.push(table.rows.len());
        }
        // Spain: Ana and Paco. Grandfather in Spain: Ana. Countries: Spain. Mothers: none.
        assert_eq!(row_counts, [2, 1, 1, 0]);
    }

    #[tokio::test]
    async fn a_bad_query_gets_one_more_try() {
        let llm = FakeLlm::new(&["```sparql\nSELECT ?x WHERE { ?x kg:nope }\n```", GOOD_QUERY, "Answer"]);
        let turn = engine(llm.clone()).ask_with(&[], "Who?", Mode::Sparql).await.unwrap();
        assert_eq!(turn.trace.errors.len(), 1);
        assert!(turn.trace.table.is_some());
        let second_try = &llm.calls()[1];
        assert!(second_try.last().unwrap().content.contains("The query failed"));
    }

    #[tokio::test]
    async fn two_bad_queries_use_the_backup_facts() {
        let bad = "```sparql\nSELECT ?x WHERE { ?x kg:nope }\n```";
        let llm = FakeLlm::new(&[bad, bad, "Answer"]);
        let turn = engine(llm.clone()).ask_with(&[], "Who?", Mode::Sparql).await.unwrap();
        assert_eq!(turn.trace.errors.len(), 2);
        assert!(turn.trace.used_backup);
        let request = llm.calls()[2].last().unwrap().content.clone();
        assert!(request.contains("The query did not work."));
        assert!(request.contains("ALL CLASS FACTS"));
        assert!(request.contains("Grandfather (father side) of Ana: Paco"));
    }

    #[tokio::test]
    async fn a_general_question_needs_no_query() {
        let llm = FakeLlm::new(&["NONE", "Paris."]);
        let turn = engine(llm.clone())
            .ask_with(&[], "What is the capital of France?", Mode::Sparql)
            .await
            .unwrap();
        assert_eq!(turn.trace.sparql, None);
        assert_eq!(turn.answer, "Paris.");
        assert!(llm.calls()[1].last().unwrap().content.contains("No query."));
    }

    #[tokio::test]
    async fn the_history_goes_to_the_llm() {
        let earlier = Turn {
            question: "Who was born in Madrid?".into(),
            answer: "Ana.".into(),
            trace: Trace {
                sparql: Some("SELECT * WHERE { ?s ?p ?o }".into()),
                ..Default::default()
            },
        };
        let llm = FakeLlm::new(&[GOOD_QUERY, "Her grandfather is Paco."]);
        engine(llm.clone())
            .ask_with(&[earlier], "And her grandfather?", Mode::Sparql)
            .await
            .unwrap();
        let calls = llm.calls();
        assert_eq!(calls[0][1].content, "Question: Who was born in Madrid?");
        assert!(calls[0][2].content.contains("SELECT * WHERE"));
        assert_eq!(calls[1][1].content, "Who was born in Madrid?");
        assert_eq!(calls[1][2].content, "Ana.");
    }

    #[tokio::test]
    async fn an_llm_error_is_an_error() {
        let llm = FakeLlm::new(&[]);
        assert!(engine(llm).ask_with(&[], "Who?", Mode::Sparql).await.is_err());
    }

    /// Ana: born in Madrid. Paco: born in Seville. Luis: born in Lima.
    fn verified_engine(llm: Arc<FakeLlm>) -> ChatEngine {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let paco = g
            .add_relative(
                &ana,
                Relation::new(Kind::Grandparent(Side::Father), Gender::Male),
                Some("Paco"),
            )
            .unwrap();
        g.set_birth_place(&paco, &crate::fakes::seville()).unwrap();
        let luis = g.add_student("Luis").unwrap();
        g.set_birth_place(&luis, &crate::fakes::lima()).unwrap();
        ChatEngine::new(g, llm, Arc::new(FakeWikidata::default()))
    }

    #[tokio::test]
    async fn the_verified_mode_removes_a_wrong_fact() {
        let llm = FakeLlm::new(&[
            "Paco and Luis were born in Andalusia.\nCLAIMS\nBORN | Paco | Andalusia\nBORN | Luis | Andalusia",
            "Paco was born in Andalusia.\nCLAIMS\nBORN | Paco | Andalusia",
        ]);
        let turn = verified_engine(llm.clone())
            .ask_with(&[], "People born in Andalucía", Mode::Verified)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Paco was born in Andalusia.");
        assert!(turn.trace.corrected);
        assert_eq!(
            turn.trace.first_answer.as_deref(),
            Some("Paco and Luis were born in Andalusia.")
        );
        assert_eq!(turn.trace.checks.len(), 1);
        assert_eq!(turn.trace.checks[0].verdict, Verdict::Verified);
        let calls = llm.calls();
        // The first prompt has the regions and the strict rules.
        assert!(
            calls[0][0]
                .content
                .contains("Seville (Sevilla) [wd:Q8717] is in: Andalusia (Andalucía)")
        );
        assert!(calls[0][0].content.contains("STRICT RULES"));
        // The second prompt tells the LLM which claim is wrong.
        let fix = &calls[1].last().unwrap().content;
        assert!(
            fix.contains("WRONG: Luis was born in Andalusia. Luis was born in Lima."),
            "{fix}"
        );
        let steps: Vec<&str> = turn.trace.timings.iter().map(|t| t.step.as_str()).collect();
        assert_eq!(
            steps,
            [
                "Wikidata gives the regions of the birth places",
                "Graph gives all facts as text",
                "LLM writes the answer and its claims",
                "Code checks the claims with Wikidata",
                "LLM corrects the answer",
                "Code checks the new claims",
            ]
        );
    }

    #[tokio::test]
    async fn a_correct_answer_needs_one_llm_call() {
        let llm = FakeLlm::new(&["Paco was born in Seville.\nCLAIMS\nBORN | Paco | Seville"]);
        let turn = verified_engine(llm.clone())
            .ask_with(&[], "Who was born in Seville?", Mode::Verified)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Paco was born in Seville.");
        assert!(!turn.trace.corrected);
        assert_eq!(llm.calls().len(), 1);
        assert_eq!(
            check_summary(&turn.trace.checks),
            "1 claims: 1 verified, 0 wrong, 0 cannot check"
        );
    }

    #[tokio::test]
    async fn a_fact_that_stays_wrong_gets_a_warning() {
        let wrong = "Luis was born in Spain.\nCLAIMS\nBORN | Luis | Spain";
        let llm = FakeLlm::new(&[wrong, wrong]);
        let turn = verified_engine(llm)
            .ask_with(&[], "Who?", Mode::Verified)
            .await
            .unwrap();
        assert!(turn.answer.contains("still wrong"), "{}", turn.answer);
    }

    #[tokio::test]
    async fn the_sparql_mode_can_use_the_regions() {
        let query = "```sparql\nSELECT DISTINCT ?name WHERE { ?p kg:bornIn ?place ; kg:name ?name . ?place (kg:country|kg:locatedIn)* ?where . ?where rdfs:label ?w . FILTER(LCASE(STR(?w)) IN (\"andalusia\", \"andalucía\")) }\n```";
        let llm = FakeLlm::new(&[query, "Paco."]);
        let turn = verified_engine(llm)
            .ask_with(&[], "Born in Andalucía?", Mode::Sparql)
            .await
            .unwrap();
        assert_eq!(turn.trace.table.unwrap().rows, vec![vec!["Paco".to_string()]]);
    }
}
