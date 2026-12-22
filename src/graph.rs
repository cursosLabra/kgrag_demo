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

/// The namespace of our small vocabulary.
pub const KG: &str = "http://example.org/kg#";
/// The start of the IRIs of persons.
pub const PERSON: &str = "http://example.org/kg/person/";
/// The start of the IRIs of courses.
pub const COURSE: &str = "http://example.org/kg/course/";
/// The start of the IRIs of occupations that are not in Wikidata.
pub const OCCUPATION: &str = "http://example.org/kg/occupation/";
/// The start of the IRIs of institutions that are not in Wikidata.
pub const INSTITUTION: &str = "http://example.org/kg/institution/";

mod courses;
use courses::course_node;
pub use courses::{Course, CourseDetails, DEFAULT_COURSE, local_institution, local_occupation};

/// The prefixes that all SPARQL queries can use without a declaration.
pub const PREFIXES: [(&str, &str); 10] = [
    ("kg", KG),
    ("person", PERSON),
    ("course", COURSE),
    ("occupation", OCCUPATION),
    ("institution", INSTITUTION),
    ("place", crate::wikidata::LOCAL_PLACE),
    ("wd", crate::wikidata::WD_ENTITY),
    ("schema", crate::owl::SCHEMA_NS),
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
];

/// The maximum number of rows that a query gives back.
pub const MAX_ROWS: usize = 500;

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

/// What a merge of two persons did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MergeReport {
    /// The identifier of the person that stays.
    pub kept: String,
    /// The pairs (kept, removed) of all merges. The first pair is the one that the user asked.
    /// The next pairs are parents: a person has only one father and one mother.
    pub merged: Vec<(String, String)>,
    /// The values that we did not keep, because the kept person has another value.
    /// For example: `("p7", "name", "Juanito")`.
    pub dropped: Vec<(String, String, String)>,
}

/// What a merge will do, before we do it. We run the merge on a copy of the graph.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MergePreview {
    /// The merges and the dropped values, as `merge_persons` reports them.
    pub report: MergeReport,
    /// The stored facts that go away, as short text.
    pub removed: Vec<String>,
    /// The new stored facts, as short text.
    pub added: Vec<String>,
    /// The new inferred family links, as short text. For example: Ana kg:hasSibling Luis.
    pub new_inferred: Vec<String>,
    /// The inferred family links that go away.
    pub lost_inferred: Vec<String>,
    /// The names of the students that the merge joins. Two students are rarely the same person.
    pub students: Vec<String>,
}

/// The result of a SPARQL query, as a simple table of text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// The table as Markdown text. We give this text to the LLM.
    pub fn to_markdown(&self) -> String {
        if self.rows.is_empty() {
            return "(no results)".to_string();
        }
        let mut out = format!("| {} |\n", self.columns.join(" | "));
        out += &format!("|{}\n", "---|".repeat(self.columns.len()));
        for row in &self.rows {
            out += &format!("| {} |\n", row.join(" | "));
        }
        out
    }
}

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

    fn new_person(&self, name: Option<&str>, gender: Option<Gender>) -> Result<NamedNode> {
        let n = self.next_id.fetch_add(1, Ordering::SeqCst);
        let node = NamedNode::new_unchecked(format!("{PERSON}p{n}"));
        self.add(&node, &rdf::TYPE.into_owned(), kg("Person"))?;
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
            self.add(&node, &kg("name"), Literal::new_simple_literal(name))?;
        }
        if let Some(gender) = gender {
            self.add(&node, &kg("gender"), Literal::new_simple_literal(gender.as_str()))?;
        }
        Ok(node)
    }

    /// Add a new person. We keep only the first name. The name and the gender are not necessary.
    pub fn add_person(&self, name: Option<&str>, gender: Option<Gender>) -> Result<String> {
        let node = self.new_person(name, gender)?;
        self.changed()?;
        Ok(person_id(node.as_str()).unwrap_or_default().to_string())
    }

    /// Add a new person and enroll the person in the default course.
    /// If there is no course, we make the course "My class".
    pub fn add_student(&self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new("The name must not be empty."));
        }
        let course = self.default_course()?;
        let node = self.new_person(Some(name), None)?;
        self.add(&node, &kg("enrolledIn"), course_node(&course)?)?;
        self.changed()?;
        Ok(person_id(node.as_str()).unwrap_or_default().to_string())
    }

    /// Add many students. Each line of the text is one first name.
    pub fn add_students(&self, lines: &str) -> Result<usize> {
        let names: Vec<&str> = lines.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        for name in &names {
            self.add_student(name)?;
        }
        Ok(names.len())
    }

    /// All students, sorted by name.
    pub fn students(&self) -> Result<Vec<Person>> {
        let mut list: Vec<Person> = self
            .enrolled_persons()
            .iter()
            .filter_map(|node| self.read_person(node))
            .collect();
        list.sort_by_key(|p| (p.display_name().to_lowercase(), p.id.clone()));
        Ok(list)
    }

    /// All persons, sorted by name.
    pub fn people(&self) -> Vec<Person> {
        let mut list: Vec<Person> = self
            .subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
            .iter()
            .filter_map(|node| self.read_person(node))
            .collect();
        list.sort_by_key(|p| (p.display_name().to_lowercase(), p.id.clone()));
        list
    }

    /// The persons that are enrolled in at least one course, with no repetition.
    fn enrolled_persons(&self) -> Vec<NamedNode> {
        let mut found: Vec<NamedNode> = Vec::new();
        for quad in self
            .store
            .quads_for_pattern(
                None,
                Some((&kg("enrolledIn")).into()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .filter_map(|q| q.ok())
        {
            if let NamedOrBlankNode::NamedNode(n) = quad.subject
                && !found.contains(&n)
            {
                found.push(n);
            }
        }
        found
    }

    /// Find a person by the short identifier.
    pub fn person(&self, id: &str) -> Option<Person> {
        self.read_person(&person_node(id).ok()?)
    }

    fn read_person(&self, node: &NamedNode) -> Option<Person> {
        let is_person = self
            .objects(node, &rdf::TYPE.into_owned())
            .contains(&kg("Person").into());
        if !is_person {
            return None;
        }
        let birth_place = self
            .linked_persons(node, &kg("bornIn"))
            .first()
            .map(|p| self.read_place(p, true));
        Some(Person {
            id: person_id(node.as_str())?.to_string(),
            name: self.text(node, &kg("name"), None),
            gender: self.text(node, &kg("gender"), None).and_then(|g| Gender::parse(&g)),
            // A rule infers kg:Student from kg:enrolledIn. Here we read the stored link.
            is_student: !self.objects(node, &kg("enrolledIn")).is_empty(),
            birth_place,
            occupations: {
                let mut list: Vec<Place> = self
                    .linked_persons(node, &kg("occupation"))
                    .iter()
                    .map(|o| self.read_place(o, false))
                    .collect();
                list.sort_by(|a, b| a.label.cmp(&b.label));
                list
            },
        })
    }

    fn read_place(&self, node: &NamedNode, with_country: bool) -> Place {
        let label = rdfs::LABEL.into_owned();
        let country = if with_country {
            self.linked_persons(node, &kg("country"))
                .first()
                .map(|c| Box::new(self.read_place(c, false)))
        } else {
            None
        };
        Place {
            iri: node.as_str().to_string(),
            label: self
                .text(node, &label, Some("en"))
                .unwrap_or_else(|| node.as_str().to_string()),
            label_es: self.text(node, &label, Some("es")),
            description: self.text(node, &kg("description"), Some("en")),
            population: None,
            country,
        }
    }

    /// Add a relative to a person (a student or a relative). The name is not necessary.
    /// For example, add the father of the father of a student.
    /// Return the identifier of the new person.
    pub fn add_relative(&self, id: &str, relation: Relation, name: Option<&str>) -> Result<String> {
        let student = self.person_node_checked(id)?;
        let has_parent = kg("hasParent");
        // A person has one father and one mother.
        if relation.kind == Kind::Parent {
            let parents = self.linked_persons(&student, &has_parent);
            let same = parents.iter().find(|p| {
                relation.gender.is_some()
                    && self.text(p, &kg("gender"), None).as_deref() == relation.gender.map(Gender::as_str)
            });
            if let Some(parent) = same {
                let who = self.read_person(parent).map(|p| p.display_name()).unwrap_or_default();
                return Err(Error::new(format!(
                    "This person already has this parent: {who}. Change the name of {who} instead."
                )));
            }
            if parents.len() >= 2 {
                return Err(Error::new("This person already has two parents."));
            }
        }
        let relative = self.new_person(name, relation.gender)?;
        match relation.kind {
            Kind::Parent => self.add(&student, &has_parent, relative.clone())?,
            Kind::Child => self.add(&relative, &has_parent, student)?,
            Kind::Sibling => self.link_siblings(&student, &relative)?,
            Kind::Grandparent(side) => {
                let parent = self.parent_on_side(&student, side)?;
                self.add(&parent, &has_parent, relative.clone())?;
            }
            Kind::ParentSibling(side) => {
                let parent = self.parent_on_side(&student, side)?;
                self.link_siblings(&parent, &relative)?;
            }
        }
        self.changed()?;
        Ok(person_id(relative.as_str()).unwrap_or_default().to_string())
    }

    /// Add a person that is already in the graph as a relative of another person.
    /// For example, the father of Luis is the same man as the father of Ana.
    /// This is better than a new person and a merge later.
    pub fn link_relative(&self, id: &str, relation: Relation, existing: &str) -> Result<()> {
        let person = self.person_node_checked(id)?;
        let relative = self.person_node_checked(existing)?;
        if id == existing {
            return Err(Error::new("A person cannot be a relative of itself."));
        }
        let name = |n: &NamedNode| self.read_person(n).map(|p| p.display_name()).unwrap_or_default();
        // The gender of the relation must match the gender of the person.
        // If the person has no gender, the relation gives it.
        let mut new_gender = None;
        if let Some(gender) = relation.gender {
            match self.text(&relative, &kg("gender"), None) {
                Some(g) if g != gender.as_str() => {
                    return Err(Error::new(format!(
                        "{} has another gender. Choose another relation or another person.",
                        name(&relative)
                    )));
                }
                Some(_) => {}
                None => new_gender = Some(gender),
            }
        }
        let has_parent = kg("hasParent");
        self.with_undo(|| {
            if let Some(gender) = new_gender {
                self.add(&relative, &kg("gender"), Literal::new_simple_literal(gender.as_str()))?;
            }
            match relation.kind {
                Kind::Parent => {
                    let parents = self.linked_persons(&person, &has_parent);
                    if parents.contains(&relative) {
                        return Ok(());
                    }
                    let gender = self.text(&relative, &kg("gender"), None);
                    if let Some(same) = parents
                        .iter()
                        .find(|p| gender.is_some() && self.text(p, &kg("gender"), None) == gender)
                    {
                        return Err(Error::new(format!(
                            "{} already has this parent: {}. If they are the same person, merge them on the page of {}.",
                            name(&person),
                            name(same),
                            name(same)
                        )));
                    }
                    if parents.len() >= 2 {
                        return Err(Error::new("This person already has two parents."));
                    }
                    self.add(&person, &has_parent, relative.clone())
                }
                Kind::Child => self.add(&relative, &has_parent, person.clone()),
                Kind::Sibling => self.link_siblings(&person, &relative),
                Kind::Grandparent(side) => {
                    let parent = self.parent_on_side(&person, side)?;
                    if parent == relative {
                        return Err(Error::new("A parent cannot also be a grandparent of the same person."));
                    }
                    self.add(&parent, &has_parent, relative.clone())
                }
                Kind::ParentSibling(side) => {
                    let parent = self.parent_on_side(&person, side)?;
                    if parent == relative {
                        return Err(Error::new("A parent cannot also be an uncle or an aunt of the same person."));
                    }
                    self.link_siblings(&parent, &relative)
                }
            }
        })
    }

    /// Store one sibling link, from `a` to `b`.
    /// A rule in `rules/family.srl` infers the link from `b` to `a`.
    fn link_siblings(&self, a: &NamedNode, b: &NamedNode) -> Result<()> {
        self.add(a, &kg("hasSibling"), b.clone())
    }

    /// Find the father or the mother of a person.
    /// If we do not know this parent, we add a parent with no name.
    fn parent_on_side(&self, person: &NamedNode, side: Side) -> Result<NamedNode> {
        let gender = side.parent_gender();
        let known = self
            .linked_persons(person, &kg("hasParent"))
            .into_iter()
            .find(|p| self.text(p, &kg("gender"), None).as_deref() == Some(gender.as_str()));
        if let Some(parent) = known {
            return Ok(parent);
        }
        let parent = self.new_person(None, Some(gender))?;
        self.add(person, &kg("hasParent"), parent.clone())?;
        Ok(parent)
    }

    /// The node of a person. It is an error if there is no such person.
    fn person_node_checked(&self, id: &str) -> Result<NamedNode> {
        let node = person_node(id)?;
        if !self
            .objects(&node, &rdf::TYPE.into_owned())
            .contains(&kg("Person").into())
        {
            return Err(Error::new(format!("There is no person with the identifier '{id}'.")));
        }
        Ok(node)
    }

    /// All the known relatives of a person (a student or a relative), parents first.
    /// A relative with no gender gets a general name, for example "Child".
    pub fn relatives(&self, id: &str) -> Result<Vec<Relative>> {
        let person = self.person_node_checked(id)?;
        // The family rules (rules/family.srl) infer all these links. Here we only read them.
        let links = [
            ("hasParent", Kind::Parent),
            ("hasSibling", Kind::Sibling),
            ("hasChild", Kind::Child),
            ("hasGrandparentFatherSide", Kind::Grandparent(Side::Father)),
            ("hasGrandparentMotherSide", Kind::Grandparent(Side::Mother)),
            ("hasUncleOrAuntFatherSide", Kind::ParentSibling(Side::Father)),
            ("hasUncleOrAuntMotherSide", Kind::ParentSibling(Side::Mother)),
        ];
        let mut relatives: Vec<Relative> = Vec::new();
        for (property, kind) in links {
            for node in self.linked_any(&person, &kg(property)) {
                if let Some(relative) = self.read_person(&node) {
                    let relation = Relation {
                        kind,
                        gender: relative.gender,
                    };
                    relatives.push(Relative {
                        relation,
                        person: relative,
                    });
                }
            }
        }
        relatives.sort_by_key(|r| (r.relation.order(), r.person.id.clone()));
        relatives.dedup_by(|a, b| a.person.id == b.person.id && a.relation == b.relation);
        Ok(relatives)
    }

    /// Change the name of a person. An empty name removes the name.
    pub fn set_name(&self, id: &str, name: &str) -> Result<()> {
        let node = person_node(id)?;
        self.remove_all(&node, &kg("name"))?;
        if !name.trim().is_empty() {
            self.add(&node, &kg("name"), Literal::new_simple_literal(name.trim()))?;
        }
        self.changed()
    }

    /// Set or remove the gender of a person.
    /// The graph refuses a change that gives a person two fathers or two mothers.
    pub fn set_gender(&self, id: &str, gender: Option<Gender>) -> Result<()> {
        let node = self.person_node_checked(id)?;
        self.with_undo(|| {
            self.remove_all(&node, &kg("gender"))?;
            if let Some(gender) = gender {
                self.add(&node, &kg("gender"), Literal::new_simple_literal(gender.as_str()))?;
            }
            let two =
                self.query("ASK { ?c kg:hasParent ?a, ?b . ?a kg:gender ?g . ?b kg:gender ?g . FILTER(?a != ?b) }")?;
            if two.rows.first().and_then(|r| r.first()).map(String::as_str) == Some("true") {
                return Err(Error::new(
                    "After this change, a person has two fathers or two mothers. We did not change the graph.",
                ));
            }
            Ok(())
        })
    }

    /// Set the birth place of a person. We also store the data about the place.
    pub fn set_birth_place(&self, id: &str, place: &Place) -> Result<()> {
        let person = person_node(id)?;
        if self.read_person(&person).is_none() {
            return Err(Error::new(format!("There is no person with the identifier '{id}'.")));
        }
        let place_node = self.write_place(place)?;
        self.remove_all(&person, &kg("bornIn"))?;
        self.add(&person, &kg("bornIn"), place_node)?;
        self.changed()
    }

    /// Remove the birth place of a person.
    pub fn clear_birth_place(&self, id: &str) -> Result<()> {
        self.remove_all(&person_node(id)?, &kg("bornIn"))?;
        self.changed()
    }

    fn write_place(&self, place: &Place) -> Result<NamedNode> {
        let node = NamedNode::new(&place.iri).map_err(|e| Error::new(e.to_string()))?;
        let label = rdfs::LABEL.into_owned();
        self.remove_all(&node, &label)?;
        self.remove_all(&node, &kg("description"))?;
        self.add(&node, &rdf::TYPE.into_owned(), kg("Place"))?;
        self.add(&node, &label, lang_literal(&place.label, "en")?)?;
        if let Some(es) = &place.label_es {
            self.add(&node, &label, lang_literal(es, "es")?)?;
        }
        if let Some(description) = &place.description {
            self.add(&node, &kg("description"), lang_literal(description, "en")?)?;
        }
        if let Some(country) = &place.country {
            let country_node = self.write_place(country)?;
            self.add(&country_node, &rdf::TYPE.into_owned(), kg("Country"))?;
            self.remove_all(&node, &kg("country"))?;
            if country_node != node {
                self.add(&node, &kg("country"), country_node)?;
            }
        }
        Ok(node)
    }

    /// Remove a person and all the links to this person. The relatives stay.
    /// After that, we remove the parents with no name and no data, that we made for a link
    /// (for example, the father with no name of a grandfather).
    pub fn remove_person(&self, id: &str) -> Result<()> {
        let node = self.person_node_checked(id)?;
        self.remove_node(&node)?;
        self.remove_empty_persons()?;
        self.changed()
    }

    /// Remove a person and the family of the person. This is for a student who
    /// does not want to share the family data any more.
    /// We keep the relatives that are enrolled in a course or teach a course:
    /// they have their own data.
    pub fn remove_person_and_family(&self, id: &str) -> Result<()> {
        let node = self.person_node_checked(id)?;
        let mut to_remove = vec![node];
        for relative in self.relatives(id)? {
            let n = person_node(&relative.person.id)?;
            if !relative.person.is_student && !self.is_teacher(&n) {
                to_remove.push(n);
            }
        }
        for node in to_remove {
            self.remove_node(&node)?;
        }
        self.remove_empty_persons()?;
        self.changed()
    }

    /// `true` if the person teaches a course.
    fn is_teacher(&self, node: &NamedNode) -> bool {
        !self.subjects(&kg("teacher"), &node.clone().into()).is_empty()
    }

    fn remove_node(&self, node: &NamedNode) -> Result<()> {
        let mut quads: Vec<Quad> = self
            .store
            .quads_for_pattern(Some(node.into()), None, None, Some(GraphNameRef::DefaultGraph))
            .collect::<std::result::Result<_, _>>()?;
        let as_object: Term = node.clone().into();
        quads.extend(
            self.store
                .quads_for_pattern(None, None, Some((&as_object).into()), Some(GraphNameRef::DefaultGraph))
                .collect::<std::result::Result<Vec<_>, _>>()?,
        );
        for quad in quads {
            self.store.remove(&quad)?;
        }
        Ok(())
    }

    /// A person with no name, no data and no links is not useful. We remove it.
    /// Such persons come from links, for example the father with no name of a grandfather.
    fn remove_empty_persons(&self) -> Result<()> {
        loop {
            let empty: Vec<NamedNode> = self
                .subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
                .into_iter()
                .filter(|p| {
                    let own = self
                        .store
                        .quads_for_pattern(Some(p.into()), None, None, Some(GraphNameRef::DefaultGraph))
                        .filter_map(|q| q.ok())
                        .all(|q| {
                            q.predicate.as_str() == rdf::TYPE.as_str() || q.predicate.as_str() == kg("gender").as_str()
                        });
                    let as_object: Term = p.clone().into();
                    let linked = self
                        .store
                        .quads_for_pattern(None, None, Some((&as_object).into()), Some(GraphNameRef::DefaultGraph))
                        .next()
                        .is_some();
                    own && !linked
                })
                .collect();
            if empty.is_empty() {
                return Ok(());
            }
            for node in empty {
                self.remove_node(&node)?;
            }
        }
    }

    // ----- Merge -----

    /// All persons, with their relations to the students, for example (father, "Ana").
    /// A student has no relation to itself in the list. Sorted by name.
    pub fn people_with_roles(&self) -> Result<Vec<PersonWithRoles>> {
        let mut people: Vec<PersonWithRoles> = self
            .subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
            .iter()
            .filter_map(|n| self.read_person(n))
            .map(|p| (p, Vec::new()))
            .collect();
        for student in self.students()? {
            for r in self.relatives(&student.id)? {
                if let Some((_, roles)) = people.iter_mut().find(|(p, _)| p.id == r.person.id) {
                    roles.push((r.relation, student.display_name()));
                }
            }
        }
        people.sort_by_key(|(p, _)| (p.display_name().to_lowercase(), p.id.clone()));
        Ok(people)
    }

    /// Two persons in the graph are the same person. For example, the father of Ana and
    /// the father of Luis. We keep `keep` and move all the facts of `other` to it.
    ///
    /// - A link to or from `other` becomes a link to or from `keep`.
    /// - A name, a gender or a birth place: if `keep` has no value, it gets the value of `other`.
    ///   If both have different values, we keep the value of `keep` and report the other value.
    /// - A person has one father and one mother. If the merged person now has two fathers,
    ///   these two persons are also the same. We merge them too, and so on.
    ///
    /// We refuse the merge if the two persons have different genders, or if the graph links
    /// them (for example, siblings or a parent and a child). Then they are different persons.
    /// If the merge makes a person an ancestor of itself, we undo it.
    pub fn merge_persons(&self, keep: &str, other: &str) -> Result<MergeReport> {
        self.with_undo(|| {
            let mut report = MergeReport {
                kept: keep.to_string(),
                ..MergeReport::default()
            };
            self.merge_all(keep, other, &mut report)?;
            Ok(report)
        })
    }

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

    /// Show what `merge_persons` will do, with no change to the graph.
    pub fn preview_merge(&self, keep: &str, other: &str) -> Result<MergePreview> {
        let copy = self.copy()?;
        let declared_before = self.declared_triples();
        let inferred_before = self.inferred_triples();
        let report = copy.merge_persons(keep, other)?;
        let declared_after = copy.declared_triples();
        let inferred_after = copy.inferred_triples();
        // The names come from this graph: it still has the removed persons.
        let text = |t: &(String, String, String)| self.triple_text(t);
        let mut removed: Vec<String> = declared_before.difference(&declared_after).map(text).collect();
        let mut added: Vec<String> = declared_after.difference(&declared_before).map(text).collect();
        let mut new_inferred: Vec<String> = inferred_after
            .difference(&inferred_before)
            .filter(|(s, _, o)| s.starts_with(PERSON) && o.starts_with(PERSON))
            .map(text)
            .collect();
        let mut lost_inferred: Vec<String> = inferred_before
            .difference(&inferred_after)
            .filter(|(s, _, o)| s.starts_with(PERSON) && o.starts_with(PERSON))
            .map(text)
            .collect();
        removed.sort();
        added.sort();
        new_inferred.sort();
        lost_inferred.sort();
        let students = report
            .merged
            .iter()
            .flat_map(|(a, b)| [a, b])
            .filter_map(|id| self.person(id))
            .filter(|p| p.is_student)
            .map(|p| p.display_name())
            .collect();
        Ok(MergePreview {
            report,
            removed,
            added,
            new_inferred,
            lost_inferred,
            students,
        })
    }

    /// The stored facts with full IRIs: (subject, predicate, object). Literals are in quotes.
    fn declared_triples(&self) -> std::collections::HashSet<(String, String, String)> {
        self.store
            .quads_for_pattern(None, None, None, Some(GraphNameRef::DefaultGraph))
            .filter_map(|q| q.ok())
            .filter_map(|q| match q.subject {
                NamedOrBlankNode::NamedNode(s) => {
                    let o = match &q.object {
                        Term::NamedNode(n) => n.as_str().to_string(),
                        other => other.to_string(),
                    };
                    Some((s.into_string(), q.predicate.into_string(), o))
                }
                _ => None,
            })
            .collect()
    }

    /// A triple as short text. A person has the name and the identifier: Ana (person:p1).
    fn triple_text(&self, (s, p, o): &(String, String, String)) -> String {
        let node = |iri: &str| -> String {
            match person_id(iri).and_then(|id| self.person(id)) {
                Some(person) => format!("{} (person:{})", person.display_name(), person.id),
                None if iri.starts_with('"') => iri.to_string(),
                None => shorten(iri),
            }
        };
        format!("{} {} {}", node(s), shorten(p), node(o))
    }

    /// Merge two persons, then the parents with the same gender, as long as there are such pairs.
    fn merge_all(&self, keep: &str, other: &str, report: &mut MergeReport) -> Result<()> {
        let mut todo = vec![(keep.to_string(), other.to_string())];
        while let Some((keep, other)) = todo.pop() {
            // The parents of `keep` before the merge. In the next merges, they stay.
            let before: Vec<String> = self
                .linked_persons(&person_node(&keep)?, &kg("hasParent"))
                .iter()
                .filter_map(|p| person_id(p.as_str()).map(String::from))
                .collect();
            self.merge_two(&keep, &other, report)?;
            report.merged.push((keep.clone(), other.clone()));
            // The inferred links (for example new siblings) are necessary for the next checks.
            self.refresh_inferences()?;
            // The children of the merged person can now have two fathers or two mothers.
            let node = person_node(&keep)?;
            let mut persons = self.subjects(&kg("hasParent"), &node.clone().into());
            persons.push(node);
            for person in persons {
                let parents = self.linked_persons(&person, &kg("hasParent"));
                for gender in [Gender::Male, Gender::Female] {
                    let same: Vec<&NamedNode> = parents
                        .iter()
                        .filter(|p| self.text(p, &kg("gender"), None).as_deref() == Some(gender.as_str()))
                        .collect();
                    if let [a, b, ..] = same.as_slice() {
                        let (a, b) = (person_id(a.as_str()), person_id(b.as_str()));
                        if let (Some(a), Some(b)) = (a, b) {
                            let pair = if before.iter().any(|p| p == b) { (b, a) } else { (a, b) };
                            todo.push((pair.0.to_string(), pair.1.to_string()));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Move all the facts of `other` to `keep`, then remove `other`.
    fn merge_two(&self, keep: &str, other: &str, report: &mut MergeReport) -> Result<()> {
        if keep == other {
            return Err(Error::new(
                "A person is always the same as itself. Choose another person.",
            ));
        }
        let a = self.person_node_checked(keep)?;
        let b = self.person_node_checked(other)?;
        let name_of = |n: &NamedNode, id: &str| {
            self.read_person(n)
                .map(|p| p.display_name())
                .unwrap_or_else(|| id.to_string())
        };
        let (a_name, b_name) = (name_of(&a, keep), name_of(&b, other));
        let gender = kg("gender");
        if let (Some(x), Some(y)) = (self.text(&a, &gender, None), self.text(&b, &gender, None))
            && x != y
        {
            return Err(Error::new(format!(
                "{a_name} and {b_name} have different genders. They cannot be the same person."
            )));
        }
        // A link between the two persons (declared or inferred) shows that they are different.
        let links = self.query(&format!(
            "SELECT DISTINCT ?p WHERE {{ {{ <{a}> ?p <{b}> }} UNION {{ <{b}> ?p <{a}> }} FILTER(?p NOT IN (kg:hasClassmate, kg:hasTeacher, kg:teacher)) }}",
            a = a.as_str(),
            b = b.as_str()
        ))?;
        if let Some(row) = links.rows.first() {
            return Err(Error::new(format!(
                "The graph links {a_name} and {b_name} ({link}). They are different persons.",
                link = row[0]
            )));
        }
        // The facts about `other`.
        let single = [kg("name"), kg("gender"), kg("bornIn")];
        let facts: Vec<Quad> = self
            .store
            .quads_for_pattern(Some((&b).into()), None, None, Some(GraphNameRef::DefaultGraph))
            .collect::<std::result::Result<_, _>>()?;
        for quad in facts {
            let predicate = NamedNode::new_unchecked(quad.predicate.as_str());
            if single.contains(&predicate) {
                let current = self.objects(&a, &predicate);
                if current.is_empty() {
                    self.add(&a, &predicate, quad.object.clone())?;
                } else if !current.contains(&quad.object) {
                    report.dropped.push((
                        other.to_string(),
                        predicate.as_str().trim_start_matches(KG).to_string(),
                        short_term(&quad.object),
                    ));
                }
            } else {
                self.add(&a, &predicate, quad.object.clone())?;
            }
        }
        // The links to `other`.
        let as_object: Term = b.clone().into();
        let links: Vec<Quad> = self
            .store
            .quads_for_pattern(None, None, Some((&as_object).into()), Some(GraphNameRef::DefaultGraph))
            .collect::<std::result::Result<_, _>>()?;
        for quad in links {
            if let NamedOrBlankNode::NamedNode(subject) = &quad.subject {
                self.add(subject, &NamedNode::new_unchecked(quad.predicate.as_str()), a.clone())?;
            }
        }
        self.remove_node(&b)
    }

    // ----- Regions -----

    /// Store the hierarchy of places from Wikidata as `kg:locatedIn` links.
    /// We add the names of the larger places. We do not change places that have names.
    pub fn add_hierarchy(&self, hierarchy: &Hierarchy) -> Result<()> {
        let label = rdfs::LABEL.into_owned();
        for place in hierarchy.places.values() {
            let node = NamedNode::new(&place.iri).map_err(|e| Error::new(e.to_string()))?;
            self.add(&node, &rdf::TYPE.into_owned(), kg("Place"))?;
            if self.objects(&node, &label).is_empty() {
                self.add(&node, &label, lang_literal(&place.label, "en")?)?;
                if let Some(es) = &place.label_es {
                    self.add(&node, &label, lang_literal(es, "es")?)?;
                }
            }
        }
        for (child, parent) in &hierarchy.links {
            let child = NamedNode::new_unchecked(format!("{}{child}", crate::wikidata::WD_ENTITY));
            let parent = NamedNode::new_unchecked(format!("{}{parent}", crate::wikidata::WD_ENTITY));
            self.add(&child, &kg("locatedIn"), parent)?;
        }
        self.changed()
    }

    /// All the places that contain a place, the smallest first. They come from `kg:locatedIn`.
    pub fn place_ancestors(&self, place_iri: &str) -> Vec<Place> {
        ancestors_in_order(place_iri, |iri| {
            self.linked_persons(&NamedNode::new_unchecked(iri), &kg("locatedIn"))
                .into_iter()
                .map(|n| n.as_str().to_string())
                .collect()
        })
        .into_iter()
        .map(|iri| self.read_place(&NamedNode::new_unchecked(iri), false))
        .collect()
    }

    /// The Wikidata identifiers of the birth places that have no `kg:locatedIn` link yet.
    pub fn birth_places_without_hierarchy(&self) -> Vec<String> {
        let mut qids: Vec<String> = Vec::new();
        for quad in self
            .store
            .quads_for_pattern(
                None,
                Some((&kg("bornIn")).into()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .filter_map(|q| q.ok())
        {
            let Term::NamedNode(place) = quad.object else { continue };
            if self.objects(&place, &kg("locatedIn")).is_empty()
                && let Some(qid) = qid_from_iri(place.as_str())
                && !qids.iter().any(|q| q == qid)
            {
                qids.push(qid.to_string());
            }
        }
        qids
    }

    /// All the persons with this first name. We ignore case and accents.
    pub fn persons_named(&self, name: &str) -> Vec<Person> {
        let wanted = normalize(name);
        self.subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
            .iter()
            .filter_map(|n| self.read_person(n))
            .filter(|p| p.name.as_deref().is_some_and(|n| normalize(n) == wanted))
            .collect()
    }

    /// All the places with this name, in English or in Spanish. We ignore case and accents.
    pub fn places_named(&self, name: &str) -> Vec<Place> {
        let wanted = normalize(name);
        self.subjects(&rdf::TYPE.into_owned(), &kg("Place").into())
            .iter()
            .map(|n| self.read_place(n, true))
            .filter(|p| p.names().iter().any(|n| normalize(n) == wanted))
            .collect()
    }

    // ----- Queries -----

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

    /// All facts about the students as simple text, one fact on each line.
    /// The chat uses this text when a SPARQL query does not work.
    pub fn facts_text(&self) -> Result<String> {
        let mut out = String::new();
        for student in self.students()? {
            out += &format!("Student {}\n", person_line(&student));
            for relative in self.relatives(&student.id)? {
                out += &format!(
                    "  - {} of {}: {}\n",
                    relative.relation,
                    student.display_name(),
                    person_line(&relative.person)
                );
            }
        }
        // Links that the lines above do not show, for example the parents of a grandparent.
        let mut known: Vec<String> = Vec::new();
        for student in self.students()? {
            known.push(student.id.clone());
            known.extend(self.relatives(&student.id)?.into_iter().map(|r| r.person.id));
        }
        let mut other = String::new();
        for (link, text) in [("hasParent", "has the parent"), ("hasSibling", "has the sibling")] {
            for quad in self
                .store
                .quads_for_pattern(None, Some((&kg(link)).into()), None, Some(GraphNameRef::DefaultGraph))
                .filter_map(|q| q.ok())
            {
                let (NamedOrBlankNode::NamedNode(a), Term::NamedNode(b)) = (quad.subject, quad.object) else {
                    continue;
                };
                let (Some(a), Some(b)) = (self.read_person(&a), self.read_person(&b)) else {
                    continue;
                };
                if known.contains(&a.id) && known.contains(&b.id) {
                    continue;
                }
                other += &format!("- {} {text} {}\n", person_line(&a), person_line(&b));
            }
        }
        if !other.is_empty() {
            out += &format!("\nOTHER FAMILY LINKS\n{other}");
        }
        // The persons that are not in the family of a student, for example a teacher.
        let alone: Vec<String> = self
            .people()
            .iter()
            .filter(|p| !known.contains(&p.id))
            .map(|p| format!("- {}\n", person_line(p)))
            .collect();
        if !alone.is_empty() {
            out += &format!("\nOTHER PEOPLE\n{}", alone.concat());
        }
        // The courses, with the teacher and the students.
        let mut courses = String::new();
        for course in self.courses() {
            let mut parts = vec![format!("{} [course:{}]", course.name, course.id)];
            if let Some(year) = &course.year {
                parts.push(format!("year {year}"));
            }
            if let Some(i) = &course.institution {
                parts.push(format!("institution {} [{}]", i.label, shorten(&i.iri)));
            }
            if let Some(l) = &course.location {
                parts.push(format!("in {} [{}]", l.display_name(), shorten(&l.iri)));
            }
            if let Some(t) = &course.teacher {
                parts.push(format!("teacher {} [person:{}]", t.display_name(), t.id));
            }
            let students: Vec<String> = self
                .course_students(&course.id)?
                .iter()
                .map(|s| format!("{} [person:{}]", s.display_name(), s.id))
                .collect();
            parts.push(format!("students: {}", students.join(", ")));
            courses += &format!("- {}\n", parts.join("; "));
        }
        if !courses.is_empty() {
            out += &format!("\nCOURSES\n{courses}");
        }
        // The regions of the birth places. They help with questions like "Who was born in Andalusia?".
        let mut places: Vec<Place> = Vec::new();
        for quad in self
            .store
            .quads_for_pattern(
                None,
                Some((&kg("bornIn")).into()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .filter_map(|q| q.ok())
        {
            if let Term::NamedNode(node) = quad.object
                && !places.iter().any(|p| p.iri == node.as_str())
            {
                places.push(self.read_place(&node, false));
            }
        }
        places.sort_by(|a, b| a.label.cmp(&b.label));
        let mut lines = String::new();
        for place in places {
            let ancestors = self.place_ancestors(&place.iri);
            if !ancestors.is_empty() {
                let names: Vec<String> = ancestors.iter().map(both_names).collect();
                lines += &format!(
                    "- {} [{}] is in: {}\n",
                    both_names(&place),
                    shorten(&place.iri),
                    names.join(", ")
                );
            }
        }
        if !lines.is_empty() {
            out += &format!("\nPLACES (from Wikidata)\n{lines}");
        }
        Ok(out)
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

fn person_line(person: &Person) -> String {
    let place = match &person.birth_place {
        Some(place) => format!("born in {} [{}]", place.display_name(), shorten(&place.iri)),
        None => "birth place unknown".to_string(),
    };
    let mut line = format!("{} [person:{}]: {}", person.display_name(), person.id, place);
    if !person.occupations.is_empty() {
        let jobs: Vec<String> = person
            .occupations
            .iter()
            .map(|o| format!("{} [{}]", both_names(o), shorten(&o.iri)))
            .collect();
        line += &format!("; occupation: {}", jobs.join(", "));
    }
    line
}

/// A place name in English, with the Spanish name if it is different.
fn both_names(place: &Place) -> String {
    match &place.label_es {
        Some(es) if *es != place.label => format!("{} ({es})", place.label),
        _ => place.label.clone(),
    }
}

/// Make a text easy to compare: lower case, no accents, no punctuation, single spaces.
pub fn normalize(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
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

/// Write an IRI with a short prefix, for example `wd:Q29`.
pub fn shorten(iri: &str) -> String {
    for (name, base) in PREFIXES {
        if let Some(rest) = iri.strip_prefix(base)
            && !rest.is_empty()
            && !rest.contains(['/', '#'])
        {
            return format!("{name}:{rest}");
        }
    }
    iri.to_string()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relation::{Gender::*, Kind::*};
    use crate::wikidata::WD_ENTITY;

    fn father() -> Relation {
        Relation::new(Kind::Parent, Gender::Male)
    }

    fn mother() -> Relation {
        Relation::new(Kind::Parent, Gender::Female)
    }

    fn ask(g: &FamilyGraph, query: &str) -> bool {
        g.query(query).unwrap().rows[0][0] == "true"
    }

    /// Ana and Luis are students. The father of Ana is Juan, born in Madrid.
    /// The father of Luis has no name, but he was born in Lima. Both fathers have a mother.
    fn two_families() -> (FamilyGraph, [String; 6]) {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        let luis = g.add_student("Luis").unwrap();
        let juan = g.add_relative(&ana, father(), Some("Juan")).unwrap();
        let other = g.add_relative(&luis, father(), None).unwrap();
        g.set_birth_place(&juan, &crate::fakes::madrid()).unwrap();
        g.set_birth_place(&other, &crate::fakes::lima()).unwrap();
        let rosa = g.add_relative(&juan, mother(), Some("Rosa")).unwrap();
        let rosi = g.add_relative(&other, mother(), Some("Rosi")).unwrap();
        (g, [ana, luis, juan, other, rosa, rosi])
    }

    #[test]
    fn the_preview_shows_the_changes_and_changes_nothing() {
        let (g, [ana, luis, juan, other, ..]) = two_families();
        let before = g.to_turtle().unwrap();
        let preview = g.preview_merge(&juan, &other).unwrap();
        assert_eq!(g.to_turtle().unwrap(), before);
        assert_eq!(preview.report.merged.len(), 2);
        assert!(preview.students.is_empty());
        let luis_text = format!("Luis (person:{luis}) kg:hasParent");
        assert!(
            preview
                .removed
                .contains(&format!("{luis_text} (no name) (person:{other})")),
            "{:#?}",
            preview.removed
        );
        assert!(
            preview.added.contains(&format!("{luis_text} Juan (person:{juan})")),
            "{:#?}",
            preview.added
        );
        assert!(
            preview.removed.iter().any(|f| f.contains("kg:name \"Rosi\"")),
            "{:#?}",
            preview.removed
        );
        assert!(
            preview
                .new_inferred
                .contains(&format!("Ana (person:{ana}) kg:hasSibling Luis (person:{luis})")),
            "{:#?}",
            preview.new_inferred
        );
    }

    #[test]
    fn a_merge_of_two_students_shows_a_warning() {
        // This was the error: the merge joined two students and then their families.
        let (g, [ana, luis, ..]) = two_families();
        let preview = g.preview_merge(&ana, &luis).unwrap();
        assert_eq!(preview.students, ["Ana", "Luis"]);
        assert_eq!(preview.report.merged.len(), 3);
        assert!(g.person(&luis).is_some());
        assert!(
            preview
                .lost_inferred
                .iter()
                .any(|f| f.starts_with("Luis (person:") && f.contains("kg:hasGrandmother Rosi")),
            "{:#?}",
            preview.lost_inferred
        );
    }

    #[test]
    fn an_existing_person_can_be_a_relative() {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        let luis = g.add_student("Luis").unwrap();
        let juan = g.add_relative(&ana, father(), Some("Juan")).unwrap();
        g.link_relative(&luis, father(), &juan).unwrap();
        assert!(ask(
            &g,
            "ASK { ?a kg:name 'Ana' ; kg:hasSibling ?b . ?b kg:name 'Luis' }"
        ));
        // The same link again changes nothing.
        g.link_relative(&luis, father(), &juan).unwrap();
        // Another father, another gender, or a cycle: an error, and no change.
        let pepe = g
            .add_relative(&ana, Relation::new(Kind::Sibling, Gender::Male), Some("Pepe"))
            .unwrap();
        assert!(
            g.link_relative(&luis, father(), &pepe)
                .unwrap_err()
                .0
                .contains("already has this parent")
        );
        assert!(
            g.link_relative(&luis, mother(), &juan)
                .unwrap_err()
                .0
                .contains("another gender")
        );
        let before = g.to_turtle().unwrap();
        let e = g.link_relative(&juan, father(), &ana).unwrap_err();
        assert!(e.0.contains("ancestor of itself"), "{}", e.0);
        assert_eq!(g.to_turtle().unwrap(), before, "Ana must not get a gender");
        assert!(g.link_relative(&ana, father(), &ana).is_err());
        // A grandmother that is already in the graph.
        let rosa = g.add_relative(&juan, mother(), Some("Rosa")).unwrap();
        let eva = g.add_student("Eva").unwrap();
        g.link_relative(
            &eva,
            Relation::new(Kind::Grandparent(Side::Mother), Gender::Female),
            &rosa,
        )
        .unwrap();
        assert!(ask(
            &g,
            "ASK { ?e kg:name 'Eva' ; kg:hasGrandmother ?r . ?r kg:name 'Rosa' }"
        ));
    }

    #[test]
    fn two_persons_become_one_and_the_rules_find_new_siblings() {
        let (g, [ana, luis, juan, other, rosa, rosi]) = two_families();
        assert!(!ask(
            &g,
            "ASK { ?a kg:name 'Ana' ; kg:hasSibling ?b . ?b kg:name 'Luis' }"
        ));
        let report = g.merge_persons(&juan, &other).unwrap();
        // The mothers of the two fathers are also the same person.
        assert_eq!(
            report.merged,
            [(juan.clone(), other.clone()), (rosa.clone(), rosi.clone())]
        );
        // Juan keeps his name and his birth place. The other values are in the report.
        assert_eq!(
            report.dropped,
            [
                (other.clone(), "bornIn".to_string(), "wd:Q2868".to_string()),
                (rosi.clone(), "name".to_string(), "Rosi".to_string()),
            ]
        );
        assert!(g.person(&other).is_none() && g.person(&rosi).is_none());
        let father_of_luis: Vec<String> = g
            .relatives(&luis)
            .unwrap()
            .into_iter()
            .filter(|r| r.relation.kind == Kind::Parent)
            .map(|r| r.person.id)
            .collect();
        assert_eq!(father_of_luis, std::slice::from_ref(&juan));
        // The new rule: two persons with the same parent are siblings.
        assert!(ask(
            &g,
            "ASK { ?a kg:name 'Ana' ; kg:hasSibling ?b . ?b kg:name 'Luis' }"
        ));
        assert!(ask(
            &g,
            "ASK { ?l kg:name 'Luis' ; kg:hasGrandparent ?r . ?r kg:name 'Rosa' }"
        ));
        let _ = ana;
    }

    #[test]
    fn a_name_of_the_other_person_fills_an_empty_name() {
        let (g, [_, _, juan, other, ..]) = two_families();
        g.merge_persons(&other, &juan).unwrap();
        assert_eq!(g.person(&other).unwrap().name.as_deref(), Some("Juan"));
    }

    #[test]
    fn different_persons_cannot_merge() {
        let (g, [ana, luis, juan, _, rosa, _]) = two_families();
        let e = |a: &str, b: &str| g.merge_persons(a, b).unwrap_err().0;
        assert!(e(&juan, &rosa).contains("different genders"));
        assert!(e(&ana, &ana).contains("same as itself"));
        // A parent and a child, or two siblings, are linked in the graph.
        assert!(
            e(&ana, &rosa).contains("They are different persons"),
            "{}",
            e(&ana, &rosa)
        );
        let eva = g
            .add_relative(&ana, Relation::new(Kind::Sibling, Gender::Female), Some("Eva"))
            .unwrap();
        assert!(e(&ana, &eva).contains("kg:hasSibling"));
        assert!(e(&luis, "p999").contains("no person"));
    }

    #[test]
    fn a_failed_merge_changes_nothing() {
        let (g, [_, _, juan, other, rosa, rosi]) = two_families();
        // The two mothers are sisters. Thus they are different persons, and the fathers too.
        g.add_relative(&rosa, Relation::new(Kind::Sibling, Gender::Female), None)
            .unwrap();
        g.store
            .insert(&Quad::new(
                person_node(&rosa).unwrap(),
                kg("hasSibling"),
                person_node(&rosi).unwrap(),
                GraphNameRef::DefaultGraph,
            ))
            .unwrap();
        g.refresh_inferences().unwrap();
        let before = g.to_turtle().unwrap();
        let e = g.merge_persons(&juan, &other).unwrap_err();
        assert!(e.0.contains("They are different persons"), "{}", e.0);
        assert_eq!(g.to_turtle().unwrap(), before);
        assert!(g.person(&other).is_some());
    }

    fn spain() -> Place {
        Place {
            iri: format!("{WD_ENTITY}Q29"),
            label: "Spain".into(),
            label_es: Some("España".into()),
            ..Default::default()
        }
    }

    fn madrid() -> Place {
        Place {
            iri: format!("{WD_ENTITY}Q2807"),
            label: "Madrid".into(),
            label_es: Some("Madrid".into()),
            description: Some("capital of Spain".into()),
            population: None,
            country: Some(Box::new(spain())),
        }
    }

    fn graph() -> FamilyGraph {
        FamilyGraph::in_memory().unwrap()
    }

    #[test]
    fn a_new_graph_has_no_students() {
        assert!(graph().students().unwrap().is_empty());
    }

    #[test]
    fn we_add_a_student_with_only_a_first_name() {
        let g = graph();
        let id = g.add_student("  Ana ").unwrap();
        let students = g.students().unwrap();
        assert_eq!(students.len(), 1);
        assert_eq!(students[0].id, id);
        assert_eq!(students[0].name.as_deref(), Some("Ana"));
        assert!(students[0].is_student);
        assert_eq!(students[0].birth_place, None);
    }

    #[test]
    fn an_empty_name_is_an_error() {
        assert!(graph().add_student("   ").is_err());
    }

    #[test]
    fn we_add_many_students_from_lines_and_sort_them() {
        let g = graph();
        assert_eq!(g.add_students("Luis\n\n  ana\nBea\n").unwrap(), 3);
        let names: Vec<String> = g.students().unwrap().iter().map(|s| s.display_name()).collect();
        assert_eq!(names, ["ana", "Bea", "Luis"]);
    }

    #[test]
    fn each_person_gets_a_new_identifier() {
        let g = graph();
        let a = g.add_student("Ana").unwrap();
        let b = g.add_student("Ana").unwrap();
        assert_ne!(a, b);
        assert!(is_person_id(&a));
    }

    #[test]
    fn we_add_parents_siblings_and_children() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Parent, Female), Some("Rosa"))
            .unwrap();
        g.add_relative(&ana, Relation::new(Parent, Male), Some("Juan")).unwrap();
        g.add_relative(&ana, Relation::new(Sibling, Male), Some("Leo")).unwrap();
        g.add_relative(&ana, Relation::new(Child, Female), None).unwrap();
        let list: Vec<(String, String)> = g
            .relatives(&ana)
            .unwrap()
            .into_iter()
            .map(|r| (r.relation.label(), r.person.display_name()))
            .collect();
        assert_eq!(
            list,
            [
                ("Father".to_string(), "Juan".to_string()),
                ("Mother".into(), "Rosa".into()),
                ("Brother".into(), "Leo".into()),
                ("Daughter".into(), "(no name)".into()),
            ]
        );
    }

    #[test]
    fn a_grandparent_uses_the_known_parent() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Parent, Male), Some("Juan")).unwrap();
        g.add_relative(&ana, Relation::new(Grandparent(Side::Father), Female), Some("Carmen"))
            .unwrap();
        let rows = g.query("SELECT ?g WHERE { ?s kg:name 'Ana' ; kg:hasParent ?p . ?p kg:name 'Juan' ; kg:hasParent ?gp . ?gp kg:name ?g }").unwrap();
        assert_eq!(rows.rows, vec![vec!["Carmen".to_string()]]);
    }

    #[test]
    fn a_grandparent_with_no_known_parent_makes_a_parent_with_no_name() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Grandparent(Side::Mother), Male), Some("Pedro"))
            .unwrap();
        g.add_relative(&ana, Relation::new(ParentSibling(Side::Mother), Female), Some("Eva"))
            .unwrap();
        let labels: Vec<String> = g
            .relatives(&ana)
            .unwrap()
            .iter()
            .map(|r| format!("{}={}", r.relation, r.person.display_name()))
            .collect();
        assert_eq!(
            labels,
            [
                "Mother=(no name)",
                "Grandfather (mother side)=Pedro",
                "Aunt (mother side)=Eva"
            ]
        );
    }

    #[test]
    fn siblings_link_both_ways() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Sibling, Female), Some("Sara"))
            .unwrap();
        let t = g
            .query("ASK { ?a kg:name 'Ana' . ?b kg:name 'Sara' . ?a kg:hasSibling ?b . ?b kg:hasSibling ?a }")
            .unwrap();
        assert_eq!(t.rows, vec![vec!["true".to_string()]]);
    }

    #[test]
    fn a_relative_needs_a_real_student() {
        let g = graph();
        assert!(g.add_relative("p99", Relation::new(Parent, Male), None).is_err());
        assert!(g.add_relative("bad id", Relation::new(Parent, Male), None).is_err());
    }

    #[test]
    fn we_set_a_birth_place_with_its_country() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let place = g.person(&ana).unwrap().birth_place.unwrap();
        assert_eq!(place.label, "Madrid");
        assert_eq!(place.description.as_deref(), Some("capital of Spain"));
        assert_eq!(place.country.as_ref().unwrap().label, "Spain");
        assert_eq!(place.country.as_ref().unwrap().label_es.as_deref(), Some("España"));
        assert_eq!(place.display_name(), "Madrid (Spain)");
    }

    #[test]
    fn a_new_birth_place_replaces_the_old_one() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        g.set_birth_place(&ana, &Place::local("Toledo")).unwrap();
        assert_eq!(g.person(&ana).unwrap().birth_place.unwrap().label, "Toledo");
        g.clear_birth_place(&ana).unwrap();
        assert_eq!(g.person(&ana).unwrap().birth_place, None);
    }

    #[test]
    fn sparql_finds_students_by_country() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.add_student("Luis").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let t = g
            .query("SELECT ?name WHERE { ?s a kg:Student ; kg:name ?name ; kg:bornIn/kg:country wd:Q29 }")
            .unwrap();
        assert_eq!(t.columns, ["name"]);
        assert_eq!(t.rows, vec![vec!["Ana".to_string()]]);
    }

    #[test]
    fn a_query_cannot_change_the_graph() {
        let g = graph();
        assert!(g.query("INSERT DATA { kg:a kg:b kg:c }").is_err());
    }

    #[test]
    fn iris_in_results_are_short() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let t = g.query("SELECT ?s ?place WHERE { ?s kg:bornIn ?place }").unwrap();
        assert_eq!(t.rows, vec![vec![format!("person:{ana}"), "wd:Q2807".to_string()]]);
    }

    #[test]
    fn removing_a_relative_keeps_the_other_relatives() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        let father = g.add_relative(&ana, Relation::new(Parent, Male), Some("Juan")).unwrap();
        g.add_relative(&ana, Relation::new(Grandparent(Side::Father), Male), Some("Paco"))
            .unwrap();
        g.add_relative(&ana, Relation::new(Parent, Female), Some("Rosa"))
            .unwrap();
        // Only Juan goes. Paco has a name: he stays, with no link to Ana.
        g.remove_person(&father).unwrap();
        let names: Vec<String> = g
            .relatives(&ana)
            .unwrap()
            .iter()
            .map(|r| r.person.display_name())
            .collect();
        assert_eq!(names, ["Rosa"]);
        assert_eq!(g.stats().unwrap().persons, 3);
    }

    #[test]
    fn removing_a_student_removes_the_family() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.add_student("Luis").unwrap();
        g.add_relative(&ana, Relation::new(Parent, Male), Some("Juan")).unwrap();
        g.add_relative(&ana, Relation::new(ParentSibling(Side::Father), Male), Some("Tom"))
            .unwrap();
        g.remove_person_and_family(&ana).unwrap();
        assert_eq!(g.stats().unwrap().persons, 1);
    }

    #[test]
    fn the_gender_of_a_parent_cannot_give_two_fathers() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Parent, Male), Some("Juan")).unwrap();
        let rosa = g
            .add_relative(&ana, Relation::new(Parent, Female), Some("Rosa"))
            .unwrap();
        assert!(g.set_gender(&rosa, Some(Male)).is_err());
        assert_eq!(g.person(&rosa).unwrap().gender, Some(Female));
        g.set_gender(&rosa, None).unwrap();
        assert_eq!(g.person(&rosa).unwrap().gender, None);
        g.set_gender(&ana, Some(Female)).unwrap();
        assert_eq!(g.person(&ana).unwrap().gender, Some(Female));
    }

    #[test]
    fn we_can_rename_a_person() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.set_name(&ana, "Anabel").unwrap();
        assert_eq!(g.person(&ana).unwrap().display_name(), "Anabel");
    }

    #[test]
    fn the_facts_text_tells_the_family() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        g.add_relative(&ana, Relation::new(Parent, Female), Some("Rosa"))
            .unwrap();
        let text = g.facts_text().unwrap();
        assert!(
            text.contains("Student Ana [person:p1]: born in Madrid (Spain) [wd:Q2807]"),
            "{text}"
        );
        assert!(
            text.contains("  - Mother of Ana: Rosa [person:p2]: birth place unknown"),
            "{text}"
        );
    }

    #[test]
    fn the_graph_is_saved_and_loaded_from_a_file() {
        let dir = std::env::temp_dir().join(format!("kgrag-test-{}", std::process::id()));
        let file = dir.join("graph.ttl");
        let _ = std::fs::remove_file(&file);
        {
            let g = FamilyGraph::open(&file).unwrap();
            let ana = g.add_student("Ana").unwrap();
            g.set_birth_place(&ana, &madrid()).unwrap();
        }
        let g = FamilyGraph::open(&file).unwrap();
        let students = g.students().unwrap();
        assert_eq!(
            students[0].birth_place.as_ref().unwrap().display_name(),
            "Madrid (Spain)"
        );
        // A new person must not take an old identifier.
        let luis = g.add_student("Luis").unwrap();
        assert_ne!(luis, students[0].id);
        let turtle = std::fs::read_to_string(&file).unwrap();
        assert!(turtle.contains("@prefix kg:"), "{turtle}");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn we_store_the_regions_of_a_place() {
        let g = graph();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        assert_eq!(g.birth_places_without_hierarchy(), ["Q2807"]);
        g.add_hierarchy(&crate::fakes::fake_hierarchy()).unwrap();
        assert!(g.birth_places_without_hierarchy().is_empty());
        let names: Vec<String> = g
            .place_ancestors(&format!("{WD_ENTITY}Q2807"))
            .iter()
            .map(|p| p.label.clone())
            .collect();
        assert_eq!(names, ["Community of Madrid", "Spain", "Europe"]);
        // The old names of Spain stay.
        assert_eq!(g.places_named("españa")[0].label, "Spain");
        let t = g
            .query("SELECT ?n WHERE { ?s kg:bornIn/kg:locatedIn* ?r . ?r rdfs:label 'Europe'@en ; rdfs:label ?x . ?s kg:name ?n } LIMIT 1")
            .unwrap();
        assert_eq!(t.rows, vec![vec!["Ana".to_string()]]);
        let text = g.facts_text().unwrap();
        assert!(
            text.contains(
                "- Madrid [wd:Q2807] is in: Community of Madrid (Comunidad de Madrid), Spain (España), Europe (Europa)"
            ),
            "{text}"
        );
    }

    #[test]
    fn names_are_compared_with_no_case_and_no_accents() {
        assert_eq!(normalize("  Andalucía, "), "andalucia");
        let g = graph();
        g.add_student("José").unwrap();
        assert_eq!(g.persons_named("jose").len(), 1);
        assert!(g.persons_named("Ana").is_empty());
    }

    #[test]
    fn a_table_becomes_markdown() {
        let t = Table {
            columns: vec!["a".into(), "b".into()],
            rows: vec![vec!["1".into(), "2".into()]],
        };
        assert_eq!(t.to_markdown(), "| a | b |\n|---|---|\n| 1 | 2 |\n");
        assert_eq!(Table::default().to_markdown(), "(no results)");
    }

    #[test]
    fn short_iris_use_prefixes() {
        assert_eq!(shorten("http://www.wikidata.org/entity/Q29"), "wd:Q29");
        assert_eq!(shorten("http://example.org/kg#Student"), "kg:Student");
        assert_eq!(shorten("http://other.org/x"), "http://other.org/x");
    }

    #[test]
    fn a_person_has_only_one_father() {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Kind::Parent, Gender::Male), Some("Juan"))
            .unwrap();
        let error = g
            .add_relative(&ana, Relation::new(Kind::Parent, Gender::Male), Some("Tomas"))
            .unwrap_err();
        assert!(error.0.contains("already has this parent: Juan"), "{}", error.0);
        g.add_relative(&ana, Relation::new(Kind::Parent, Gender::Female), Some("Rosa"))
            .unwrap();
        // A grandparent uses the parent that exists. It does not add a new father.
        g.add_relative(
            &ana,
            Relation::new(Kind::Grandparent(Side::Father), Gender::Male),
            Some("Paco"),
        )
        .unwrap();
        let fathers = g
            .relatives(&ana)
            .unwrap()
            .into_iter()
            .filter(|r| r.relation.label() == "Father")
            .count();
        assert_eq!(fathers, 1);
    }

    #[test]
    fn the_rules_infer_relations_that_sparql_can_use() {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Parent, Male), Some("Juan")).unwrap();
        g.add_relative(&ana, Relation::new(ParentSibling(Side::Father), Female), Some("Eva"))
            .unwrap();
        let eva = g.persons_named("Eva")[0].id.clone();
        g.add_relative(&eva, Relation::new(Child, Male), Some("Leo")).unwrap();
        let rows = g
            .query("SELECT ?a ?c WHERE { ?s kg:name 'Ana' ; kg:hasAunt/kg:name ?a ; kg:hasCousin/kg:name ?c }")
            .unwrap()
            .rows;
        assert_eq!(rows, vec![vec!["Eva".to_string(), "Leo".to_string()]]);
        assert!(g.stats().unwrap().inferred > 0);
        assert!(g.inferred_counts().iter().any(|(p, n)| p == "kg:hasCousin" && *n == 2));
    }

    #[test]
    fn the_inferred_triples_are_not_in_the_data_file() {
        let dir = std::env::temp_dir().join(format!("kg-rules-{}", std::process::id()));
        let file = dir.join("graph.ttl");
        let g = FamilyGraph::open(&file).unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Grandparent(Side::Mother), Female), Some("Lola"))
            .unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("hasParent"));
        assert!(!text.contains("hasGrandmother"), "{text}");
        // After we open the file again, the rules run again.
        let again = FamilyGraph::open(&file).unwrap();
        let rows = again
            .query("SELECT ?g WHERE { ?s kg:hasGrandmother/kg:name ?g }")
            .unwrap()
            .rows;
        assert_eq!(rows, vec![vec!["Lola".to_string()]]);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn removing_a_person_also_removes_the_inferred_links() {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        let juan = g.add_relative(&ana, Relation::new(Parent, Male), Some("Juan")).unwrap();
        assert_eq!(g.query("ASK { ?s kg:hasFather ?f }").unwrap().rows[0][0], "true");
        g.remove_person(&juan).unwrap();
        assert_eq!(g.query("ASK { ?s kg:hasFather ?f }").unwrap().rows[0][0], "false");
    }

    #[test]
    fn the_schema_org_mappings_can_be_switched_on_and_off() {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, Relation::new(Parent, Male), Some("Juan")).unwrap();
        let query = "SELECT ?n WHERE { ?c schema:parent ?p . ?p a schema:Person ; kg:name ?n }";
        assert!(g.query(query).unwrap().rows.is_empty());
        let before = g.stats().unwrap().inferred;
        g.set_schema_mappings(true).unwrap();
        assert!(g.schema_mappings());
        assert_eq!(g.query(query).unwrap().rows, vec![vec!["Juan".to_string()]]);
        // The rules run after each change, also with the mappings.
        g.add_relative(&ana, Relation::new(Parent, Female), Some("Rosa"))
            .unwrap();
        assert_eq!(g.query(query).unwrap().rows.len(), 2);
        // A clone uses the same rules. The data file has no schema.org terms.
        assert!(g.clone().schema_mappings());
        assert!(!g.to_turtle().unwrap().contains("schema:parent"));
        g.set_schema_mappings(false).unwrap();
        assert!(g.query(query).unwrap().rows.is_empty());
        assert!(g.stats().unwrap().inferred > before);
    }

    #[test]
    fn we_store_one_sibling_link_and_the_rules_infer_the_other() {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        let leo = g.add_relative(&ana, Relation::new(Sibling, Male), Some("Leo")).unwrap();
        let turtle = g.to_turtle().unwrap();
        assert_eq!(turtle.matches("kg:hasSibling").count(), 1, "{turtle}");
        // The rules give the link in the other direction.
        let ask = "ASK { ?l kg:name 'Leo' . ?a kg:name 'Ana' . ?l kg:hasSibling ?a }";
        assert_eq!(g.query(ask).unwrap().rows[0][0], "true");
        // Both persons see the other one as a sibling.
        let siblings = g.relatives(&leo).unwrap();
        assert_eq!(siblings.len(), 1);
        assert_eq!(siblings[0].person.display_name(), "Ana");
        assert_eq!(siblings[0].relation.label(), "Sibling");
    }
}
