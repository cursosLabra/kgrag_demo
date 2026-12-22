//! Tests for the demo data in `examples/demo.ttl`.

use kgrag_demo::graph::FamilyGraph;

fn demo() -> FamilyGraph {
    let graph = FamilyGraph::in_memory().unwrap();
    graph
        .load_turtle(&std::fs::read_to_string("examples/demo.ttl").unwrap())
        .unwrap();
    graph
}

#[test]
fn the_demo_has_four_students() {
    let names: Vec<String> = demo().students().unwrap().iter().map(|s| s.display_name()).collect();
    assert_eq!(names, ["Ana", "Luis", "Omar", "Sara"]);
}

#[test]
fn the_family_of_ana_is_complete() {
    let list: Vec<String> = demo()
        .relatives("p1")
        .unwrap()
        .iter()
        .map(|r| format!("{}: {}", r.relation, r.person.display_name()))
        .collect();
    assert_eq!(
        list,
        [
            "Father: Juan",
            "Mother: Rosa",
            "Brother: Leo",
            "Grandfather (father side): Paco",
            "Grandmother (father side): Carmen",
            "Aunt (father side): Marta",
        ]
    );
}

#[test]
fn we_find_students_with_grandparents_born_outside_spain() {
    let table = demo()
        .query(
            "SELECT DISTINCT ?name WHERE {
               ?s a kg:Student ; kg:name ?name ; kg:hasParent/kg:hasParent/kg:bornIn/kg:country ?c .
               FILTER(?c != wd:Q29)
             } ORDER BY ?name",
        )
        .unwrap();
    assert_eq!(table.rows, vec![vec!["Luis".to_string()], vec!["Sara".to_string()]]);
}

#[test]
fn new_persons_do_not_reuse_demo_identifiers() {
    let graph = demo();
    assert_eq!(graph.add_student("Nora").unwrap(), "p18");
}
