//! The rules page: the ontology, the rules, the inferred triples and the schema.org mappings.

use super::*;

/// The page with the family rules (SPARQL 1.2 RL) and the inferred triples.
/// The state of the schema.org mappings for the Rules page.
pub struct MappingsView<'a> {
    /// The mappings are rules now.
    pub on: bool,
    /// The rules that the mappings give.
    pub rules: &'a str,
}

pub fn rules(
    lang: Lang,
    ontology: &str,
    rules_text: &str,
    counts: &[(String, usize)],
    mappings: &MappingsView,
) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut rows = String::new();
    for (property, count) in counts {
        let query = format!(
            "SELECT ?person ?name ?relative ?relativeName WHERE {{\n  ?person {property} ?relative .\n  OPTIONAL {{ ?person kg:name ?name }}\n  OPTIONAL {{ ?relative kg:name ?relativeName }}\n}}"
        );
        rows += &format!(
            r#"<tr><td><code>{p}</code></td><td class="num">{count}</td><td><a href="/sparql?query={q}">{see}</a></td></tr>"#,
            p = esc(property),
            q = url_encode(&query),
            see = t("See them with SPARQL"),
        );
    }
    if counts.is_empty() {
        rows = format!(
            r#"<tr><td colspan="3" class="muted">{}</td></tr>"#,
            t("No inferred triples yet. Add some family data.")
        );
    }
    page(
        lang,
        t("Rules"),
        &format!(
            r#"<h1>{title}</h1>
<div class="card"><p>{intro1}</p><p>{intro2}</p><p>{intro3}</p></div>
<div class="card"><h2>{inferred_t}</h2>
<div class="scroll"><table><tr><th>{property_t}</th><th>{triples_t}</th><th></th></tr>{rows}</table></div>
<p class="muted">{graph_note}</p></div>
{mappings_card}
<div class="card"><h2>{ontology_t}</h2><p>{ontology_note}</p><p><a href="/ontology.ttl">ontology.ttl</a></p>
<details><summary>{show}</summary><pre>{ontology}</pre></details></div>
<div class="card"><h2>{rules_t}</h2><p class="muted">{file_note}</p><pre>{rules}</pre></div>"#,
            mappings_card = mappings_card(lang, mappings),
            ontology_t = t("The OWL ontology"),
            ontology_note = t(
                "The file ontology/family.ttl defines the classes and the properties, with mappings to schema.org. Some axioms are rules, for example a symmetric property, an inverse property or a property chain. The program translates these axioms to SPARQL 1.2 RL rules. The other rules (a test on the gender, or FILTER) are in rules/family.srl."
            ),
            show = t("Show the ontology"),
            ontology = esc(ontology),
            title = t("Family rules"),
            intro1 = t(
                "The graph stores only a few basic links: kg:hasParent, kg:hasSibling, kg:gender, kg:enrolledIn and kg:teacher."
            ),
            intro2 = t(
                "Rules in SPARQL 1.2 RL infer the other relations, for example kg:hasGrandfather, kg:hasAunt and kg:hasCousin. The rudof engine runs the rules after each change."
            ),
            intro3 = t(
                "The inferred triples are in a separate named graph. The data file keeps only the facts that people gave. SPARQL queries see both."
            ),
            inferred_t = t("Inferred triples"),
            property_t = t("Property"),
            triples_t = t("Triples"),
            graph_note = t("The Turtle text on the Graph page shows only the stored facts."),
            rules_t = t("The rules"),
            file_note = t(
                "First the rules from the OWL axioms, then the rules of the file rules/family.srl. Both files are part of the program. Change them and run cargo run again."
            ),
            rules = esc(rules_text),
        ),
    )
}

/// The card that switches the schema.org mappings on and off.
pub(super) fn mappings_card(lang: Lang, m: &MappingsView) -> String {
    let t = |s: &'static str| tr(lang, s);
    let query = "SELECT ?child ?parent WHERE {\n  ?c a schema:Person ; schema:parent ?p .\n  OPTIONAL { ?c kg:name ?child }\n  OPTIONAL { ?p kg:name ?parent }\n}";
    let (state, button, value) = if m.on {
        (
            t("On: the rules also give the schema.org terms."),
            t("Switch off the schema.org mappings"),
            "off",
        )
    } else {
        (
            t("Off: the mappings are only documentation."),
            t("Switch on the schema.org mappings"),
            "on",
        )
    };
    let try_it = if m.on {
        format!(
            r#"<p><a href="/sparql?query={q}">{try_t}</a></p>"#,
            q = url_encode(query),
            try_t = t("Try a query with schema.org terms")
        )
    } else {
        String::new()
    };
    format!(
        r#"<div class="card" id="mappings"><h2>{title}</h2>
<p>{intro}</p>
<p><b>{state}</b></p>
<form method="post" action="/rules/mappings"><input type="hidden" name="on" value="{value}"><button>{button}</button></form>
{try_it}
<p class="muted">{note}</p>
<details><summary>{show}</summary><pre>{rules}</pre></details></div>"#,
        title = t("Mappings to schema.org"),
        intro = t(
            "The ontology maps the kg: terms to schema.org, for example kg:hasParent to schema:parent and kg:Person to schema:Person. Switch on the mappings to use them as rules. Then SPARQL queries can use the schema.org terms."
        ),
        note = t(
            "With the mappings, the graph has many more inferred triples. The setting is only in memory: after a restart, it is off. The data file does not change."
        ),
        show = t("Show the rules of the mappings"),
        rules = esc(m.rules),
    )
}

/// The result of a query on the SPARQL page: the table and the time, or the error.
pub type SparqlResult<'a> = Result<(&'a Table, u64), &'a str>;
