//! The result of one question: the answer and the trace of the steps.

use crate::graph::Table;
use crate::qa::grounding::GroundCheck;
use std::time::Instant;

/// How the chat finds the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The router chooses the method and the LLM for each question. See the module `router`.
    Auto,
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
    /// GraphRAG: communities of the graph and their reports. See the module `graphrag`.
    GraphRag,
}

impl Mode {
    pub fn all() -> [Mode; 7] {
        [
            Mode::Auto,
            Mode::Graph,
            Mode::Sparql,
            Mode::Wikidata,
            Mode::Rag,
            Mode::GraphRag,
            Mode::Facts,
        ]
    }

    /// A short key for web forms.
    pub fn key(self) -> &'static str {
        match self {
            Mode::Graph => "graph",
            Mode::Sparql => "sparql",
            Mode::Facts => "facts",
            Mode::Rag => "rag",
            Mode::Wikidata => "wikidata",
            Mode::GraphRag => "graphrag",
            Mode::Auto => "auto",
        }
    }

    /// The short name for the method lists.
    pub fn label(self) -> &'static str {
        match self {
            Mode::Graph => "Graph first",
            Mode::Sparql => "LLM writes SPARQL",
            Mode::Facts => "All facts as text",
            Mode::Rag => "Vector RAG",
            Mode::Wikidata => "Wikidata SPARQL",
            Mode::GraphRag => "GraphRAG (communities)",
            Mode::Auto => "Automatic (router)",
        }
    }

    /// What the method does, in one or two sentences. The pages show it as help.
    pub fn help(self) -> &'static str {
        match self {
            Mode::Graph => {
                "The code finds the answer in the graph and in Wikidata with fixed queries. The LLM only reads the question if the code does not understand it. 0 or 1 LLM calls."
            }
            Mode::Sparql => {
                "The LLM writes a SPARQL query for the class graph. The code runs it and adds facts from Wikidata. Then the LLM writes the answer. 2 LLM calls."
            }
            Mode::Facts => {
                "The LLM gets all the facts of the class graph as text and answers. No SPARQL, no Wikidata. 1 LLM call. Fast for a small class."
            }
            Mode::Rag => {
                "A vector search finds the texts made from the graph that are most similar to the question. The LLM answers with them. 1 LLM call."
            }
            Mode::Wikidata => {
                "The code links the names to Wikidata. The LLM writes a query for Wikidata, and the code checks it. 2 or more LLM calls."
            }
            Mode::Auto => {
                "A router chooses the method and the LLM for each question. If the code understands the question, it uses graph first. If not, the fast LLM sorts the question: simple questions go to the fast LLM, open or difficult questions go to the strong LLM."
            }
            Mode::GraphRag => {
                "The code finds communities in the graph (usually families) and the LLM writes a report for each one. A question with names uses their facts and reports (local search). An open question uses all the reports (global search). 1 or more LLM calls."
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
    /// The decision of the router (automatic mode).
    pub route: Option<crate::qa::router::Route>,
    /// What the GraphRAG method did (GraphRAG mode).
    pub graphrag: Option<crate::qa::graphrag::GraphRagTrace>,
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
