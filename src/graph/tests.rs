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
