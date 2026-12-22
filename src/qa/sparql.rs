//! The SPARQL method: the LLM writes a SPARQL query for the class graph,
//! the code runs it and gets facts about the places from Wikidata, then the LLM writes the answer.
//!
//! The steps:
//!
//! 1. The LLM writes a SPARQL query for the class graph.
//! 2. The engine runs the query on the graph.
//!    If the query fails, the LLM gets the error and tries one more time.
//! 3. The engine gets facts from Wikidata about the places in the results.
//! 4. If the query gives no results, the engine adds all the facts of the
//!    class graph as text. This is a backup.
//! 5. The LLM writes the answer. It uses the results, the Wikidata facts
//!    and its own general knowledge.

use super::{ANSWER_PROMPT, ChatEngine, MAX_HISTORY, MAX_WIKIDATA_PLACES, Mode, Trace, Turn};
use crate::error::Result;
use crate::graph::Table;
use crate::llm::Message;
use crate::wikidata::is_qid;
use std::time::Instant;

/// We send all the facts as a backup only if the text is not too long.
pub const MAX_BACKUP_CHARS: usize = 12_000;

/// The instructions for step 1: write a SPARQL query.
pub const SPARQL_PROMPT: &str = r#"You write SPARQL queries for a Knowledge Graph about people, their families and the courses of the students.
The questions can be in English or in Spanish.

The prefixes kg:, rdfs:, wd:, person: are already declared. Do not write PREFIX lines.

The data model:
- ?p a kg:Person .            Every person.
- ?p a kg:Student .           Only the students (persons enrolled in a course).
- ?p kg:name ?firstName .     The first name (a text). It can be missing.
- ?p kg:gender ?g .           The text "male" or "female".
- ?p kg:hasParent ?parent .   A father or a mother.
- ?p kg:hasSibling ?sibling . A brother or a sister.
- ?p kg:bornIn ?place .       The birth place. Places are Wikidata items, like wd:Q2807.
- ?place rdfs:label ?name .   The name of a place, in English (@en) and in Spanish (@es).
- ?place kg:country ?country . The country of a place. The country also has rdfs:label.
- ?place kg:locatedIn ?region . A larger place that contains the place: a province, a region, a country or a continent.
- ?p kg:occupation ?o .       An occupation, like wd:Q81096 (engineer). ?o rdfs:label ?name (@en, @es). It can be missing.
- ?p kg:enrolledIn ?course .  A course of a student. ?course a kg:Course ; kg:name ?courseName .
- ?course kg:teacher ?t .     The teacher of a course: a person. Also kg:year, kg:institution (with rdfs:label), kg:location (a place).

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
- ?p kg:hasTeacher ?t .  ?p kg:hasClassmate ?c .     From the courses.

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

impl ChatEngine {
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
