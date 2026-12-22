//! Diagrams of the graph. We use rudof: <https://rudof-project.github.io>.
//!
//! The neighbourhood of a person has these arcs:
//! - All the outgoing arcs, up to a depth. Depth 1 gives the parents and the birth place.
//!   Depth 2 gives the grandparents. Depth 3 gives the birth places of the grandparents.
//! - The incoming `kg:hasParent` arcs. They give the children of the person.
//! - The incoming `kg:hasSibling` arcs. We store a sibling link in one direction only.
//!
//! The person can be a student or a relative.
//!
//! rudof finds the arcs. Then rudof draws the diagram as an interactive HTML page.
//! The HTML page gets its JavaScript library from a CDN.

use crate::error::{Error, Result};
use crate::graph::{KG, PREFIXES};
use rudof_lib::formats::{DataFormat, InputSpec, NodeInspectionMode, VizEngine};
use rudof_lib::types::NeighborArc;
use rudof_lib::{Rudof, RudofConfig};
use rudof_rdf::rdf_core::ArcDirection;
use rudof_rdf::rdf_core::RDFFormat;
use rudof_rdf::rdf_core::term::Object;
use rudof_rdf::rdf_core::term::literal::ConcreteLiteral;
use rudof_rdf::rdf_core::visualizer::VisualRDFGraph;
use rudof_rdf::rdf_impl::{OxigraphInMemory, ReaderMode};
use rudof_viz::{
    ArrowStyle, Color, D3Config, Diagram, Direction, EdgeShape, ImageFormat, Layout, LineStyle, VizConfig,
};
use std::collections::{BTreeSet, HashSet};
use std::fmt::Display;
use std::path::Path;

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
    /// A static SVG picture. The server makes it with the Graphviz `dot` program.
    /// It works with no Internet, but Graphviz must be installed.
    GraphvizSvg,
}

impl Engine {
    pub fn all() -> [Engine; 4] {
        [Engine::Cytoscape, Engine::D3, Engine::JointJs, Engine::GraphvizSvg]
    }

    /// A short key for web forms.
    pub fn key(self) -> &'static str {
        match self {
            Engine::Cytoscape => "cytoscape",
            Engine::D3 => "d3",
            Engine::JointJs => "jointjs",
            Engine::GraphvizSvg => "graphviz",
        }
    }

    /// The name for people.
    pub fn label(self) -> &'static str {
        match self {
            Engine::Cytoscape => "Cytoscape.js",
            Engine::D3 => "D3",
            Engine::JointJs => "JointJS",
            Engine::GraphvizSvg => "Graphviz (static SVG, no Internet)",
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
            Engine::GraphvizSvg => VizEngine::GraphViz,
        }
    }
}

/// All the layouts, in the order for the web form.
pub const LAYOUTS: [Layout; 4] = [Layout::Layered, Layout::Force, Layout::Circular, Layout::Radial];
/// All the edge shapes, in the order for the web form.
pub const EDGE_SHAPES: [EdgeShape; 5] = [
    EdgeShape::Straight,
    EdgeShape::Curved,
    EdgeShape::Spline,
    EdgeShape::Polyline,
    EdgeShape::Orthogonal,
];

/// A text for people about a layout.
pub fn layout_label(layout: Layout) -> &'static str {
    match layout {
        Layout::Force => "Force (nodes push each other)",
        Layout::Layered => "Layered (generations in rows)",
        Layout::Circular => "Circular",
        Layout::Radial => "Radial (rings around the student)",
    }
}

/// How rudof draws the diagram.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagramOptions {
    pub engine: Engine,
    pub layout: Layout,
    /// The shape of the lines. `None` uses the default of the engine.
    pub edges: Option<EdgeShape>,
    /// `true` for left to right. `false` for top to bottom.
    pub left_to_right: bool,
    /// The space between nodes, in pixels. `None` uses the default of the engine.
    pub spacing: Option<u32>,
    /// D3 only: the other nodes move when you drag a node.
    pub physics: bool,
}

impl Default for DiagramOptions {
    fn default() -> Self {
        DiagramOptions {
            engine: Engine::Cytoscape,
            layout: Layout::Layered,
            edges: None,
            left_to_right: false,
            spacing: None,
            physics: true,
        }
    }
}

impl DiagramOptions {
    /// Read the options from web form values. Unknown values give the defaults.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let d = DiagramOptions::default();
        DiagramOptions {
            engine: get("engine").map(|e| Engine::from_key(&e)).unwrap_or(d.engine),
            layout: get("layout").and_then(|l| l.parse().ok()).unwrap_or(d.layout),
            edges: get("edges").and_then(|e| e.parse().ok()),
            left_to_right: get("direction").as_deref() == Some("left_to_right"),
            spacing: get("spacing")
                .and_then(|s| s.parse::<u32>().ok())
                .map(|s| s.clamp(10, 200)),
            // A checkbox: the form sends the value only when it is on. The form also sends
            // `physics_set`, so that we can tell "off" from "not in the form".
            physics: get("physics").is_some() || get("physics_set").is_none(),
        }
    }

    /// The options as a URL query, for example `engine=d3&layout=radial`.
    pub fn to_query(&self) -> String {
        let mut q = format!("engine={}&layout={}", self.engine.key(), self.layout);
        if let Some(edges) = self.edges {
            q += &format!("&edges={edges}");
        }
        if self.left_to_right {
            q += "&direction=left_to_right";
        }
        if let Some(spacing) = self.spacing {
            q += &format!("&spacing={spacing}");
        }
        q += "&physics_set=1";
        if self.physics {
            q += "&physics=on";
        }
        q
    }

    fn viz_config(&self) -> VizConfig {
        VizConfig {
            layout: self.layout,
            edges: self.edges,
            direction: Some(if self.left_to_right {
                Direction::LeftToRight
            } else {
                Direction::TopToBottom
            }),
            spacing: self.spacing,
            d3: D3Config {
                physics: Some(self.physics),
            },
        }
    }
}

fn rudof_error(e: impl Display) -> Error {
    Error::new(format!("rudof: {e}"))
}

/// Make a rudof instance with the data of a Turtle text.
fn rudof_with(turtle: &str, config: RudofConfig) -> Result<Rudof> {
    let mut rudof = Rudof::new(config);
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
    let rudof = rudof_with(turtle, RudofConfig::default())?;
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

    // The incoming family links: the children (kg:hasParent),
    // and the siblings that have the link only in the other direction (kg:hasSibling).
    // rudof reads each predicate as an IRI reference, thus we need the angle brackets.
    let incoming = [format!("<{KG}hasParent>"), format!("<{KG}hasSibling>")];
    let children = rudof
        .node_neighborhood(node_iri)
        .with_mode(&NodeInspectionMode::Incoming)
        .with_predicates(&incoming)
        .with_depth(1)
        .execute()
        .map_err(rudof_error)?;
    let mut linked = Vec::new();
    for arc in children {
        let arc = arc.map_err(rudof_error)?;
        linked.push(ntriples_term(&arc.neighbor)?);
        add(arc)?;
    }
    // Show the names of these persons. Without a name, the diagram shows only the identifier.
    let name = [format!("<{KG}name>")];
    for node in linked {
        let iri = node.trim_start_matches('<').trim_end_matches('>');
        let names = rudof
            .node_neighborhood(iri)
            .with_mode(&NodeInspectionMode::Outgoing)
            .with_predicates(&name)
            .with_depth(1)
            .execute()
            .map_err(rudof_error)?;
        for arc in names {
            add(arc.map_err(rudof_error)?)?;
        }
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

/// A triple with full IRIs: subject, predicate, object.
pub type IriTriple = (String, String, String);

/// The style of the inferred links: blue and dashed. The dashes help people who do not see colours well.
fn inferred_style() -> ArrowStyle {
    ArrowStyle::new()
        .with_line_color(Color::Blue)
        .with_text_color(Color::Blue)
        .with_line_thickness(LineStyle::Dashed)
}

/// The predicate IRI in a connector label. rudof writes the label as `[[url label]]`.
fn label_iri(label: &str) -> Option<&str> {
    label.strip_prefix("[[")?.split_whitespace().next()
}

/// Draw a Turtle text with rudof. The result is always an HTML page:
/// an interactive page, or a page with a static SVG picture.
/// The links in `inferred` get another style: they come from the rules.
pub fn diagram_html(turtle: &str, options: &DiagramOptions, inferred: &HashSet<IriTriple>) -> Result<String> {
    let rdf = OxigraphInMemory::from_str(turtle, &RDFFormat::Turtle, None, &ReaderMode::Strict)
        .map_err(|e| Error::new(format!("rudof: {e}")))?;
    let config = RudofConfig::default().rdf_data().rdf_visualization_config().clone();
    let plain = VisualRDFGraph::from_rdf(&rdf, config)
        .map_err(|e| Error::new(format!("rudof: {e}")))?
        .to_diagram()
        .map_err(|e| Error::new(format!("rudof: {e}")))?;
    let diagram = mark_inferred(&plain, inferred);

    let mut out = Vec::new();
    let viz_config = options.viz_config();
    if options.engine == Engine::GraphvizSvg {
        rudof_viz::render_image_with_config(
            &diagram,
            ImageFormat::Svg,
            VizEngine::GraphViz,
            &viz_config,
            Path::new("plantuml.jar"),
            &mut out,
        )
        .map_err(|e| {
            Error::new(format!(
                "rudof: {e}. The static SVG needs Graphviz. Install it (for example: apt install graphviz)."
            ))
        })?;
    } else {
        rudof_viz::render_html_with_config(&diagram, options.engine.viz(), &viz_config, &mut out)
            .map_err(|e| Error::new(format!("rudof: {e}")))?;
    }
    let text = String::from_utf8(out).map_err(|e| Error::new(e.to_string()))?;
    if options.engine != Engine::GraphvizSvg {
        return Ok(text);
    }
    // Put the SVG in a small page. The SVG can be big, so the page can scroll.
    let svg = text.find("<svg").map(|i| &text[i..]).unwrap_or(&text);
    Ok(format!(
        "<!DOCTYPE html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>Graphviz diagram</title>\
         <style>html,body{{margin:0;background:#fff;}} svg{{max-width:none;}}</style></head>\
         <body>{svg}</body></html>"
    ))
}

/// Copy the diagram. Give the inferred links their own style.
fn mark_inferred(plain: &Diagram, inferred: &HashSet<IriTriple>) -> Diagram {
    let iri_of = |id| plain.get_box(id).and_then(|b| b.href()).map(String::from);
    let mut diagram = Diagram::new().with_style_sheet(plain.style_sheet().clone());
    for b in plain.boxes() {
        diagram.add_box(b.clone());
    }
    for c in plain.connectors() {
        let triple = match (iri_of(c.source()), c.label().and_then(label_iri), iri_of(c.target())) {
            (Some(s), Some(p), Some(o)) => Some((s, p.to_string(), o)),
            _ => None,
        };
        let is_inferred = triple.is_some_and(|t| inferred.contains(&t));
        diagram.add_connector(if is_inferred {
            c.clone().with_style(inferred_style())
        } else {
            c.clone()
        });
    }
    diagram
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

    fn options(engine: Engine) -> DiagramOptions {
        DiagramOptions {
            engine,
            ..DiagramOptions::default()
        }
    }

    #[test]
    fn rudof_draws_an_html_diagram() {
        let (turtle, ana) = family();
        let small = neighbourhood_turtle(&turtle, &ana, 2, false).unwrap();
        for engine in [Engine::Cytoscape, Engine::D3, Engine::JointJs] {
            let html = diagram_html(&small, &options(engine), &HashSet::new()).unwrap();
            assert!(html.starts_with("<!DOCTYPE html>"), "{engine:?}");
            assert!(html.contains(engine.label()), "{engine:?}");
        }
    }

    #[test]
    fn the_default_layout_is_layered() {
        assert_eq!(DiagramOptions::default().layout, Layout::Layered);
        assert_eq!(LAYOUTS[0], Layout::Layered);
    }

    #[test]
    fn the_layout_goes_to_rudof() {
        let (turtle, ana) = family();
        let small = neighbourhood_turtle(&turtle, &ana, 2, false).unwrap();
        let force = DiagramOptions {
            layout: Layout::Force,
            ..options(Engine::Cytoscape)
        };
        let force = diagram_html(&small, &force, &HashSet::new()).unwrap();
        let radial = DiagramOptions {
            layout: Layout::Radial,
            spacing: Some(80),
            ..options(Engine::Cytoscape)
        };
        let radial = diagram_html(&small, &radial, &HashSet::new()).unwrap();
        // A Graphviz layout loads Graphviz in the browser. The force layout does not.
        assert!(!force.contains("twopi"));
        assert!(radial.contains("twopi"));
        assert!(radial.contains("80"));
    }

    /// This test needs the Graphviz `dot` program. Without it, the test does nothing.
    #[test]
    fn graphviz_makes_a_static_svg() {
        if std::process::Command::new("dot").arg("-V").output().is_err() {
            eprintln!("Graphviz is not installed. We skip this test.");
            return;
        }
        let (turtle, ana) = family();
        let small = neighbourhood_turtle(&turtle, &ana, 2, false).unwrap();
        let html = diagram_html(&small, &options(Engine::GraphvizSvg), &HashSet::new()).unwrap();
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains("<svg"));
        assert!(!html.contains("<script"));
    }

    #[test]
    fn options_go_to_a_query_and_back() {
        let options = DiagramOptions {
            engine: Engine::D3,
            layout: Layout::Layered,
            edges: Some(EdgeShape::Orthogonal),
            left_to_right: true,
            spacing: Some(60),
            physics: false,
        };
        let query = options.to_query();
        let pairs: Vec<(String, String)> = query
            .split('&')
            .map(|p| {
                let (k, v) = p.split_once('=').unwrap();
                (k.to_string(), v.to_string())
            })
            .collect();
        let back = DiagramOptions::from_lookup(|key| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone()));
        assert_eq!(back, options);
        assert_eq!(DiagramOptions::from_lookup(|_| None), DiagramOptions::default());
    }

    #[test]
    fn engine_keys_go_both_ways() {
        for engine in Engine::all() {
            assert_eq!(Engine::from_key(engine.key()), engine);
        }
        assert_eq!(Engine::from_key("other"), Engine::Cytoscape);
    }

    #[test]
    fn we_read_the_predicate_iri_of_a_label() {
        assert_eq!(
            label_iri("[[http://example.org/kg#hasParent kg:hasParent]]"),
            Some("http://example.org/kg#hasParent")
        );
        assert_eq!(label_iri("plain"), None);
    }

    #[test]
    fn the_inferred_links_have_another_style() {
        let turtle = r#"
            @prefix kg: <http://example.org/kg#> .
            <http://example.org/kg/person/ana> kg:hasParent <http://example.org/kg/person/juan> .
            <http://example.org/kg/person/ana> kg:hasFather <http://example.org/kg/person/juan> .
        "#;
        let inferred: HashSet<IriTriple> = [(
            "http://example.org/kg/person/ana".to_string(),
            "http://example.org/kg#hasFather".to_string(),
            "http://example.org/kg/person/juan".to_string(),
        )]
        .into();
        let edge_styles = |html: &str| -> Vec<(bool, bool)> {
            // Each edge in the page data: (is blue, is dashed).
            html.split("\"kind\":\"association\"")
                .skip(1)
                .map(|e| {
                    let e = &e[..e.find('}').unwrap_or(e.len())];
                    (e.contains("\"color\":\"blue\""), e.contains("\"lineStyle\":\"dashed\""))
                })
                .collect()
        };
        let html = diagram_html(turtle, &options(Engine::D3), &inferred).unwrap();
        let mut styles = edge_styles(&html);
        styles.sort();
        assert_eq!(styles, vec![(false, false), (true, true)], "{html}");
        // With no inferred triples, no link is blue.
        let html = diagram_html(turtle, &options(Engine::D3), &HashSet::new()).unwrap();
        assert!(edge_styles(&html).iter().all(|s| *s == (false, false)));
    }
}
