//! Question answering: the chat engine and its methods.
//!
//! Each method is one module. Each module adds its `ask_...` function to `ChatEngine`:
//!
//! | Mode        | Module        | Idea                                                                  |
//! |-------------|---------------|-----------------------------------------------------------------------|
//! | `Graph`     | `graph_first` | The code finds the answer with fixed queries. 0 or 1 LLM calls.       |
//! | `Sparql`    | `sparql`      | The LLM writes SPARQL for the class graph. 2 LLM calls.               |
//! | `Wikidata`  | `wikidata`    | The code links the names, the LLM writes a Wikidata query.            |
//! | `Rag`       | `rag`         | A vector search finds texts made from the graph. 1 LLM call.          |
//! | `GraphRag`  | `graphrag`    | Communities of the graph, their reports, local or global search.      |
//! | `Facts`     | `facts`       | All the facts as text. 1 LLM call.                                    |
//!
//! `Auto` uses the module `router`: it chooses one of the methods above and an LLM for each question.
//!
//! The other modules:
//! - `engine`: the shared parts (graph, LLM, Wikidata, caches) and the choice of the method.
//! - `turn`: the answer and the `Trace` of each step. The web page shows the trace.
//! - `grounding`: an extra phase that checks the facts of an answer.

pub mod engine;
pub mod facts;
pub mod graph_first;
pub mod graphrag;
pub mod grounding;
pub mod rag;
pub mod router;
pub mod sparql;
#[cfg(test)]
mod tests;
pub mod turn;
pub mod wikidata;

pub use engine::{ChatEngine, place_fact};
pub use turn::{Mode, Timing, Trace, Turn};

/// The maximum number of earlier turns that we send to the LLM.
pub const MAX_HISTORY: usize = 6;
/// The maximum number of places that we look up in Wikidata for one answer.
pub const MAX_WIKIDATA_PLACES: usize = 6;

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
