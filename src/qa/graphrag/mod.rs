//! The GraphRAG method: communities of the graph, their reports, and a local or a global search.
//!
//! This is a small version of the GraphRAG idea of Microsoft Research
//! (<https://arxiv.org/abs/2404.16130>):
//!
//! 1. The code finds the communities of the graph with the Louvain algorithm
//!    (see `communities`). In the class graph, a community is usually a family,
//!    with its birth places.
//! 2. The LLM writes a report for each community: a title and a short summary
//!    (see `reports`). The reports stay in a file. Only changed communities need new reports.
//! 3. For a question, the code looks for the names of persons and places of the graph:
//!    - **Local search**: the question has names. The LLM gets the facts of these
//!      persons and places, and the reports of their communities.
//!    - **Global search**: the question has no names, for example "What do the families
//!      have in common?". This is map-reduce. In the map step, the LLM reads the reports
//!      in groups and writes the useful points, with a score. In the reduce step, the LLM
//!      writes the answer with the best points and a short overview of the class.
//!
//! The first question can be slow: the LLM writes one report for each community.

pub mod communities;
pub mod reports;

use crate::error::Result;
use crate::graph::FamilyGraph;
use crate::llm::Message;
use crate::qa::graph_first::find_in_question;
use crate::qa::rag::{both, person_text};
use crate::qa::{ANSWER_PROMPT, ChatEngine, MAX_HISTORY, Mode, Trace, Turn};
use communities::{Community, EntityGraph, EntityKind, communities, entity_graph};
pub use reports::{Report, ReportStore};
use std::collections::BTreeSet;
use std::time::Instant;

/// The maximum length of the reports in one map request.
pub const MAP_BATCH_CHARS: usize = 6_000;
/// The maximum number of points that go to the reduce step.
pub const MAX_POINTS: usize = 20;

/// The instructions for the map step of the global search.
pub const MAP_PROMPT: &str = r#"You help to answer a question about a class. You get some reports about communities of the class graph (usually families).
Write the points of the reports that help to answer the QUESTION. Write one point on each line, in this form:
- [score] point
The score is a number from 0 to 100: how much the point helps to answer the QUESTION.
Use only the reports. Do not invent facts. If no report helps, write only: NONE"#;

/// Local search or global search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Search {
    #[default]
    Local,
    Global,
}

/// What the GraphRAG method did, for the page.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GraphRagTrace {
    pub search: Search,
    /// The number of communities in the graph.
    pub communities: usize,
    /// The number of reports that the LLM wrote for this question.
    pub new_reports: usize,
    /// The persons and places of the question (local search).
    pub entities: Vec<String>,
    /// The reports that the LLM used, with the names of the members of each community.
    pub reports: Vec<(Report, Vec<String>)>,
    /// The points of the map step, with their score (global search).
    pub points: Vec<(u32, String)>,
}

/// The facts of a community, one line for each member, in a fixed order.
pub fn community_facts(graph: &FamilyGraph, eg: &EntityGraph, community: &Community) -> Result<String> {
    let mut lines = Vec::new();
    for &m in &community.members {
        let node = &eg.nodes[m];
        match node.kind {
            EntityKind::Person => {
                let id = node.iri.trim_start_matches("person:");
                if let Some(person) = graph.person(id) {
                    lines.push(person_text(graph, &person)?);
                }
            }
            EntityKind::Place => {
                let iri = crate::graph::PREFIXES
                    .iter()
                    .find_map(|(p, base)| {
                        node.iri
                            .strip_prefix(&format!("{p}:"))
                            .map(|rest| format!("{base}{rest}"))
                    })
                    .unwrap_or_else(|| node.iri.clone());
                let regions: Vec<String> = graph.place_ancestors(&iri).iter().map(both).collect();
                if regions.is_empty() {
                    lines.push(format!("Place: {}.", node.label));
                } else {
                    lines.push(format!("Place: {}, in {}.", node.label, regions.join(", ")));
                }
            }
            EntityKind::Course => lines.push(format!("Course: {}.", node.label)),
        }
    }
    lines.sort();
    Ok(lines.join("\n"))
}

/// A short overview of the class that the code writes. The global search always uses it.
pub fn class_overview(graph: &FamilyGraph) -> Result<String> {
    let people = graph.people();
    let students: Vec<String> = people
        .iter()
        .filter(|p| p.is_student)
        .map(|p| p.display_name())
        .collect();
    let mut text = format!(
        "The graph has {} persons. The {} students are: {}.",
        people.len(),
        students.len(),
        students.join(", ")
    );
    for course in graph.courses() {
        let n = graph.course_students(&course.id)?.len();
        text += &format!(" The course {} has {n} students.", course.name);
    }
    Ok(text)
}

/// Read the points of the map step: lines like `- [80] Ana was born in Madrid.`
pub fn parse_points(reply: &str) -> Vec<(u32, String)> {
    reply
        .lines()
        .filter_map(|line| {
            let line = line.trim().trim_start_matches(['-', '*', ' ']);
            let rest = line.strip_prefix('[')?;
            let (score, point) = rest.split_once(']')?;
            let score: u32 = score.trim().parse().ok()?;
            let point = point.trim();
            (!point.is_empty()).then(|| (score.min(100), point.to_string()))
        })
        .collect()
}

/// Put the reports in groups. The text of a group is not longer than `MAP_BATCH_CHARS`.
fn batches(reports: &[Report]) -> Vec<Vec<&Report>> {
    let mut out: Vec<Vec<&Report>> = Vec::new();
    let mut size = 0;
    for r in reports {
        let len = r.text().len();
        if out.is_empty() || size + len > MAP_BATCH_CHARS {
            out.push(Vec::new());
            size = 0;
        }
        out.last_mut().expect("a group").push(r);
        size += len;
    }
    out
}

impl ChatEngine {
    /// The GraphRAG method. See the module documentation.
    pub(crate) async fn ask_graphrag(&self, history: &[Turn], question: &str) -> Result<Turn> {
        let started = Instant::now();
        let recent = &history[history.len().saturating_sub(MAX_HISTORY)..];
        let mut trace = Trace {
            llm: self.llm.name(),
            mode: Mode::GraphRag,
            ..Trace::default()
        };
        let mut info = GraphRagTrace::default();

        // 1. The communities.
        let step = Instant::now();
        let eg = entity_graph(&self.graph)?;
        let list = communities(&eg);
        let mut facts = Vec::new();
        for c in &list {
            let names: Vec<&str> = c.members.iter().take(3).map(|&m| eg.nodes[m].label.as_str()).collect();
            facts.push((community_facts(&self.graph, &eg, c)?, names.join(", ")));
        }
        info.communities = list.len();
        trace.time(
            "Louvain algorithm finds the communities",
            step,
            format!(
                "{} nodes, {} edges, {} communities",
                eg.nodes.len(),
                eg.edges.len(),
                list.len()
            ),
        );

        // 2. The reports.
        let step = Instant::now();
        let (reports, new) = self.graphrag.update(&facts, self.llm.as_ref()).await?;
        info.new_reports = new;
        trace.time(
            "LLM writes the reports of new communities",
            step,
            format!("{new} new of {}", reports.len()),
        );
        let members = |c: &Community| -> Vec<String> { c.members.iter().map(|&m| eg.nodes[m].label.clone()).collect() };

        // 3. Local or global search.
        let found = find_in_question(self, question);
        let mut linked: BTreeSet<usize> = BTreeSet::new();
        for name in &found.persons {
            for p in self.graph.persons_named(name) {
                if let Some(i) = eg.nodes.iter().position(|n| n.iri == format!("person:{}", p.id)) {
                    linked.insert(i);
                }
            }
        }
        for name in &found.places {
            for place in self.graph.places_named(name) {
                let short = crate::graph::shorten(&place.iri);
                if let Some(i) = eg.nodes.iter().position(|n| n.iri == short) {
                    linked.insert(i);
                }
            }
        }

        let request = if linked.is_empty() {
            info.search = Search::Global;
            let mut points = Vec::new();
            for group in batches(&reports) {
                let text: Vec<String> = group.iter().map(|r| format!("- {}", r.text())).collect();
                let step = Instant::now();
                let reply = self
                    .llm
                    .chat(&[
                        Message::system(MAP_PROMPT),
                        Message::user(format!("QUESTION: {question}\n\nREPORTS\n{}", text.join("\n"))),
                    ])
                    .await?;
                trace.time("LLM finds the useful points (map)", step, reply.usage.summary());
                points.extend(parse_points(&reply.text));
            }
            points.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
            points.retain(|(score, _)| *score > 0);
            points.truncate(MAX_POINTS);
            info.points = points.clone();
            info.reports = reports.iter().cloned().zip(list.iter().map(members)).collect();
            let lines: Vec<String> = points.iter().map(|(s, p)| format!("- [{s}] {p}")).collect();
            format!(
                "QUESTION: {question}\n\nPOINTS FROM THE COMMUNITY REPORTS (the best first)\n{}\n\nCLASS OVERVIEW\n{}\n\nNow answer the QUESTION. For facts about the class, use only these points and the overview.",
                if lines.is_empty() {
                    "(no points)".to_string()
                } else {
                    lines.join("\n")
                },
                class_overview(&self.graph)?
            )
        } else {
            info.search = Search::Local;
            info.entities = linked.iter().map(|&i| eg.nodes[i].label.clone()).collect();
            let mut entity_facts = Vec::new();
            for &i in &linked {
                let one = Community { members: vec![i] };
                entity_facts.push(community_facts(&self.graph, &eg, &one)?);
            }
            for (c, report) in list.iter().zip(&reports) {
                if c.members.iter().any(|m| linked.contains(m)) {
                    info.reports.push((report.clone(), members(c)));
                }
            }
            let texts: Vec<String> = info.reports.iter().map(|(r, _)| format!("- {}", r.text())).collect();
            format!(
                "QUESTION: {question}\n\nFACTS ABOUT THE PERSONS AND PLACES OF THE QUESTION\n{}\n\nREPORTS OF THEIR COMMUNITIES\n{}\n\nNow answer the QUESTION. For facts about the class, use only these facts and reports.",
                entity_facts.join("\n"),
                texts.join("\n")
            )
        };

        // 4. The answer.
        let mut messages = vec![Message::system(ANSWER_PROMPT)];
        for turn in recent {
            messages.push(Message::user(turn.question.clone()));
            messages.push(Message::assistant(turn.answer.clone()));
        }
        messages.push(Message::user(request));
        let step = Instant::now();
        let reply = self.llm.chat(&messages).await?;
        let name = match info.search {
            Search::Local => "LLM writes the answer (local search)",
            Search::Global => "LLM writes the answer (reduce)",
        };
        trace.time(name, step, reply.usage.summary());
        trace.graphrag = Some(info);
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
    use crate::fakes::{FakeLlm, FakeWikidata, madrid, seville};
    use crate::relation::{Gender, Kind, Relation};
    use std::sync::Arc;

    fn class_graph() -> FamilyGraph {
        let g = FamilyGraph::in_memory().unwrap();
        let father = Relation::new(Kind::Parent, Gender::Male);
        let ana = g.add_student("Ana").unwrap();
        g.add_relative(&ana, father, Some("Paco")).unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let luis = g.add_student("Luis").unwrap();
        g.add_relative(&luis, father, Some("Pedro")).unwrap();
        g.set_birth_place(&luis, &seville()).unwrap();
        g
    }

    #[test]
    fn we_read_the_points_with_their_scores() {
        let points = parse_points("- [80] Ana was born in Madrid.\n* [ 20 ] Luis has a father.\nNONE\n- no score");
        assert_eq!(
            points,
            vec![
                (80, "Ana was born in Madrid.".into()),
                (20, "Luis has a father.".into())
            ]
        );
    }

    #[tokio::test]
    async fn a_question_with_a_name_uses_the_local_search() {
        let llm = FakeLlm::new(&[
            "TITLE: The family of Ana\nSUMMARY: Ana and her father Paco.",
            "TITLE: The family of Luis\nSUMMARY: Luis and his father Pedro.",
            "Ana's father is Paco.",
        ]);
        let engine = ChatEngine::new(class_graph(), llm.clone(), Arc::new(FakeWikidata::default()));
        let turn = engine
            .ask_with(&[], "Who is the father of Ana?", Mode::GraphRag)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Ana's father is Paco.");
        let info = turn.trace.graphrag.unwrap();
        assert_eq!((info.search, info.communities, info.new_reports), (Search::Local, 2, 2));
        assert_eq!(info.entities, vec!["Ana"]);
        assert_eq!(info.reports.len(), 1);
        let calls = llm.calls();
        let last = &calls.last().unwrap().last().unwrap().content;
        assert!(
            last.contains("The family of Ana") && !last.contains("The family of Luis"),
            "{last}"
        );
        assert!(last.contains("Ana (person:"), "{last}");
        // The reports stay: the next question needs only one LLM call.
        let llm2 = FakeLlm::new(&["Paco."]);
        let turn = engine
            .with_llm(llm2.clone())
            .ask_with(&[], "Who is the father of Ana?", Mode::GraphRag)
            .await
            .unwrap();
        assert_eq!(turn.answer, "Paco.");
        assert_eq!(llm2.calls().len(), 1);
    }

    #[tokio::test]
    async fn an_open_question_uses_the_global_search_with_map_and_reduce() {
        let llm = FakeLlm::new(&[
            "TITLE: The family of Ana\nSUMMARY: Ana was born in Madrid.",
            "TITLE: The family of Luis\nSUMMARY: Luis was born in Seville.",
            "- [90] Both students were born in Spain.\n- [10] Ana has a father.",
            "All the families are from Spain.",
        ]);
        let engine = ChatEngine::new(class_graph(), llm.clone(), Arc::new(FakeWikidata::default()));
        let turn = engine
            .ask_with(&[], "What do the families have in common?", Mode::GraphRag)
            .await
            .unwrap();
        assert_eq!(turn.answer, "All the families are from Spain.");
        let info = turn.trace.graphrag.unwrap();
        assert_eq!(info.search, Search::Global);
        assert_eq!(info.points[0], (90, "Both students were born in Spain.".into()));
        let calls = llm.calls();
        // Two reports, one map request (the reports are short), one reduce request.
        assert_eq!(calls.len(), 4);
        let reduce = &calls[3].last().unwrap().content;
        assert!(
            reduce.contains("[90] Both students") && reduce.contains("The 2 students are: Ana, Luis"),
            "{reduce}"
        );
    }
}
