//! The RAG method (Retrieval Augmented Generation), to compare with the graph methods.
//!
//! 1. The code writes short texts from the graph: one text for each person,
//!    one text for each place with births, and one text for the class.
//!    The texts use the family rules and the regions of the places.
//! 2. An embedding model makes a vector for each text. The vectors are in a
//!    small vector index in memory. The index is also in a file, next to the
//!    data file. Only new or changed texts need new vectors.
//! 3. For a question, the code makes a vector for the question and finds the
//!    texts with the nearest vectors (cosine similarity).
//! 4. The LLM writes the answer with these texts.
//!
//! The LLM sees only some texts. Thus questions about many persons can fail.
//! The compare page shows the difference with the graph-first method.

use crate::embed::Embedder;
use crate::error::{Error, Result};
use crate::graph::{FamilyGraph, Person};
use crate::llm::Message;
use crate::qa::{ANSWER_PROMPT, ChatEngine, MAX_HISTORY, Mode, Trace, Turn};
use crate::wikidata::Place;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// The number of texts that the LLM gets for a question.
pub const TOP_K: usize = 6;
/// The number of texts in one request to the embedding model.
const BATCH: usize = 32;

/// A place name in English, with the Spanish name if it is different.
pub fn both(place: &Place) -> String {
    match &place.label_es {
        Some(es) if *es != place.label => format!("{} ({es})", place.label),
        _ => place.label.clone(),
    }
}

fn name(person: &Person) -> String {
    person.display_name()
}

/// The birth place of a person, with its regions, as text.
pub fn birth_text(graph: &FamilyGraph, person: &Person) -> String {
    match &person.birth_place {
        None => "birth place unknown".into(),
        Some(place) => {
            let regions: Vec<String> = graph.place_ancestors(&place.iri).iter().map(both).collect();
            if regions.is_empty() {
                format!("born in {}", both(place))
            } else {
                format!("born in {}, which is in {}", both(place), regions.join(", "))
            }
        }
    }
}

/// The facts about one person as text: the role, the courses, the birth place with its regions,
/// the occupations, the taught courses and the family. The RAG and GraphRAG methods use it.
pub fn person_text(graph: &FamilyGraph, person: &Person) -> Result<String> {
    let courses: Vec<String> = graph.person_courses(&person.id)?.into_iter().map(|c| c.name).collect();
    let role = if courses.is_empty() {
        "a person".to_string()
    } else {
        format!("a student of the course {}", courses.join(", "))
    };
    let birth = match person.birth_place {
        Some(_) => format!("{} was {}.", name(person), birth_text(graph, person)),
        None => format!("The birth place of {} is unknown.", name(person)),
    };
    let mut text = format!("{} (person:{}) is {role}. {birth}", name(person), person.id);
    if !person.occupations.is_empty() {
        let jobs: Vec<String> = person.occupations.iter().map(both).collect();
        text += &format!(" Occupation: {}.", jobs.join(", "));
    }
    let teaches: Vec<String> = graph.taught_courses(&person.id)?.into_iter().map(|c| c.name).collect();
    if !teaches.is_empty() {
        text += &format!(" {} teaches the course {}.", name(person), teaches.join(", "));
    }
    let relatives = graph.relatives(&person.id)?;
    if !relatives.is_empty() {
        let list: Vec<String> = relatives
            .iter()
            .map(|r| {
                format!(
                    "{} of {}: {}, {}",
                    r.relation.label().to_lowercase(),
                    name(person),
                    name(&r.person),
                    birth_text(graph, &r.person)
                )
            })
            .collect();
        text += &format!(" Family: {}.", list.join("; "));
    }
    Ok(text)
}

/// All the texts for the vector index. They come from the graph, with the inferred links.
pub fn documents(graph: &FamilyGraph) -> Result<Vec<String>> {
    let table = graph.query("SELECT ?p WHERE { ?p a kg:Person } ORDER BY ?p")?;
    let persons: Vec<Person> = table
        .rows
        .iter()
        .filter_map(|r| r.first())
        .filter_map(|c| c.strip_prefix("person:"))
        .filter_map(|id| graph.person(id))
        .collect();
    let mut docs = Vec::new();

    // The class.
    let students: Vec<String> = persons.iter().filter(|p| p.is_student).map(name).collect();
    docs.push(format!(
        "The class has {} students: {}. (La clase tiene {} estudiantes.)",
        students.len(),
        students.join(", "),
        students.len()
    ));

    // One text for each person.
    for person in &persons {
        docs.push(person_text(graph, person)?);
    }

    // One text for each place with births: the city, and all its regions.
    let mut places: BTreeMap<String, (Place, Vec<String>)> = BTreeMap::new();
    for person in &persons {
        let Some(place) = &person.birth_place else { continue };
        let student = if person.is_student { ", student" } else { "" };
        let entry = format!("{}{student}, born in {}", name(person), place.label);
        let mut all = vec![place.clone()];
        all.extend(graph.place_ancestors(&place.iri));
        for p in all {
            places
                .entry(p.iri.clone())
                .or_insert_with(|| (p.clone(), Vec::new()))
                .1
                .push(entry.clone());
        }
    }
    for (place, people) in places.values() {
        let regions: Vec<String> = graph.place_ancestors(&place.iri).iter().map(both).collect();
        let inside = if regions.is_empty() {
            String::new()
        } else {
            format!(" It is in {}.", regions.join(", "))
        };
        docs.push(format!(
            "Place: {}.{inside} People born in {}: {}.",
            both(place),
            place.label,
            people.join("; ")
        ));
    }
    Ok(docs)
}

/// Cosine similarity of two vectors: 1 is the same direction, 0 is no relation.
pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let na: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
    let nb: f32 = b.iter().map(|x| x * x).sum::<f32>().sqrt();
    if na == 0.0 || nb == 0.0 { 0.0 } else { dot / (na * nb) }
}

/// The content of the index file.
#[derive(Serialize, Deserialize, Default)]
struct IndexFile {
    /// The embedder that made the vectors. Other embedders make other vectors.
    embedder: String,
    vectors: Vec<(String, Vec<f32>)>,
}

/// A small vector index in memory: one vector for each text.
pub struct VectorIndex {
    embedder: Arc<dyn Embedder>,
    vectors: Mutex<HashMap<String, Vec<f32>>>,
    file: Option<PathBuf>,
    /// Only one update at the same time.
    updating: tokio::sync::Mutex<()>,
}

impl VectorIndex {
    /// An index. If `file` has vectors of the same embedder, the index uses them.
    pub fn new(embedder: Arc<dyn Embedder>, file: Option<PathBuf>) -> Self {
        let mut vectors = HashMap::new();
        if let Some(text) = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok())
            && let Ok(saved) = serde_json::from_str::<IndexFile>(&text)
            && saved.embedder == embedder.name()
        {
            vectors = saved.vectors.into_iter().collect();
        }
        VectorIndex {
            embedder,
            vectors: Mutex::new(vectors),
            file,
            updating: tokio::sync::Mutex::new(()),
        }
    }

    pub fn embedder_name(&self) -> String {
        self.embedder.name()
    }

    pub fn len(&self) -> usize {
        self.vectors.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Make vectors for the new texts. Remove the vectors of old texts.
    /// Return the number of new vectors.
    pub async fn update(&self, docs: &[String]) -> Result<usize> {
        let _one = self.updating.lock().await;
        let missing: Vec<String> = {
            let vectors = self.vectors.lock().unwrap();
            docs.iter().filter(|d| !vectors.contains_key(*d)).cloned().collect()
        };
        for chunk in missing.chunks(BATCH) {
            let new = self.embedder.embed(chunk, false).await?;
            let mut vectors = self.vectors.lock().unwrap();
            for (text, v) in chunk.iter().zip(new) {
                vectors.insert(text.clone(), v);
            }
        }
        let removed = {
            let mut vectors = self.vectors.lock().unwrap();
            let before = vectors.len();
            vectors.retain(|text, _| docs.contains(text));
            before != vectors.len()
        };
        if !missing.is_empty() || removed {
            self.save()?;
        }
        Ok(missing.len())
    }

    fn save(&self) -> Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        let saved = IndexFile {
            embedder: self.embedder.name(),
            vectors: self
                .vectors
                .lock()
                .unwrap()
                .iter()
                .map(|(t, v)| (t.clone(), v.clone()))
                .collect(),
        };
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| Error::new(e.to_string()))?;
        }
        let text = serde_json::to_string(&saved).map_err(|e| Error::new(e.to_string()))?;
        std::fs::write(file, text).map_err(|e| Error::new(format!("Cannot write {}: {e}", file.display())))
    }

    /// The `k` texts nearest to the question, with their similarity, the nearest first.
    pub async fn search(&self, question: &str, k: usize) -> Result<Vec<(f32, String)>> {
        let query = self
            .embedder
            .embed(&[question.to_string()], true)
            .await?
            .pop()
            .unwrap_or_default();
        let vectors = self.vectors.lock().unwrap();
        let mut scored: Vec<(f32, String)> = vectors
            .iter()
            .map(|(text, v)| (cosine(&query, v), text.clone()))
            .collect();
        scored.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        scored.truncate(k);
        Ok(scored)
    }
}

/// The text with the question and the found texts, for the LLM.
fn rag_request(question: &str, found: &[(f32, String)]) -> String {
    let texts: Vec<String> = found.iter().map(|(_, t)| format!("- {t}")).collect();
    format!(
        "QUESTION: {question}\n\nTEXTS FROM THE CLASS GRAPH (found by a vector search; they can be incomplete)\n{}\n\nNow answer the QUESTION. For facts about the class, use only these texts.",
        texts.join("\n")
    )
}

impl ChatEngine {
    /// The RAG method. See the module documentation.
    pub(crate) async fn ask_rag(&self, history: &[Turn], question: &str) -> Result<Turn> {
        let Some(index) = &self.rag else {
            return Err(Error::new("The RAG method has no embedding model."));
        };
        let started = Instant::now();
        let recent = &history[history.len().saturating_sub(MAX_HISTORY)..];
        let mut trace = Trace {
            llm: self.llm.name(),
            mode: Mode::Rag,
            ..Trace::default()
        };

        let step = Instant::now();
        let docs = documents(&self.graph)?;
        trace.time(
            "Graph gives the texts for the index",
            step,
            format!("{} texts", docs.len()),
        );

        let step = Instant::now();
        let new = index.update(&docs).await?;
        trace.time(
            "Embedding model makes vectors for new texts",
            step,
            format!("{new} new of {} ({})", docs.len(), index.embedder_name()),
        );

        let step = Instant::now();
        trace.retrieved = index.search(question, TOP_K).await?;
        trace.time(
            "Vector search finds the nearest texts",
            step,
            format!("{} texts", trace.retrieved.len()),
        );

        let mut messages = vec![Message::system(ANSWER_PROMPT)];
        for turn in recent {
            messages.push(Message::user(turn.question.clone()));
            messages.push(Message::assistant(turn.answer.clone()));
        }
        messages.push(Message::user(rag_request(question, &trace.retrieved)));
        let step = Instant::now();
        let reply = self.llm.chat(&messages).await?;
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
    use crate::embed::WordEmbedder;
    use crate::fakes::{FakeLlm, FakeWikidata, fake_hierarchy, madrid, seville};
    use crate::relation::{Gender, Kind, Relation, Side};

    fn class_graph() -> FamilyGraph {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        let luis = g.add_student("Luis").unwrap();
        g.set_birth_place(&ana, &seville()).unwrap();
        g.set_birth_place(&luis, &madrid()).unwrap();
        let rosa = g
            .add_relative(
                &ana,
                Relation::new(Kind::Grandparent(Side::Mother), Gender::Female),
                Some("Rosa"),
            )
            .unwrap();
        g.set_birth_place(&rosa, &seville()).unwrap();
        g.add_hierarchy(&fake_hierarchy()).unwrap();
        g
    }

    #[test]
    fn the_texts_have_the_inferred_links_and_the_regions() {
        let docs = documents(&class_graph()).unwrap();
        assert!(docs[0].starts_with("The class has 2 students: Ana, Luis."), "{docs:#?}");
        let ana = docs.iter().find(|d| d.starts_with("Ana (person:")).unwrap();
        assert!(
            ana.contains(
                "born in Seville (Sevilla), which is in Andalusia (Andalucía), Spain (España), Europe (Europa)"
            ),
            "{ana}"
        );
        assert!(ana.contains("grandmother (mother side) of Ana: Rosa"), "{ana}");
        let andalusia = docs.iter().find(|d| d.starts_with("Place: Andalusia")).unwrap();
        assert!(
            andalusia.contains("Ana, student, born in Seville; Rosa, born in Seville"),
            "{andalusia}"
        );
    }

    #[test]
    fn a_missing_birth_place_is_a_correct_sentence() {
        let g = FamilyGraph::in_memory().unwrap();
        g.add_student("Leo").unwrap();
        let docs = documents(&g).unwrap();
        assert!(
            docs[1].ends_with("is a student of the course My class. The birth place of Leo is unknown."),
            "{docs:#?}"
        );
    }

    #[test]
    fn cosine_is_one_for_the_same_direction() {
        assert!((cosine(&[1.0, 2.0], &[2.0, 4.0]) - 1.0).abs() < 1e-6);
        assert_eq!(cosine(&[1.0, 0.0], &[0.0, 1.0]), 0.0);
        assert_eq!(cosine(&[0.0, 0.0], &[1.0, 1.0]), 0.0);
    }

    #[tokio::test]
    async fn the_index_finds_the_nearest_texts_and_embeds_only_new_texts() {
        let index = VectorIndex::new(Arc::new(WordEmbedder), None);
        let docs = vec![
            "Ana was born in Seville.".to_string(),
            "Luis was born in Lima.".to_string(),
        ];
        assert_eq!(index.update(&docs).await.unwrap(), 2);
        assert_eq!(index.update(&docs).await.unwrap(), 0);
        let found = index.search("Who was born in Lima?", 1).await.unwrap();
        assert_eq!(found[0].1, "Luis was born in Lima.");
        // An old text goes away.
        index.update(&docs[..1]).await.unwrap();
        assert_eq!(index.len(), 1);
    }

    #[tokio::test]
    async fn the_index_file_keeps_the_vectors() {
        let dir = std::env::temp_dir().join(format!("kg-rag-{}", std::process::id()));
        let file = dir.join("vectors.json");
        let docs = vec!["Ana was born in Seville.".to_string()];
        VectorIndex::new(Arc::new(WordEmbedder), Some(file.clone()))
            .update(&docs)
            .await
            .unwrap();
        let again = VectorIndex::new(Arc::new(WordEmbedder), Some(file));
        assert_eq!(again.update(&docs).await.unwrap(), 0);
        std::fs::remove_dir_all(dir).ok();
    }

    #[tokio::test]
    async fn the_rag_method_gives_the_found_texts_to_the_llm() {
        let llm = FakeLlm::new(&["Ana and Rosa."]);
        let engine = ChatEngine::new(class_graph(), llm.clone(), Arc::new(FakeWikidata::default()))
            .with_rag(Arc::new(WordEmbedder), None);
        let turn = engine
            .ask_with(&[], "Who was born in Andalusia?", Mode::Rag)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Ana and Rosa.");
        assert_eq!(turn.trace.mode, Mode::Rag);
        assert_eq!(turn.trace.retrieved.len(), TOP_K);
        // The text of Andalusia is the nearest.
        assert!(
            turn.trace.retrieved[0].1.starts_with("Place: Andalusia"),
            "{:#?}",
            turn.trace.retrieved
        );
        let calls = llm.calls();
        let prompt = &calls[0].last().unwrap().content;
        assert!(prompt.contains("TEXTS FROM THE CLASS GRAPH"));
        assert!(prompt.contains("Place: Andalusia"));
    }

    #[tokio::test]
    async fn with_no_embedding_model_the_rag_method_is_an_error() {
        let engine = ChatEngine::new(class_graph(), FakeLlm::new(&[]), Arc::new(FakeWikidata::default()));
        assert!(engine.ask_with(&[], "Who?", Mode::Rag).await.is_err());
    }
}
