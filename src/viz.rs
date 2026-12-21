//! Diagrams of the graph. We use rudof: <https://rudof-project.github.io>.
//!
//! The neighbourhood of a student has these arcs:
//! - All the outgoing arcs, up to a depth. Depth 1 gives the parents and the birth place.
//!   Depth 2 gives the grandparents. Depth 3 gives the birth places of the grandparents.
//! - The incoming `kg:hasParent` arcs. They give the children of the student.
//!
//! rudof finds the arcs. Then rudof draws the diagram as an interactive HTML page.
//! The HTML page gets its JavaScript library from a CDN.

use crate::error::{Error, Result};
use crate::graph::{KG, PREFIXES};
use rudof_lib::formats::{DataFormat, InputSpec, NodeInspectionMode, ResultDataFormat, VizEngine};
use rudof_lib::types::NeighborArc;
use rudof_lib::{Rudof, RudofConfig};
use rudof_rdf::rdf_core::ArcDirection;
use rudof_rdf::rdf_core::term::Object;
use rudof_rdf::rdf_core::term::literal::ConcreteLiteral;
use std::collections::BTreeSet;
use std::fmt::Display;

/// The maximum depth of a neighbourhood.
pub const MAX_DEPTH: usize = 4;
/// The default depth of a neighbourhood.
pub const DEFAULT_DEPTH: usize = 3;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";

/// The library that draws the diagram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Engine {
    Cytoscape,
    D3,
    JointJs,
}

impl Engine {
    pub fn all() -> [Engine; 3] {
        [Engine::Cytoscape, Engine::D3, Engine::JointJs]
    }

    /// A short key for web forms.
    pub fn key(self) -> &'static str {
        match self {
            Engine::Cytoscape => "cytoscape",
            Engine::D3 => "d3",
            Engine::JointJs => "jointjs",
        }
    }

    /// The name for people.
    pub fn label(self) -> &'static str {
        match self {
            Engine::Cytoscape => "Cytoscape.js",
            Engine::D3 => "D3",
            Engine::JointJs => "JointJS",
        }
    }

    /// Find the engine with this key. An unknown key gives Cytoscape.
    pub fn from_key(key: &str) -> Engine {
        Engine::all()
            .into_iter()
            .find(|e| e.key() == key)
            .unwrap_or(Engine::Cytoscape)
    }

    fn viz(self) -> VizEngine {
        match self {
            Engine::Cytoscape => VizEngine::Cytoscape,
            Engine::D3 => VizEngine::D3,
            Engine::JointJs => VizEngine::JointJs,
        }
    }
}

fn rudof_error(e: impl Display) -> Error {
    Error::new(format!("rudof: {e}"))
}

/// Make a rudof instance with the data of a Turtle text.
fn rudof_with(turtle: &str) -> Result<Rudof> {
    let mut rudof = Rudof::new(RudofConfig::default());
    let data = [InputSpec::Str(turtle.to_string())];
    rudof
        .load_data()
        .with_data(&data)
        .with_data_format(&DataFormat::Turtle)
        .execute()
        .map_err(rudof_error)?;
    Ok(rudof)
}

/// Write a term in N-Triples syntax.
fn ntriples_term(object: &Object) -> Result<String> {
    match object {
        Object::Iri(iri) => Ok(format!("<{}>", iri.as_str())),
        Object::BlankNode(id) => Ok(format!("_:{id}")),
        Object::Literal(literal) => {
            let text = literal
                .lexical_form()
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
                .replace('\r', "\\r");
            Ok(match literal.lang() {
                Some(lang) => format!("\"{text}\"@{}", lang.as_str()),
                None => format!("\"{text}\""),
            })
        }
        other => Err(Error::new(format!("rudof: this term is not supported: {other}"))),
    }
}

/// Without details, we hide the types, the genders, the descriptions and the names in other languages.
fn is_detail(predicate: &str, object: &Object) -> bool {
    // The gender literals "male" and "female" are shared by many persons. They make a crowded diagram.
    if predicate == RDF_TYPE || predicate == format!("{KG}description") || predicate == format!("{KG}gender") {
        return true;
    }
    match object {
        Object::Literal(literal @ ConcreteLiteral::StringLiteral { .. }) => {
            literal.lang().is_some_and(|lang| lang.as_str() != "en")
        }
        _ => false,
    }
}

/// The triples in the neighbourhood of a node, as N-Triples lines, sorted.
pub fn neighbourhood_triples(turtle: &str, node_iri: &str, depth: usize, details: bool) -> Result<Vec<String>> {
    let depth = depth.clamp(1, MAX_DEPTH);
    let rudof = rudof_with(turtle)?;
    let mut lines = BTreeSet::new();
    let mut add = |arc: NeighborArc| -> Result<()> {
        let (subject, object) = match arc.direction {
            ArcDirection::Outgoing => (&arc.node, &arc.neighbor),
            ArcDirection::Incoming => (&arc.neighbor, &arc.node),
        };
        let predicate = arc.predicate.as_str();
        if details || !is_detail(predicate, object) {
            lines.insert(format!(
                "{} <{predicate}> {} .",
                ntriples_term(subject)?,
                ntriples_term(object)?
            ));
        }
        Ok(())
    };

    let outgoing = rudof
        .node_neighborhood(node_iri)
        .with_mode(&NodeInspectionMode::Outgoing)
        .with_depth(depth)
        .execute()
        .map_err(rudof_error)?;
    for arc in outgoing {
        add(arc.map_err(rudof_error)?)?;
    }

    // rudof reads each predicate as an IRI reference, thus we need the angle brackets.
    let has_parent = [format!("<{KG}hasParent>")];
    let children = rudof
        .node_neighborhood(node_iri)
        .with_mode(&NodeInspectionMode::Incoming)
        .with_predicates(&has_parent)
        .with_depth(1)
        .execute()
        .map_err(rudof_error)?;
    for arc in children {
        add(arc.map_err(rudof_error)?)?;
    }
    Ok(lines.into_iter().collect())
}

/// The neighbourhood as Turtle text, with our prefixes.
pub fn neighbourhood_turtle(turtle: &str, node_iri: &str, depth: usize, details: bool) -> Result<String> {
    let mut out = String::new();
    for (name, iri) in PREFIXES {
        out += &format!("@prefix {name}: <{iri}> .\n");
    }
    out += "\n";
    for line in neighbourhood_triples(turtle, node_iri, depth, details)? {
        out += &line;
        out += "\n";
    }
    Ok(out)
}

/// Draw a Turtle text as an interactive HTML page with rudof.
pub fn diagram_html(turtle: &str, engine: Engine) -> Result<String> {
    let mut rudof = rudof_with(turtle)?;
    let mut out = Vec::new();
    let format = ResultDataFormat::Html;
    let viz = engine.viz();
    rudof
        .serialize_data(&mut out)
        .with_result_data_format(&format)
        .with_viz_engine(&viz)
        .execute()
        .map_err(rudof_error)?;
    String::from_utf8(out).map_err(|e| Error::new(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::madrid;
    use crate::graph::{FamilyGraph, PERSON};
    use crate::relation::{Gender, Kind, Relation, Side};

    /// Ana has a father, a grandfather on the father side, a daughter and a birth place.
    /// Luis is another student.
    fn family() -> (String, String) {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.add_student("Luis").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        g.add_relative(&ana, Relation::new(Kind::Parent, Gender::Male), Some("Juan"))
            .unwrap();
        let paco = g
            .add_relative(
                &ana,
                Relation::new(Kind::Grandparent(Side::Father), Gender::Male),
                Some("Paco"),
            )
            .unwrap();
        g.set_birth_place(&paco, &madrid()).unwrap();
        g.add_relative(&ana, Relation::new(Kind::Child, Gender::Female), Some("Eva"))
            .unwrap();
        (g.to_turtle().unwrap(), format!("{PERSON}{ana}"))
    }

    fn has(lines: &[String], text: &str) -> bool {
        lines.iter().any(|l| l.contains(text))
    }

    #[test]
    fn depth_one_gives_the_direct_links() {
        let (turtle, ana) = family();
        let lines = neighbourhood_triples(&turtle, &ana, 1, false).unwrap();
        assert!(has(&lines, "<http://example.org/kg#name> \"Ana\""));
        assert!(has(
            &lines,
            "<http://example.org/kg#bornIn> <http://www.wikidata.org/entity/Q2807>"
        ));
        assert!(has(&lines, "<http://example.org/kg#hasParent>"));
        assert!(!has(&lines, "\"Juan\""), "The name of the father is at depth 2.");
    }

    #[test]
    fn the_children_are_in_the_neighbourhood() {
        let (turtle, ana) = family();
        let lines = neighbourhood_triples(&turtle, &ana, 1, false).unwrap();
        let child = lines
            .iter()
            .find(|l| l.contains("hasParent") && l.ends_with(&format!("<{ana}> .")))
            .unwrap();
        assert!(!child.starts_with(&format!("<{ana}>")));
    }

    #[test]
    fn depth_three_gives_the_birth_place_of_the_grandparents() {
        let (turtle, ana) = family();
        let lines = neighbourhood_triples(&turtle, &ana, 3, false).unwrap();
        assert!(has(&lines, "\"Paco\""));
        assert!(has(&lines, "\"Madrid\"@en"));
        assert!(!has(&lines, "\"Luis\""), "Other students are not in the neighbourhood.");
    }

    #[test]
    fn details_show_types_and_spanish_names() {
        let (turtle, ana) = family();
        let short = neighbourhood_triples(&turtle, &ana, 3, false).unwrap();
        let long = neighbourhood_triples(&turtle, &ana, 3, true).unwrap();
        assert!(!has(&short, RDF_TYPE));
        assert!(!has(&short, "@es"));
        assert!(!has(&short, "#gender>"));
        assert!(has(&long, "#gender>"));
        assert!(has(&long, RDF_TYPE));
        assert!(has(&long, "\"España\"@es") || has(&long, "\"Madrid\"@es"));
    }

    #[test]
    fn the_turtle_has_the_prefixes_and_parses_again() {
        let (turtle, ana) = family();
        let small = neighbourhood_turtle(&turtle, &ana, 2, false).unwrap();
        assert!(small.starts_with("@prefix kg: <http://example.org/kg#> ."));
        let g = FamilyGraph::in_memory().unwrap();
        g.load_turtle(&small).unwrap();
    }

    #[test]
    fn literals_are_escaped() {
        let g = FamilyGraph::in_memory().unwrap();
        let id = g.add_student("A \"quoted\" \\ name").unwrap();
        let lines = neighbourhood_triples(&g.to_turtle().unwrap(), &format!("{PERSON}{id}"), 1, false).unwrap();
        assert!(has(&lines, r#""A \"quoted\" \\ name""#), "{lines:?}");
    }

    #[test]
    fn rudof_draws_an_html_diagram() {
        let (turtle, ana) = family();
        let small = neighbourhood_turtle(&turtle, &ana, 2, false).unwrap();
        for engine in Engine::all() {
            let html = diagram_html(&small, engine).unwrap();
            assert!(html.starts_with("<!DOCTYPE html>"), "{engine:?}");
            assert!(html.contains(engine.label()), "{engine:?}");
        }
    }

    #[test]
    fn engine_keys_go_both_ways() {
        for engine in Engine::all() {
            assert_eq!(Engine::from_key(engine.key()), engine);
        }
        assert_eq!(Engine::from_key("other"), Engine::Cytoscape);
    }
}
