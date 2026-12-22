//! The OWL ontology of the graph, and its translation to SPARQL 1.2 RL rules.
//!
//! The ontology is in `ontology/family.ttl`. Some of its axioms are inference rules.
//! This module reads these axioms and writes one rule (or two) for each axiom,
//! as the OWL 2 RL profile tells. The translator knows these axioms:
//!
//! | Axiom                                   | Rule                                              |
//! |-----------------------------------------|---------------------------------------------------|
//! | `C rdfs:subClassOf D`                   | `?x a C` gives `?x a D`                           |
//! | `C owl:equivalentClass D`               | two `subClassOf` rules                            |
//! | `C owl:equivalentClass [ owl:onProperty P ; owl:someValuesFrom D ]` | `?x P ?y . ?y a D` gives `?x a C` |
//! | `P rdfs:subPropertyOf Q`                | `?x P ?y` gives `?x Q ?y`                         |
//! | `P owl:equivalentProperty Q`            | two `subPropertyOf` rules                         |
//! | `P owl:inverseOf Q`                     | `?x P ?y` gives `?y Q ?x`, and back               |
//! | `P a owl:SymmetricProperty`             | `?x P ?y` gives `?y P ?x`                         |
//! | `P a owl:TransitiveProperty`            | `?x P ?y . ?y P ?z` gives `?x P ?z`               |
//! | `P owl:propertyChainAxiom (P1 ... Pn)`  | `?x P1 ?y1 . ... ?yn-1 Pn ?z` gives `?x P ?z`     |
//! | `P rdfs:domain C`                       | `?x P ?y` gives `?x a C`                          |
//! | `P rdfs:range C`                        | `?x P ?y` gives `?y a C` (not for data types)     |
//!
//! By default, we translate only the axioms between `kg:` terms.
//! The mappings to schema.org (for example `kg:hasParent owl:equivalentProperty schema:parent`)
//! are documentation. With `include_mappings`, they also become rules.

use crate::error::{Error, Result};
use crate::graph::KG;
use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::{NamedOrBlankNode, Term};

/// The namespace of schema.org.
pub const SCHEMA_NS: &str = SCHEMA;

/// Only the rules for the mappings to schema.org, with their axioms. The Rules page shows them.
pub fn mapping_rules() -> Result<String> {
    let (axioms, _) = read_axioms(ONTOLOGY)?;
    let mut out = String::new();
    for axiom in axioms.iter().filter(|a| !a.is_internal()) {
        out += &format!("# {}\n", axiom.text());
        for rule in axiom.rules() {
            out += &format!("{rule}\n");
        }
    }
    Ok(out)
}

/// The ontology. It is part of the program.
pub const ONTOLOGY: &str = include_str!("../ontology/family.ttl");

const OWL: &str = "http://www.w3.org/2002/07/owl#";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const RDFS: &str = "http://www.w3.org/2000/01/rdf-schema#";
const XSD: &str = "http://www.w3.org/2001/XMLSchema#";
const SCHEMA: &str = "https://schema.org/";

/// One axiom that the translator knows. The strings are full IRIs.
#[derive(Debug, Clone, PartialEq)]
pub enum Axiom {
    SubClass(String, String),
    /// `class` is equivalent to "has a `property` value of type `filler`". `None` is any value.
    SomeValues {
        class: String,
        property: String,
        filler: Option<String>,
    },
    SubProperty(String, String),
    Inverse(String, String),
    Symmetric(String),
    Transitive(String),
    Chain(String, Vec<String>),
    Domain(String, String),
    Range(String, String),
}

impl Axiom {
    /// All the named terms of the axiom.
    fn terms(&self) -> Vec<&str> {
        match self {
            Axiom::SubClass(a, b)
            | Axiom::SubProperty(a, b)
            | Axiom::Inverse(a, b)
            | Axiom::Domain(a, b)
            | Axiom::Range(a, b) => vec![a, b],
            Axiom::Symmetric(p) | Axiom::Transitive(p) => vec![p],
            Axiom::Chain(p, chain) => std::iter::once(p.as_str())
                .chain(chain.iter().map(String::as_str))
                .collect(),
            Axiom::SomeValues {
                class,
                property,
                filler,
            } => std::iter::once(class.as_str())
                .chain([property.as_str()])
                .chain(filler.as_deref())
                .collect(),
        }
    }

    /// `true` if the axiom uses only `kg:` terms (and `owl:Thing`).
    pub fn is_internal(&self) -> bool {
        self.terms()
            .iter()
            .all(|t| t.starts_with(KG) || *t == format!("{OWL}Thing"))
    }

    /// The axiom in a short Turtle form, for a comment.
    pub fn text(&self) -> String {
        let s = |t: &str| short(t);
        match self {
            Axiom::SubClass(a, b) => format!("{} rdfs:subClassOf {}", s(a), s(b)),
            Axiom::SomeValues {
                class,
                property,
                filler,
            } => format!(
                "{} owl:equivalentClass [ owl:onProperty {} ; owl:someValuesFrom {} ]",
                s(class),
                s(property),
                filler.as_deref().map(s).unwrap_or_else(|| "owl:Thing".into())
            ),
            Axiom::SubProperty(a, b) => format!("{} rdfs:subPropertyOf {}", s(a), s(b)),
            Axiom::Inverse(a, b) => format!("{} owl:inverseOf {}", s(a), s(b)),
            Axiom::Symmetric(p) => format!("{} a owl:SymmetricProperty", s(p)),
            Axiom::Transitive(p) => format!("{} a owl:TransitiveProperty", s(p)),
            Axiom::Chain(p, chain) => format!(
                "{} owl:propertyChainAxiom ( {} )",
                s(p),
                chain.iter().map(|c| s(c)).collect::<Vec<_>>().join(" ")
            ),
            Axiom::Domain(p, c) => format!("{} rdfs:domain {}", s(p), s(c)),
            Axiom::Range(p, c) => format!("{} rdfs:range {}", s(p), s(c)),
        }
    }

    /// The rules for the axiom, one rule on each line.
    pub fn rules(&self) -> Vec<String> {
        let s = |t: &str| short(t);
        let rule = |head: String, body: String| format!("RULE {{ {head} }} WHERE {{ {body} }}");
        match self {
            Axiom::SubClass(c, d) => vec![rule(format!("?x a {}", s(d)), format!("?x a {}", s(c)))],
            Axiom::SomeValues {
                class,
                property,
                filler,
            } => {
                let body = match filler {
                    Some(f) => format!("?x {} ?y . ?y a {}", s(property), s(f)),
                    None => format!("?x {} ?y", s(property)),
                };
                vec![rule(format!("?x a {}", s(class)), body)]
            }
            Axiom::SubProperty(p, q) => vec![rule(format!("?x {} ?y", s(q)), format!("?x {} ?y", s(p)))],
            Axiom::Inverse(p, q) => vec![
                rule(format!("?y {} ?x", s(q)), format!("?x {} ?y", s(p))),
                rule(format!("?y {} ?x", s(p)), format!("?x {} ?y", s(q))),
            ],
            Axiom::Symmetric(p) => vec![rule(format!("?y {} ?x", s(p)), format!("?x {} ?y", s(p)))],
            Axiom::Transitive(p) => vec![rule(
                format!("?x {} ?z", s(p)),
                format!("?x {p} ?y . ?y {p} ?z", p = s(p)),
            )],
            Axiom::Chain(p, chain) => {
                let n = chain.len();
                let var = |i: usize| match (i, n) {
                    (0, _) => "?x".to_string(),
                    (i, n) if i == n => "?z".to_string(),
                    (_, 2) => "?y".to_string(),
                    (i, _) => format!("?y{i}"),
                };
                let body: Vec<String> = chain
                    .iter()
                    .enumerate()
                    .map(|(i, c)| format!("{} {} {}", var(i), s(c), var(i + 1)))
                    .collect();
                vec![rule(format!("?x {} ?z", s(p)), body.join(" . "))]
            }
            Axiom::Domain(p, c) => vec![rule(format!("?x a {}", s(c)), format!("?x {} ?y", s(p)))],
            Axiom::Range(p, c) => vec![rule(format!("?y a {}", s(c)), format!("?x {} ?y", s(p)))],
        }
    }
}

/// A short name for an IRI: `kg:hasParent`, `schema:parent`, or `<iri>`.
fn short(iri: &str) -> String {
    for (prefix, ns) in [
        ("kg", KG),
        ("schema", SCHEMA),
        ("owl", OWL),
        ("rdfs", RDFS),
        ("xsd", XSD),
    ] {
        if let Some(local) = iri.strip_prefix(ns)
            && !local.is_empty()
            && local.chars().all(|c| c.is_alphanumeric() || c == '_')
        {
            return format!("{prefix}:{local}");
        }
    }
    format!("<{iri}>")
}

/// The triples of a Turtle text, with blank nodes as `_:id`.
struct Triples(Vec<(String, String, String)>);

fn node(term: &Term) -> Option<String> {
    match term {
        Term::NamedNode(n) => Some(n.as_str().to_string()),
        Term::BlankNode(b) => Some(format!("_:{}", b.as_str())),
        _ => None,
    }
}

impl Triples {
    fn parse(turtle: &str) -> Result<Triples> {
        let mut out = Vec::new();
        for quad in RdfParser::from_format(RdfFormat::Turtle).for_slice(turtle.as_bytes()) {
            let quad = quad.map_err(|e| Error::new(format!("The ontology has an error: {e}")))?;
            let subject = match &quad.subject {
                NamedOrBlankNode::NamedNode(n) => n.as_str().to_string(),
                NamedOrBlankNode::BlankNode(b) => format!("_:{}", b.as_str()),
            };
            if let Some(object) = node(&quad.object) {
                out.push((subject, quad.predicate.as_str().to_string(), object));
            }
        }
        Ok(Triples(out))
    }

    /// All (subject, object) pairs of a predicate.
    fn pairs(&self, predicate: &str) -> Vec<(&str, &str)> {
        self.0
            .iter()
            .filter(|(_, p, _)| p == predicate)
            .map(|(s, _, o)| (s.as_str(), o.as_str()))
            .collect()
    }

    fn object(&self, subject: &str, predicate: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(s, p, _)| s == subject && p == predicate)
            .map(|(_, _, o)| o.as_str())
    }

    /// The members of an RDF list.
    fn list<'a>(&'a self, mut head: &'a str) -> Vec<String> {
        let mut out = Vec::new();
        while head != format!("{RDF}nil") {
            let Some(first) = self.object(head, &format!("{RDF}first")) else {
                break;
            };
            out.push(first.to_string());
            let Some(rest) = self.object(head, &format!("{RDF}rest")) else {
                break;
            };
            head = rest;
        }
        out
    }
}

/// Read the axioms of an ontology. The result also has the axioms that we cannot translate,
/// as text, for example a subclass of a restriction.
pub fn read_axioms(turtle: &str) -> Result<(Vec<Axiom>, Vec<String>)> {
    let t = Triples::parse(turtle)?;
    let mut axioms = Vec::new();
    let mut skipped = Vec::new();
    let named = |x: &str| !x.starts_with("_:");
    let is_data_type = |c: &str| c.starts_with(XSD) || c == format!("{RDFS}Literal");

    for (c, d) in t.pairs(&format!("{RDFS}subClassOf")) {
        if named(c) && named(d) {
            axioms.push(Axiom::SubClass(c.into(), d.into()));
        } else {
            skipped.push(format!("{} rdfs:subClassOf {}", short(c), short(d)));
        }
    }
    for (c, d) in t.pairs(&format!("{OWL}equivalentClass")) {
        if named(c) && named(d) {
            axioms.push(Axiom::SubClass(c.into(), d.into()));
            axioms.push(Axiom::SubClass(d.into(), c.into()));
        } else if let (true, Some(property)) = (named(c), t.object(d, &format!("{OWL}onProperty"))) {
            let filler = t.object(d, &format!("{OWL}someValuesFrom"));
            match filler {
                Some(f) => axioms.push(Axiom::SomeValues {
                    class: c.into(),
                    property: property.into(),
                    filler: (f != format!("{OWL}Thing")).then(|| f.to_string()),
                }),
                None => skipped.push(format!("{} owl:equivalentClass [ a restriction ]", short(c))),
            }
        } else {
            skipped.push(format!("{} owl:equivalentClass [ ... ]", short(c)));
        }
    }
    for (p, q) in t.pairs(&format!("{RDFS}subPropertyOf")) {
        axioms.push(Axiom::SubProperty(p.into(), q.into()));
    }
    for (p, q) in t.pairs(&format!("{OWL}equivalentProperty")) {
        axioms.push(Axiom::SubProperty(p.into(), q.into()));
        axioms.push(Axiom::SubProperty(q.into(), p.into()));
    }
    for (p, q) in t.pairs(&format!("{OWL}inverseOf")) {
        axioms.push(Axiom::Inverse(p.into(), q.into()));
    }
    for (p, class) in t.pairs(&format!("{RDF}type")) {
        if class == format!("{OWL}SymmetricProperty") {
            axioms.push(Axiom::Symmetric(p.into()));
        } else if class == format!("{OWL}TransitiveProperty") {
            axioms.push(Axiom::Transitive(p.into()));
        }
    }
    for (p, list) in t.pairs(&format!("{OWL}propertyChainAxiom")) {
        let chain = t.list(list);
        if chain.len() >= 2 && chain.iter().all(|c| named(c)) {
            axioms.push(Axiom::Chain(p.into(), chain));
        } else {
            skipped.push(format!("{} owl:propertyChainAxiom ( ... )", short(p)));
        }
    }
    for (p, c) in t.pairs(&format!("{RDFS}domain")) {
        axioms.push(Axiom::Domain(p.into(), c.into()));
    }
    for (p, c) in t.pairs(&format!("{RDFS}range")) {
        if is_data_type(c) {
            skipped.push(format!("{} rdfs:range {} (a data type: no rule)", short(p), short(c)));
        } else {
            axioms.push(Axiom::Range(p.into(), c.into()));
        }
    }
    Ok((axioms, skipped))
}

/// Translate the axioms of an ontology to SPARQL 1.2 RL rules.
/// Each rule has a comment with its axiom. A rule that is already there is not written again.
pub fn to_rules(turtle: &str, include_mappings: bool) -> Result<String> {
    let (axioms, skipped) = read_axioms(turtle)?;
    let mut out = String::from(
        "# Rules made from the OWL axioms in ontology/family.ttl (src/owl.rs makes them).\n\
         # Do not change these rules here. Change the ontology.\n\n",
    );
    out += &format!("PREFIX kg: <{KG}>\n");
    if include_mappings {
        out += &format!("PREFIX schema: <{SCHEMA}>\n");
    }
    out += "\n";
    let mut seen: Vec<String> = Vec::new();
    let mut mappings = 0;
    for axiom in &axioms {
        if !axiom.is_internal() && !include_mappings {
            mappings += 1;
            continue;
        }
        let rules: Vec<String> = axiom.rules().into_iter().filter(|r| !seen.contains(r)).collect();
        if rules.is_empty() {
            continue;
        }
        out += &format!("# {}\n", axiom.text());
        for rule in rules {
            out += &format!("{rule}\n");
            seen.push(rule);
        }
    }
    if mappings > 0 {
        out += &format!("\n# {mappings} axioms map kg: terms to schema.org. They are documentation: no rules.\n");
    }
    for s in &skipped {
        out += &format!("# No rule for: {s}\n");
    }
    Ok(out)
}

/// All the rules of the demo: the rules from the ontology, then the rules in `rules/family.srl`.
/// With `include_mappings`, the rules from the ontology also give the schema.org terms.
pub fn all_rules(family_rules: &str, include_mappings: bool) -> Result<String> {
    let mut out = to_rules(ONTOLOGY, include_mappings)?;
    out += "\n# ----- The rules in rules/family.srl -----\n\n";
    // The PREFIX of kg: is already at the start.
    for line in family_rules
        .lines()
        .filter(|l| !l.trim_start().starts_with("PREFIX kg:"))
    {
        out += line;
        out += "\n";
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ontology_gives_rules_for_the_family_axioms() {
        let rules = to_rules(ONTOLOGY, false).unwrap();
        assert!(
            rules.contains(
                "# kg:hasSibling a owl:SymmetricProperty\nRULE { ?y kg:hasSibling ?x } WHERE { ?x kg:hasSibling ?y }"
            ),
            "{rules}"
        );
        assert!(rules.contains("RULE { ?y kg:hasChild ?x } WHERE { ?x kg:hasParent ?y }"));
        assert!(rules.contains(
            "# kg:hasGrandparent owl:propertyChainAxiom ( kg:hasParent kg:hasParent )\nRULE { ?x kg:hasGrandparent ?z } WHERE { ?x kg:hasParent ?y . ?y kg:hasParent ?z }"
        ));
        assert!(rules.contains("RULE { ?x kg:hasAncestor ?z } WHERE { ?x kg:hasAncestor ?y . ?y kg:hasAncestor ?z }"));
        assert!(rules.contains("RULE { ?x a kg:Student } WHERE { ?x kg:enrolledIn ?y }"));
        assert!(rules.contains("RULE { ?x kg:hasTeacher ?z } WHERE { ?x kg:enrolledIn ?y . ?y kg:teacher ?z }"));
        // No rules for schema.org, and no rule for a data type.
        assert!(!rules.contains("schema:"));
        assert!(rules.contains("# No rule for: kg:gender rdfs:range xsd:string"));
        crate::rules::compile(&rules).unwrap();
    }

    #[test]
    fn the_mappings_to_schema_org_can_also_be_rules() {
        let rules = to_rules(ONTOLOGY, true).unwrap();
        assert!(
            rules.contains("RULE { ?x schema:parent ?y } WHERE { ?x kg:hasParent ?y }"),
            "{rules}"
        );
        assert!(rules.contains("RULE { ?x a schema:Person } WHERE { ?x a kg:Person }"));
        crate::rules::compile(&rules).unwrap();
    }

    #[test]
    fn the_mapping_rules_are_only_the_schema_org_rules() {
        let rules = mapping_rules().unwrap();
        assert!(
            rules.contains("# kg:hasParent rdfs:subPropertyOf schema:parent"),
            "{rules}"
        );
        assert!(
            rules
                .lines()
                .filter(|l| l.starts_with("RULE"))
                .all(|l| l.contains("schema:"))
        );
    }

    #[test]
    fn other_axioms_are_translated_too() {
        let ttl = r#"
            @prefix kg: <http://example.org/kg#> . @prefix owl: <http://www.w3.org/2002/07/owl#> .
            kg:Parent owl:equivalentClass [ owl:onProperty kg:hasChild ; owl:someValuesFrom owl:Thing ] .
            kg:hasGreatGrandparent owl:propertyChainAxiom ( kg:hasParent kg:hasParent kg:hasParent ) .
        "#;
        let rules = to_rules(ttl, false).unwrap();
        assert!(
            rules.contains("RULE { ?x a kg:Parent } WHERE { ?x kg:hasChild ?y }"),
            "{rules}"
        );
        assert!(rules.contains(
            "RULE { ?x kg:hasGreatGrandparent ?z } WHERE { ?x kg:hasParent ?y1 . ?y1 kg:hasParent ?y2 . ?y2 kg:hasParent ?z }"
        ));
    }

    #[test]
    fn a_wrong_ontology_gives_a_clear_error() {
        let e = to_rules("kg:a kg:b", false).unwrap_err();
        assert!(e.0.starts_with("The ontology has an error"), "{}", e.0);
    }
}
