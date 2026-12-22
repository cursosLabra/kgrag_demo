//! Inference with rules: SPARQL 1.2 RL (the SPARQL Rule Language).
//!
//! The graph stores only the basic family links: `kg:hasParent`, `kg:hasSibling` and `kg:gender`.
//! The rules in `rules/family.srl` infer the other relations,
//! for example `kg:hasGrandfather`, `kg:hasAunt` and `kg:hasCousin`.
//! The rudof engine (`rudof_rl`) runs the rules.
//!
//! The inferred triples go to a separate named graph, [`INFERRED_GRAPH`].
//! Thus the data file keeps only the facts that people gave.

use crate::error::{Error, Result};
use rudof_rdf::rdf_core::RDFFormat;
use rudof_rdf::rdf_impl::{OxigraphInMemory, ReaderMode};
use rudof_rl::{RuleSetIR, RuleSetParser};

/// The family rules. They are part of the program.
pub const FAMILY_RULES: &str = include_str!("../rules/family.srl");

/// The named graph for the inferred triples.
pub const INFERRED_GRAPH: &str = "http://example.org/kg/inferred";

/// Compile the rules: parse them, check them and put them in strata.
pub fn compile(rules: &str) -> Result<RuleSetIR> {
    let rule_set =
        RuleSetParser::parse(rules, None).map_err(|e| Error::new(format!("The rules have an error: {e}")))?;
    RuleSetIR::compile(&rule_set).map_err(|e| Error::new(format!("The rules have an error: {e}")))
}

/// Run the rules on a graph in Turtle.
/// Return the inferred triples as N-Triples text. The text has only new triples.
pub fn infer(rules: &RuleSetIR, turtle: &str) -> Result<String> {
    let base = OxigraphInMemory::from_str(turtle, &RDFFormat::Turtle, None, &ReaderMode::Strict)
        .map_err(|e| Error::new(format!("The rules cannot read the graph: {e}")))?;
    let inferred = rules
        .infer(&base)
        .map_err(|e| Error::new(format!("The rules failed: {e}")))?;
    let mut out = String::new();
    for triple in inferred.triples() {
        out += &format!("{} {} {} .\n", triple.subject, triple.predicate, triple.object);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_family_rules_compile() {
        compile(FAMILY_RULES).unwrap();
    }

    #[test]
    fn the_rules_infer_a_grandfather_and_an_aunt() {
        let turtle = r#"
            PREFIX kg: <http://example.org/kg#>
            PREFIX : <http://example.org/kg/person/>
            :ana kg:hasParent :juan .
            :juan kg:gender "male" ; kg:hasParent :paco ; kg:hasSibling :eva .
            :paco kg:gender "male" .
            :eva kg:gender "female" .
        "#;
        let out = infer(&compile(FAMILY_RULES).unwrap(), turtle).unwrap();
        let has = |s: &str, p: &str, o: &str| {
            out.contains(&format!(
                "<http://example.org/kg/person/{s}> <http://example.org/kg#{p}> <http://example.org/kg/person/{o}> ."
            ))
        };
        assert!(has("ana", "hasFather", "juan"), "{out}");
        assert!(has("ana", "hasGrandfather", "paco"));
        assert!(has("ana", "hasGrandparentFatherSide", "paco"));
        assert!(has("ana", "hasAunt", "eva"));
        assert!(has("ana", "hasUncleOrAuntFatherSide", "eva"));
        assert!(has("eva", "hasSibling", "juan"));
        assert!(has("ana", "hasAncestor", "paco"));
        assert!(has("paco", "hasDescendant", "ana"));
        // The base triples are not in the output.
        assert!(!has("ana", "hasParent", "juan"));
    }

    #[test]
    fn a_wrong_rule_gives_a_clear_error() {
        let error = compile("RULE { ?x <p> ?y } WHERE {").unwrap_err();
        assert!(error.0.starts_with("The rules have an error"), "{}", error.0);
    }
}
