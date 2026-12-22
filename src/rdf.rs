//! The RDF basics that all parts share: the namespaces, the SPARQL prefixes,
//! the result table and two text helpers.
//!
//! This module has no dependencies on the rest of the code. Thus the graph,
//! Wikidata and the ontology can all use it without a dependency cycle.

/// The namespace of our small vocabulary.
pub const KG: &str = "http://example.org/kg#";
/// The start of the IRIs of persons.
pub const PERSON: &str = "http://example.org/kg/person/";
/// The start of the IRIs of courses.
pub const COURSE: &str = "http://example.org/kg/course/";
/// The start of the IRIs of occupations that are not in Wikidata.
pub const OCCUPATION: &str = "http://example.org/kg/occupation/";
/// The start of the IRIs of institutions that are not in Wikidata.
pub const INSTITUTION: &str = "http://example.org/kg/institution/";
/// The start of all Wikidata entity IRIs.
pub const WD_ENTITY: &str = "http://www.wikidata.org/entity/";
/// The start of the IRIs for places that are not in Wikidata.
pub const LOCAL_PLACE: &str = "http://example.org/kg/place/";
/// The namespace of schema.org.
pub const SCHEMA_NS: &str = "https://schema.org/";

/// The prefixes that all SPARQL queries can use without a declaration.
pub const PREFIXES: [(&str, &str); 10] = [
    ("kg", KG),
    ("person", PERSON),
    ("course", COURSE),
    ("occupation", OCCUPATION),
    ("institution", INSTITUTION),
    ("place", LOCAL_PLACE),
    ("wd", WD_ENTITY),
    ("schema", SCHEMA_NS),
    ("rdf", "http://www.w3.org/1999/02/22-rdf-syntax-ns#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
];

/// The maximum number of rows that a query gives back.
pub const MAX_ROWS: usize = 500;

/// The result of a SPARQL query, as a simple table of text.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// The table as Markdown text. We give this text to the LLM.
    pub fn to_markdown(&self) -> String {
        if self.rows.is_empty() {
            return "(no results)".to_string();
        }
        let mut out = format!("| {} |\n", self.columns.join(" | "));
        out += &format!("|{}\n", "---|".repeat(self.columns.len()));
        for row in &self.rows {
            out += &format!("| {} |\n", row.join(" | "));
        }
        out
    }
}

/// Make a text easy to compare: lower case, no accents, no punctuation, single spaces.
pub fn normalize(text: &str) -> String {
    let mut out = String::new();
    for c in text.to_lowercase().chars() {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        };
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Write an IRI with a short prefix, for example `wd:Q29`.
pub fn shorten(iri: &str) -> String {
    for (name, base) in PREFIXES {
        if let Some(rest) = iri.strip_prefix(base)
            && !rest.is_empty()
            && !rest.contains(['/', '#'])
        {
            return format!("{name}:{rest}");
        }
    }
    iri.to_string()
}
