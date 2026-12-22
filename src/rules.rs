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

/// One family rule as text: `RULE { ?s kg:property ?o } WHERE { body }`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleText {
    /// The whole rule, as in the rule file.
    pub text: String,
    /// The variable of the subject in the head, for example `?x`.
    pub subject: String,
    /// The variable of the object in the head, for example `?g`.
    pub object: String,
    /// The patterns after `WHERE`, with no braces.
    pub body: String,
}

/// The family rules that infer a property, for example `hasGrandmother`.
/// The grounding phase uses them to explain an inferred fact.
pub fn rules_for(property: &str) -> Vec<RuleText> {
    let wanted = format!("kg:{property}");
    FAMILY_RULES
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("RULE {"))
        .filter_map(|line| {
            let (head, rest) = line.strip_prefix("RULE {")?.split_once("} WHERE {")?;
            let body = rest.trim().strip_suffix('}')?.trim();
            let parts: Vec<&str> = head.split_whitespace().collect();
            (parts.len() == 3 && parts[1] == wanted).then(|| RuleText {
                text: line.to_string(),
                subject: parts[0].to_string(),
                object: parts[2].trim_end_matches('.').to_string(),
                body: body.to_string(),
            })
        })
        .collect()
}

/// Replace a variable (like `?x`) with a value. `?x` does not match `?xy`.
pub fn bind_var(text: &str, var: &str, value: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find(var) {
        let after = &rest[i + var.len()..];
        let ends = after.chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
        out += &rest[..i];
        out += if ends { value } else { var };
        rest = after;
    }
    out + rest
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

    #[test]
    fn we_find_the_rules_of_a_property() {
        let rules = rules_for("hasGrandmother");
        assert_eq!(rules.len(), 1);
        assert_eq!(rules[0].subject, "?x");
        assert_eq!(rules[0].object, "?g");
        assert_eq!(rules[0].body, "?x kg:hasGrandparent ?g . ?g kg:gender \"female\"");
        // Two rules infer the ancestors.
        assert_eq!(rules_for("hasAncestor").len(), 2);
        assert!(rules_for("hasParent").is_empty());
    }

    #[test]
    fn a_variable_is_replaced_only_as_a_whole_word() {
        assert_eq!(bind_var("?x a ?xy . ?x", "?x", "<a>"), "<a> a ?xy . <a>");
    }
}
