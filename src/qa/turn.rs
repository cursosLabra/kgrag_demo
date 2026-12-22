//! The result of one question: the answer and the trace of the steps.

use crate::graph::Table;
use crate::qa::grounding::GroundCheck;
use std::time::Instant;

/// How the chat finds the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The code finds the answer in the graph and in Wikidata, with fixed queries.
    /// The LLM only reads the question, if the code does not understand it.
    /// See the module `graph_first`.
    #[default]
    Graph,
    /// Two LLM calls: the LLM writes a SPARQL query, then the LLM writes the answer.
    /// It also uses Wikidata. It shows how a Knowledge Graph and an LLM work together.
    Sparql,
    /// One LLM call: the LLM gets all the class facts as text. It is faster.
    /// It does not use SPARQL or Wikidata.
    Facts,
    /// RAG: a vector search finds texts made from the graph. The LLM answers with them.
    /// See the module `rag`.
    Rag,
    /// The code links the names to Wikidata identifiers. The LLM writes a query for Wikidata.
    /// See the module `qa::wikidata`.
    Wikidata,
}

impl Mode {
    pub fn all() -> [Mode; 5] {
        [Mode::Graph, Mode::Sparql, Mode::Wikidata, Mode::Rag, Mode::Facts]
    }

    /// A short key for web forms.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Graph => "graph",
            Mode::Sparql => "sparql",
            Mode::Facts => "facts",
            Mode::Rag => "rag",
            Mode::Wikidata => "wikidata",
        }
    }

    /// The name for people.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Graph => "Graph first: the code finds the answer in the graph and Wikidata (0 or 1 LLM calls)",
            Mode::Sparql => "Knowledge graph: the LLM writes SPARQL + Wikidata (2 LLM calls)",
            Mode::Facts => "Fast: all facts as text (1 LLM call)",
            Mode::Rag => "RAG: a vector search finds texts made from the graph (1 LLM call)",
            Mode::Wikidata => {
                "Wikidata SPARQL: the code links the names, the LLM writes a Wikidata query (2 or more LLM calls)"
            }
        }
    }

    /// Find the mode with this key. An unknown key gives the graph-first mode.
    pub fn from_key(key: &str) -> Mode {
        Mode::all().into_iter().find(|m| m.key() == key).unwrap_or_default()
    }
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
    /// `true` if the grounding phase checked the answer.
    pub grounded: bool,
    /// The checks of the facts in the answer (grounding phase). See the module `grounding`.
    pub checks: Vec<GroundCheck>,
    /// The checks of the first answer, if the LLM corrected it.
    pub first_checks: Vec<GroundCheck>,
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
    /// The names and properties that the code linked to Wikidata identifiers (Wikidata mode).
    pub linked: Vec<String>,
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
