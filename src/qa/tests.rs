//! Tests of the engine, the fast method and the SPARQL method.

use super::sparql::{SPARQL_PROMPT, extract_sparql, wikidata_ids};
use super::*;
use crate::fakes::{FakeLlm, FakeWikidata, madrid};
use crate::graph::{FamilyGraph, Table};
use crate::relation::{Gender, Kind, Relation, Side};
use crate::wikidata::{Place, WD_ENTITY};
use std::sync::Arc;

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
fn birth_engine(llm: Arc<FakeLlm>) -> ChatEngine {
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
async fn the_sparql_mode_can_use_the_regions() {
    let query = "```sparql\nSELECT DISTINCT ?name WHERE { ?p kg:bornIn ?place ; kg:name ?name . ?place (kg:country|kg:locatedIn)* ?where . ?where rdfs:label ?w . FILTER(LCASE(STR(?w)) IN (\"andalusia\", \"andalucía\")) }\n```";
    let llm = FakeLlm::new(&[query, "Paco."]);
    let turn = birth_engine(llm)
        .ask_with(&[], "Born in Andalucía?", Mode::Sparql)
        .await
        .unwrap();
    assert_eq!(turn.trace.table.unwrap().rows, vec![vec!["Paco".to_string()]]);
}
