//! The chat engine: the shared parts of all the methods (the graph, the LLM, Wikidata,
//! the caches and the vector index) and the choice of the method for a question.

use super::facts::{MAX_FACTS_MODE_CHARS, facts_system_prompt};
use super::sparql::SPARQL_PROMPT;
use super::{Mode, Timing, Trace, Turn};
use crate::error::Result;
use crate::graph::FamilyGraph;
use crate::llm::{Llm, Message, seconds};
use crate::regions::add_regions;
use crate::wikidata::{Place, PlaceService};
use futures::future::join_all;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The chat engine. See the module documentation.
/// It is cheap to clone. All clones use the same caches and the same vector index.
#[derive(Clone)]
pub struct ChatEngine {
    pub graph: FamilyGraph,
    pub llm: Arc<dyn Llm>,
    pub places: Arc<dyn PlaceService>,
    /// The places that we already got from Wikidata. Place facts change slowly.
    cache: Arc<Mutex<HashMap<String, Place>>>,
    /// The birth places that we already asked Wikidata about, for their regions.
    regions_tried: Arc<tokio::sync::Mutex<HashSet<String>>>,
    /// The vector index of the RAG method. `None` if there is no embedding model.
    pub rag: Option<Arc<crate::qa::rag::VectorIndex>>,
    /// The fast and the strong LLM of the router. `None`: the router uses `llm` for both.
    pub router: Option<crate::qa::router::RouterLlms>,
    /// The community reports of the GraphRAG method.
    pub graphrag: Arc<crate::qa::graphrag::ReportStore>,
}

impl ChatEngine {
    pub fn new(graph: FamilyGraph, llm: Arc<dyn Llm>, places: Arc<dyn PlaceService>) -> Self {
        ChatEngine {
            graph,
            llm,
            places,
            cache: Arc::new(Mutex::new(HashMap::new())),
            regions_tried: Arc::new(tokio::sync::Mutex::new(HashSet::new())),
            rag: None,
            router: None,
            graphrag: Arc::new(crate::qa::graphrag::ReportStore::new(None)),
        }
    }

    /// Keep the community reports of the GraphRAG method in this file.
    pub fn with_graphrag_file(mut self, file: Option<std::path::PathBuf>) -> Self {
        self.graphrag = Arc::new(crate::qa::graphrag::ReportStore::new(file));
        self
    }

    /// Use the RAG method with this embedding model. `index_file` keeps the vectors.
    pub fn with_rag(
        mut self,
        embedder: Arc<dyn crate::embed::Embedder>,
        index_file: Option<std::path::PathBuf>,
    ) -> Self {
        self.rag = Some(Arc::new(crate::qa::rag::VectorIndex::new(embedder, index_file)));
        self
    }

    /// The same engine with another LLM. The caches and the vector index stay the same.
    pub fn with_llm(&self, llm: Arc<dyn Llm>) -> ChatEngine {
        ChatEngine { llm, ..self.clone() }
    }

    /// Answer a question with the default mode (graph first). `history` has the earlier turns.
    pub async fn ask(&self, history: &[Turn], question: &str) -> Result<Turn> {
        self.ask_with(history, question, Mode::default()).await
    }

    /// Answer a question with the given mode. With `ground`, the grounding phase checks
    /// the facts of the answer. The graph-first method needs no grounding: the code writes its facts.
    pub async fn ask_grounded(&self, history: &[Turn], question: &str, mode: Mode, ground: bool) -> Result<Turn> {
        let mut turn = self.ask_with(history, question, mode).await?;
        if ground && turn.trace.mode != Mode::Graph {
            self.ground(&mut turn).await?;
        }
        Ok(turn)
    }

    /// Answer a question with the given mode. In the automatic mode, the router chooses
    /// the method and the LLM first.
    pub async fn ask_with(&self, history: &[Turn], question: &str, mode: Mode) -> Result<Turn> {
        let started = Instant::now();
        let regions = self.regions_step().await;
        let mut turn = if mode == Mode::Auto {
            let (route, timing) = self.route(history, question).await?;
            let engine = self.with_llm(self.route_llm(&route));
            let mut turn = engine.run_method(history, question, route.mode).await?;
            turn.trace.timings.insert(0, timing);
            turn.trace.route = Some(route);
            turn
        } else {
            self.run_method(history, question, mode).await?
        };
        if let Some(timing) = regions {
            turn.trace.timings.insert(0, timing);
        }
        turn.trace.total_ms = started.elapsed().as_millis() as u64;
        Ok(turn)
    }

    /// Answer a question with one method.
    async fn run_method(&self, history: &[Turn], question: &str, mode: Mode) -> Result<Turn> {
        Ok(match mode {
            Mode::Facts => {
                let facts = self.graph.facts_text()?;
                if facts.len() > MAX_FACTS_MODE_CHARS {
                    // There are too many facts for one prompt. We use the SPARQL mode.
                    self.ask_with_sparql(history, question).await?
                } else {
                    self.ask_with_facts(history, question, facts).await?
                }
            }
            Mode::Sparql => self.ask_with_sparql(history, question).await?,
            // The router never chooses the automatic mode. Graph first is the safe choice.
            Mode::Graph | Mode::Auto => self.ask_graph_first(history, question).await?,
            Mode::Rag => self.ask_rag(history, question).await?,
            Mode::Wikidata => self.ask_wikidata(history, question).await?,
            Mode::GraphRag => self.ask_graphrag(history, question).await?,
        })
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

    /// Get the facts about the places. We use the cache first.
    /// We ask Wikidata about all the other places at the same time.
    pub(super) async fn wikidata_step(&self, ids: &[String], trace: &mut Trace) {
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
