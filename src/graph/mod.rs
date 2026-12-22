//! The Knowledge Graph of the students and their families.
//!
//! The graph is an Oxigraph store in memory.
//! After each change, we save the graph to a Turtle file.
//!
//! The vocabulary is small:
//!
//! | Term            | Meaning                                  |
//! |-----------------|------------------------------------------|
//! | `kg:Person`     | A class for all persons.                 |
//! | `kg:Student`    | A person enrolled in a course. A rule infers it from `kg:enrolledIn`. |
//! | `kg:Course`     | A course, with a name, an institution, a location and a teacher. |
//! | `kg:enrolledIn` | Links a person to a course.              |
//! | `kg:occupation` | Links a person to an occupation, for example `wd:Q81096` (engineer). |
//! | `kg:name`       | The first name of a person.              |
//! | `kg:gender`     | `"male"` or `"female"`.                  |
//! | `kg:hasParent`  | Links a person to a parent.              |
//! | `kg:hasSibling` | Links a person to a brother or a sister. |
//! | `kg:bornIn`     | Links a person to a place.               |
//! | `kg:country`    | Links a place to its country.            |
//! | `kg:description`| A short text about a place.              |
//! | `rdfs:label`    | The name of a place, in `en` and `es`.   |
//! | `kg:locatedIn`  | Links a place to a larger place (from Wikidata). |

use crate::error::{Error, Result};
use crate::relation::{Gender, Kind, Relation, Side};
use crate::rules::{self, INFERRED_GRAPH};
use crate::sparql_log::{LoggedQuery, QueryLog, Target};
use crate::wikidata::{Hierarchy, Place, ancestors_in_order, qid_from_iri};
use oxigraph::io::{RdfFormat, RdfParser, RdfSerializer};
use oxigraph::model::vocab::{rdf, rdfs};
use oxigraph::model::{GraphName, GraphNameRef, Literal, NamedNode, NamedOrBlankNode, Quad, Term};
use oxigraph::sparql::{QueryResults, SparqlEvaluator};
use oxigraph::store::Store;
use rudof_rl::RuleSetIR;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub use crate::rdf::{COURSE, INSTITUTION, KG, MAX_ROWS, OCCUPATION, PERSON, PREFIXES, Table, normalize, shorten};

mod courses;
mod merge;
mod people;
mod places;
#[cfg(test)]
mod tests;
mod text;

use courses::course_node;
pub use courses::{Course, CourseDetails, DEFAULT_COURSE, local_institution, local_occupation};
pub use merge::{MergePreview, MergeReport};

fn kg(name: &str) -> NamedNode {
    NamedNode::new_unchecked(format!("{KG}{name}"))
}

/// A person in the graph.
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    /// A short identifier, for example `p3`.
    pub id: String,
    /// The first name. It can be unknown.
    pub name: Option<String>,
    pub gender: Option<Gender>,
    pub is_student: bool,
    pub birth_place: Option<Place>,
    /// The occupations, for example "engineer" (wd:Q81096). They are not necessary.
    pub occupations: Vec<Place>,
}

impl Person {
    /// The name, or a text that tells that we do not know the name.
    pub fn display_name(&self) -> String {
        self.name.clone().unwrap_or_else(|| "(no name)".to_string())
    }
}

/// A relative of a student.
#[derive(Debug, Clone, PartialEq)]
pub struct Relative {
    pub relation: Relation,
    pub person: Person,
}

/// A person with the relations to the students, for example (father, "Ana").
pub type PersonWithRoles = (Person, Vec<(Relation, String)>);

/// Some numbers about the graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stats {
    pub students: usize,
    pub persons: usize,
    pub places: usize,
    /// The stored triples.
    pub triples: usize,
    /// The triples that the family rules inferred.
    pub inferred: usize,
}

/// The family Knowledge Graph.
/// It is cheap to clone. All clones use the same store.
#[derive(Clone)]
pub struct FamilyGraph {
    store: Store,
    file: Option<PathBuf>,
    next_id: Arc<AtomicU64>,
    /// The compiled family rules. All clones use the same rules.
    rules: Arc<RwLock<Arc<RuleSetIR>>>,
    /// The rules also give the schema.org terms (see `set_schema_mappings`).
    schema_mappings: Arc<AtomicBool>,
    /// The SPARQL queries that the system ran.
    log: QueryLog,
}

impl FamilyGraph {
    /// Make an empty graph that is only in memory.
    pub fn in_memory() -> Result<Self> {
        Ok(FamilyGraph {
            store: Store::new()?,
            file: None,
            next_id: Arc::new(AtomicU64::new(1)),
            rules: Arc::new(RwLock::new(Arc::new(rules::compile(rules::all_rules())?))),
            schema_mappings: Arc::new(AtomicBool::new(false)),
            log: QueryLog::default(),
        })
    }

    /// Open the graph that is in a Turtle file.
    /// If the file does not exist, the graph is empty.
    /// All changes go to this file.
    pub fn open(file: impl AsRef<Path>) -> Result<Self> {
        let mut graph = Self::in_memory()?;
        let file = file.as_ref().to_path_buf();
        if file.exists() {
            graph.load_turtle(&std::fs::read_to_string(&file)?)?;
        }
        graph.file = Some(file);
        Ok(graph)
    }

    /// Add the triples of a Turtle text to the graph.
    pub fn load_turtle(&self, turtle: &str) -> Result<()> {
        self.store
            .load_from_slice(RdfParser::from_format(RdfFormat::Turtle).without_named_graphs(), turtle)?;
        let max = self
            .subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
            .iter()
            .filter_map(|p| person_id(p.as_str()))
            .filter_map(|id| id[1..].parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        self.next_id.fetch_max(max + 1, Ordering::SeqCst);
        self.migrate_students()?;
        self.changed()
    }

    /// The full graph as Turtle text.
    pub fn to_turtle(&self) -> Result<String> {
        let mut serializer = RdfSerializer::from_format(RdfFormat::Turtle);
        for (name, iri) in PREFIXES {
            serializer = serializer
                .with_prefix(name, iri)
                .map_err(|e| Error::new(e.to_string()))?;
        }
        let bytes = self
            .store
            .dump_graph_to_writer(GraphNameRef::DefaultGraph, serializer, Vec::new())?;
        String::from_utf8(bytes).map_err(|e| Error::new(e.to_string()))
    }

    /// The stored facts and the inferred triples together, as one Turtle text.
    /// The family graph diagram uses this text for the inferred view.
    pub fn to_turtle_with_inferred(&self) -> Result<String> {
        let inferred = self.store.dump_graph_to_writer(
            NamedNode::new_unchecked(INFERRED_GRAPH).as_ref(),
            RdfSerializer::from_format(RdfFormat::NTriples),
            Vec::new(),
        )?;
        // N-Triples lines are also valid Turtle. We add them after the stored facts.
        let inferred = String::from_utf8(inferred).map_err(|e| Error::new(e.to_string()))?;
        Ok(format!("{}\n{inferred}", self.to_turtle()?))
    }

    /// Run the rules again, then write the file.
    /// Call this after each change of the data.
    fn changed(&self) -> Result<()> {
        self.refresh_inferences()?;
        self.save()
    }

    /// Run the family rules (SPARQL 1.2 RL) on the stored facts.
    /// Put the inferred triples in the named graph `INFERRED_GRAPH`. Remove the old ones first.
    /// `true` if the rules also give the schema.org terms.
    pub fn schema_mappings(&self) -> bool {
        self.schema_mappings.load(Ordering::SeqCst)
    }

    /// Use the mappings to schema.org as rules, or not. Then run the rules again.
    /// With the mappings, SPARQL queries can use terms like `schema:parent` and `schema:Person`.
    /// The setting is only in memory. The data file does not change.
    pub fn set_schema_mappings(&self, on: bool) -> Result<()> {
        let compiled = Arc::new(rules::compile(rules::all_rules_with(on))?);
        *self.rules.write().map_err(|_| Error::new("The rules are locked."))? = compiled;
        self.schema_mappings.store(on, Ordering::SeqCst);
        self.refresh_inferences()
    }

    pub fn refresh_inferences(&self) -> Result<()> {
        let graph = NamedNode::new_unchecked(INFERRED_GRAPH);
        self.store.clear_graph(&graph)?;
        let rules = self
            .rules
            .read()
            .map_err(|_| Error::new("The rules are locked."))?
            .clone();
        let inferred = rules::infer(&rules, &self.to_turtle()?)?;
        self.store.load_from_slice(
            RdfParser::from_format(RdfFormat::NTriples).with_default_graph(graph),
            inferred.as_bytes(),
        )?;
        Ok(())
    }

    /// All the inferred triples, with full IRIs: (subject, predicate, object).
    /// The family graph diagram uses them to mark the inferred links.
    pub fn inferred_triples(&self) -> std::collections::HashSet<(String, String, String)> {
        let graph = NamedNode::new_unchecked(INFERRED_GRAPH);
        self.store
            .quads_for_pattern(None, None, None, Some((&graph).into()))
            .filter_map(|q| q.ok())
            .filter_map(|q| match (q.subject, q.object) {
                (NamedOrBlankNode::NamedNode(s), Term::NamedNode(o)) => {
                    Some((s.into_string(), q.predicate.into_string(), o.into_string()))
                }
                _ => None,
            })
            .collect()
    }

    /// The number of inferred triples for each property, for example `("kg:hasAunt", 3)`.
    pub fn inferred_counts(&self) -> Vec<(String, usize)> {
        let graph = NamedNode::new_unchecked(INFERRED_GRAPH);
        let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
        for quad in self
            .store
            .quads_for_pattern(None, None, None, Some((&graph).into()))
            .filter_map(|q| q.ok())
        {
            *counts.entry(shorten(quad.predicate.as_str())).or_default() += 1;
        }
        counts.into_iter().collect()
    }

    fn save(&self) -> Result<()> {
        let Some(file) = &self.file else { return Ok(()) };
        if let Some(dir) = file.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        // Write to a new file first. Then replace the old file.
        let temp = file.with_extension("tmp");
        std::fs::write(&temp, self.to_turtle()?)?;
        std::fs::rename(temp, file)?;
        Ok(())
    }

    // ----- Small helpers for triples -----

    fn add(&self, subject: &NamedNode, predicate: &NamedNode, object: impl Into<Term>) -> Result<()> {
        let quad = Quad::new(subject.clone(), predicate.clone(), object, GraphNameRef::DefaultGraph);
        self.store.insert(&quad)?;
        Ok(())
    }

    fn remove_all(&self, subject: &NamedNode, predicate: &NamedNode) -> Result<()> {
        let quads: Vec<Quad> = self
            .store
            .quads_for_pattern(
                Some(subject.into()),
                Some(predicate.into()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .collect::<std::result::Result<_, _>>()?;
        for quad in quads {
            self.store.remove(&quad)?;
        }
        Ok(())
    }

    fn objects(&self, subject: &NamedNode, predicate: &NamedNode) -> Vec<Term> {
        self.store
            .quads_for_pattern(
                Some(subject.into()),
                Some(predicate.into()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .filter_map(|q| q.ok())
            .map(|q| q.object)
            .collect()
    }

    fn subjects(&self, predicate: &NamedNode, object: &Term) -> Vec<NamedNode> {
        self.store
            .quads_for_pattern(
                None,
                Some(predicate.into()),
                Some(object.into()),
                Some(GraphNameRef::DefaultGraph),
            )
            .filter_map(|q| q.ok())
            .filter_map(|q| match q.subject {
                oxigraph::model::NamedOrBlankNode::NamedNode(n) => Some(n),
                _ => None,
            })
            .collect()
    }

    /// The persons linked by a stored or an inferred triple.
    fn linked_any(&self, subject: &NamedNode, predicate: &NamedNode) -> Vec<NamedNode> {
        let mut found: Vec<NamedNode> = self
            .store
            .quads_for_pattern(Some(subject.into()), Some(predicate.into()), None, None)
            .filter_map(|q| q.ok())
            .filter_map(|q| match q.object {
                Term::NamedNode(n) => Some(n),
                _ => None,
            })
            .collect();
        found.sort();
        found.dedup();
        found
    }

    fn linked_persons(&self, subject: &NamedNode, predicate: &NamedNode) -> Vec<NamedNode> {
        self.objects(subject, predicate)
            .into_iter()
            .filter_map(|t| match t {
                Term::NamedNode(n) => Some(n),
                _ => None,
            })
            .collect()
    }

    /// Find a text value. We prefer a value in `lang`, then a value with no language.
    fn text(&self, subject: &NamedNode, predicate: &NamedNode, lang: Option<&str>) -> Option<String> {
        let literals: Vec<Literal> = self
            .objects(subject, predicate)
            .into_iter()
            .filter_map(|t| match t {
                Term::Literal(l) => Some(l),
                _ => None,
            })
            .collect();
        literals
            .iter()
            .find(|l| l.language() == lang)
            .or_else(|| {
                if lang == Some("en") {
                    literals.iter().find(|l| l.language().is_none())
                } else {
                    None
                }
            })
            .map(|l| l.value().to_string())
    }

    // ----- Persons -----

    /// Run a change. If it fails, or if a person becomes an ancestor of itself, undo all of it.
    fn with_undo<T>(&self, change: impl FnOnce() -> Result<T>) -> Result<T> {
        let backup = self.to_turtle()?;
        let result = change().and_then(|value| {
            self.refresh_inferences()?;
            let cycle = self.query("ASK { ?x kg:hasAncestor ?x }")?;
            if cycle.rows.first().and_then(|r| r.first()).map(String::as_str) == Some("true") {
                return Err(Error::new(
                    "After this change, a person is an ancestor of itself. We did not change the graph.",
                ));
            }
            Ok(value)
        });
        match result {
            Ok(value) => {
                self.changed()?;
                Ok(value)
            }
            Err(e) => {
                self.store.clear_graph(GraphNameRef::DefaultGraph)?;
                self.load_turtle(&backup)?;
                Err(e)
            }
        }
    }

    /// A copy of the graph, only in memory. Changes to the copy do not change this graph.
    pub fn copy(&self) -> Result<FamilyGraph> {
        let copy = FamilyGraph::in_memory()?;
        if self.schema_mappings() {
            copy.set_schema_mappings(true)?;
        }
        copy.load_turtle(&self.to_turtle()?)?;
        Ok(copy)
    }

    /// The log of the SPARQL queries that the system ran.
    pub fn query_log(&self) -> &QueryLog {
        &self.log
    }

    /// Run a query and put it in the log. `source` tells which part of the system runs it.
    pub fn query_logged(&self, source: &'static str, sparql: &str) -> Result<Table> {
        let started = std::time::Instant::now();
        let result = self.query(sparql);
        self.log.record(LoggedQuery {
            source,
            target: Target::Graph,
            query: sparql.to_string(),
            ms: started.elapsed().as_millis() as u64,
            outcome: result.as_ref().map(|t| t.rows.len()).map_err(|e| e.0.clone()),
        });
        result
    }

    /// Run a SPARQL query on the stored facts and the inferred triples.
    pub fn query(&self, sparql: &str) -> Result<Table> {
        self.query_with(sparql, true)
    }

    /// Run a SPARQL query (SELECT, ASK or CONSTRUCT). The query cannot change the graph.
    /// The query can use the prefixes in `PREFIXES` with no declaration.
    /// With `inferred` false, the query sees only the stored facts.
    pub fn query_with(&self, sparql: &str, inferred: bool) -> Result<Table> {
        let mut evaluator = SparqlEvaluator::new();
        for (name, iri) in PREFIXES {
            evaluator = evaluator
                .with_prefix(name, iri)
                .map_err(|e| Error::new(e.to_string()))?;
        }
        let mut query = evaluator.parse_query(sparql)?;
        // The query sees the stored facts and the inferred triples.
        let mut graphs = vec![GraphName::DefaultGraph];
        if inferred {
            graphs.push(NamedNode::new_unchecked(INFERRED_GRAPH).into());
        }
        query.dataset_mut().set_default_graph(graphs);
        let results = query.on_store(&self.store).execute()?;
        let mut table = Table::default();
        match results {
            QueryResults::Solutions(solutions) => {
                table.columns = solutions.variables().iter().map(|v| v.as_str().to_string()).collect();
                for solution in solutions.take(MAX_ROWS) {
                    let solution = solution?;
                    let row = table
                        .columns
                        .iter()
                        .map(|c| solution.get(c.as_str()).map(short_term).unwrap_or_default())
                        .collect();
                    table.rows.push(row);
                }
            }
            QueryResults::Boolean(value) => {
                table.columns = vec!["answer".to_string()];
                table.rows.push(vec![value.to_string()]);
            }
            QueryResults::Graph(triples) => {
                table.columns = vec!["subject".into(), "predicate".into(), "object".into()];
                for triple in triples.take(MAX_ROWS) {
                    let t = triple?;
                    table.rows.push(vec![
                        short_term(&t.subject.into()),
                        short_term(&t.predicate.into()),
                        short_term(&t.object),
                    ]);
                }
            }
        }
        Ok(table)
    }

    /// Some numbers about the graph.
    pub fn stats(&self) -> Result<Stats> {
        let count = |class: &str| self.subjects(&rdf::TYPE.into_owned(), &kg(class).into()).len();
        Ok(Stats {
            students: count("Student"),
            persons: count("Person"),
            places: count("Place"),
            triples: self.count_triples(GraphNameRef::DefaultGraph),
            inferred: self.count_triples(NamedNode::new_unchecked(INFERRED_GRAPH).as_ref().into()),
        })
    }

    fn count_triples(&self, graph: GraphNameRef<'_>) -> usize {
        self.store.quads_for_pattern(None, None, None, Some(graph)).count()
    }
}

fn lang_literal(text: &str, lang: &str) -> Result<Literal> {
    Literal::new_language_tagged_literal(text, lang).map_err(|e| Error::new(e.to_string()))
}

/// Get the short identifier (like `p3`) from a person IRI.
pub fn person_id(iri: &str) -> Option<&str> {
    iri.strip_prefix(PERSON).filter(|id| is_person_id(id))
}

/// A person identifier is `p` and then digits. This check keeps the IRIs safe.
pub fn is_person_id(id: &str) -> bool {
    id.len() > 1 && id.starts_with('p') && id[1..].chars().all(|c| c.is_ascii_digit())
}

fn person_node(id: &str) -> Result<NamedNode> {
    if !is_person_id(id) {
        return Err(Error::new(format!("'{id}' is not a person identifier.")));
    }
    Ok(NamedNode::new_unchecked(format!("{PERSON}{id}")))
}

fn short_term(term: &Term) -> String {
    match term {
        Term::NamedNode(n) => shorten(n.as_str()),
        Term::BlankNode(b) => format!("_:{}", b.as_str()),
        Term::Literal(l) => l.value().to_string(),
        #[allow(unreachable_patterns)]
        _ => term.to_string(),
    }
}
