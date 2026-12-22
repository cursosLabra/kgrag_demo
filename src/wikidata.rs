//! Places and the link to Wikidata.
//!
//! We use the public Wikidata API to find places.
//! We keep the Wikidata IRI of each place in our graph.
//! Later the chat can get more facts about the place from Wikidata.

use crate::error::{Error, Result};
use crate::graph::{MAX_ROWS, Table, shorten};
use crate::i18n::Lang;
use async_trait::async_trait;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The start of all Wikidata entity IRIs.
pub const WD_ENTITY: &str = "http://www.wikidata.org/entity/";
/// The start of the IRIs for places that are not in Wikidata.
pub const LOCAL_PLACE: &str = "http://example.org/kg/place/";

const API: &str = "https://www.wikidata.org/w/api.php";
const SPARQL_ENDPOINT: &str = "https://query.wikidata.org/sparql";

/// The most answers that the client keeps in its cache.
const MAX_CACHED: usize = 2000;
/// The shortest time between two requests to Wikidata.
const MIN_GAP: Duration = Duration::from_millis(200);
/// The pause after a "429 Too Many Requests" answer without a `Retry-After` header.
const DEFAULT_PAUSE: Duration = Duration::from_secs(60);

/// The User-Agent header for Wikidata.
/// The Wikimedia User-Agent policy asks for a contact: an email address or a URL.
/// Wikimedia can block or limit clients without a contact.
pub fn user_agent(contact: Option<&str>) -> String {
    let contact: Option<String> = contact
        .map(|c| c.chars().filter(|ch| !ch.is_control()).collect::<String>())
        .map(|c| c.trim().to_string())
        .filter(|c| !c.is_empty());
    match contact {
        Some(contact) => format!("kgrag-demo/0.2 ({contact}; teaching demo) reqwest/0.13"),
        None => "kgrag-demo/0.2 (teaching demo; no contact set) reqwest/0.13".to_string(),
    }
}

/// Read the `Retry-After` header: a number of seconds. We do not read the date form.
pub fn retry_after(value: Option<&str>) -> Duration {
    value
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(|s| Duration::from_secs(s.clamp(1, 3600)))
        .unwrap_or(DEFAULT_PAUSE)
}

/// A place, for example a city or a country.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Place {
    /// The IRI of the place. Usually a Wikidata IRI.
    pub iri: String,
    /// The English name.
    pub label: String,
    /// The Spanish name, if we know it.
    pub label_es: Option<String>,
    /// A short English description from Wikidata.
    pub description: Option<String>,
    /// The number of people that live there.
    pub population: Option<u64>,
    /// The country of the place.
    pub country: Option<Box<Place>>,
}

impl Place {
    /// Make a place that is not in Wikidata. We know only its name.
    pub fn local(name: &str) -> Place {
        let slug: String = name
            .trim()
            .chars()
            .map(|c| {
                if c.is_alphanumeric() {
                    c.to_ascii_lowercase()
                } else {
                    '-'
                }
            })
            .collect();
        Place {
            iri: format!("{LOCAL_PLACE}{slug}"),
            label: name.trim().to_string(),
            ..Place::default()
        }
    }

    /// The Wikidata identifier, for example `Q2807`. `None` for local places.
    pub fn qid(&self) -> Option<&str> {
        qid_from_iri(&self.iri)
    }

    /// The English name and, if we know it, the Spanish name.
    pub fn names(&self) -> Vec<&str> {
        let mut names = vec![self.label.as_str()];
        if let Some(es) = &self.label_es {
            names.push(es);
        }
        names
    }

    /// A name for people to read, for example "Madrid (Spain)".
    pub fn display_name(&self) -> String {
        self.display_name_in(Lang::En)
    }

    /// The name in a language. If we have no Spanish name, we use the English name.
    pub fn label_in(&self, lang: Lang) -> &str {
        match (lang, &self.label_es) {
            (Lang::Es, Some(es)) => es,
            _ => &self.label,
        }
    }

    /// A name for people to read in a language, for example "Sevilla (España)".
    pub fn display_name_in(&self, lang: Lang) -> String {
        match &self.country {
            Some(country) if country.iri != self.iri => {
                format!("{} ({})", self.label_in(lang), country.label_in(lang))
            }
            _ => self.label_in(lang).to_string(),
        }
    }
}

/// One result of a place search.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct Candidate {
    pub qid: String,
    pub label: String,
    pub description: String,
}

/// Something that can find places.
/// The real one uses Wikidata. Tests use a fake one.
#[async_trait]
pub trait PlaceService: Send + Sync {
    /// Find places with this name.
    async fn search(&self, text: &str) -> Result<Vec<Candidate>>;
    /// Find places with this name. The names and descriptions are in a language, if possible.
    async fn search_in(&self, text: &str, _lang: Lang) -> Result<Vec<Candidate>> {
        self.search(text).await
    }
    /// Get all the data about one place, with its country.
    async fn place(&self, qid: &str) -> Result<Place>;
    /// Get the larger places that contain these places: province, region, country, continent.
    async fn hierarchy(&self, qids: &[String]) -> Result<Hierarchy>;
    /// Find occupations and professions with this name, for example "engineer" (`Q81096`).
    async fn search_occupation(&self, _text: &str, _lang: Lang) -> Result<Vec<Candidate>> {
        Err(Error::new("Wikidata is off."))
    }
    /// Find any item with this name, for example a university.
    async fn search_item(&self, text: &str, lang: Lang) -> Result<Vec<Candidate>> {
        self.search_in(text, lang).await
    }
    /// Find Wikidata properties (like `P1082`, population) that match some words.
    async fn search_property(&self, _text: &str, _lang: Lang) -> Result<Vec<Candidate>> {
        Err(Error::new("Wikidata is off."))
    }
    /// Run any SPARQL query on the Wikidata Query Service. The SPARQL page uses it.
    async fn sparql(&self, _query: &str) -> Result<Table> {
        Err(Error::new("Wikidata is off."))
    }
}

/// The places that contain other places, as Wikidata tells.
/// We use the properties P131 (located in), P17 (country) and P30 (continent).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Hierarchy {
    /// The names of the places, by Wikidata identifier.
    pub places: HashMap<String, Place>,
    /// The direct links: (smaller place, larger place), as Wikidata identifiers.
    pub links: Vec<(String, String)>,
}

impl Hierarchy {
    /// Add a direct link. We keep each link only one time.
    pub fn link(&mut self, child: &str, parent: &str) {
        let link = (child.to_string(), parent.to_string());
        if child != parent && !self.links.contains(&link) {
            self.links.push(link);
        }
    }

    /// All the places that contain `qid`, the smallest first.
    pub fn ancestors(&self, qid: &str) -> Vec<String> {
        ancestors_in_order(qid, |q| {
            self.links
                .iter()
                .filter(|(c, _)| c == q)
                .map(|(_, p)| p.clone())
                .collect()
        })
    }
}

/// Find all the ancestors of a node. The smallest places come first:
/// a place comes before all the places that contain it (a topological order).
pub fn ancestors_in_order(start: &str, parents: impl Fn(&str) -> Vec<String>) -> Vec<String> {
    // 1. Find all the nodes above the start node.
    let mut found: Vec<String> = Vec::new();
    let mut todo = vec![start.to_string()];
    let mut edges: Vec<(String, String)> = Vec::new();
    while let Some(node) = todo.pop() {
        for parent in parents(&node) {
            edges.push((node.clone(), parent.clone()));
            if parent != start && !found.contains(&parent) {
                found.push(parent.clone());
                todo.push(parent);
            }
        }
    }
    // 2. Sort them: a node goes out when no remaining node points to it.
    let mut order = Vec::new();
    let mut remaining = found.clone();
    while !remaining.is_empty() {
        let next = remaining
            .iter()
            .position(|n| !edges.iter().any(|(c, p)| p == n && remaining.contains(c)))
            .unwrap_or(0); // A cycle in the data. We take any node.
        order.push(remaining.remove(next));
    }
    order
}

/// The SPARQL query for the Wikidata Query Service that gets the hierarchy of some places.
pub fn hierarchy_query(qids: &[String]) -> String {
    let values: Vec<String> = qids.iter().filter(|q| is_qid(q)).map(|q| format!("wd:{q}")).collect();
    format!(
        "SELECT ?child ?parent ?en ?es WHERE {{
  VALUES ?place {{ {} }}
  ?place (wdt:P131|wdt:P17|wdt:P30)* ?child .
  ?child wdt:P131|wdt:P17|wdt:P30 ?parent .
  OPTIONAL {{ ?parent rdfs:label ?en FILTER(LANG(?en) = \"en\") }}
  OPTIONAL {{ ?parent rdfs:label ?es FILTER(LANG(?es) = \"es\") }}
}}",
        values.join(" ")
    )
}

/// Read the results of `hierarchy_query`.
pub fn parse_hierarchy(json: &Value) -> Hierarchy {
    let mut hierarchy = Hierarchy::default();
    let Some(rows) = json["results"]["bindings"].as_array() else {
        return hierarchy;
    };
    for row in rows {
        let child = row["child"]["value"].as_str().and_then(qid_from_iri);
        let parent = row["parent"]["value"].as_str().and_then(qid_from_iri);
        let (Some(child), Some(parent)) = (child, parent) else {
            continue;
        };
        hierarchy.link(child, parent);
        let text = |key: &str| row[key]["value"].as_str().map(String::from);
        let place = hierarchy.places.entry(parent.to_string()).or_insert_with(|| Place {
            iri: format!("{WD_ENTITY}{parent}"),
            label: parent.to_string(),
            ..Place::default()
        });
        if let Some(en) = text("en") {
            place.label = en;
        } else if let (Some(es), true) = (text("es"), place.label == parent) {
            place.label = es;
        }
        if let Some(es) = text("es") {
            place.label_es = Some(es);
        }
    }
    hierarchy
}

/// Read the JSON results of any SPARQL query as a table of text.
pub fn parse_sparql_table(json: &Value) -> Table {
    if let Some(answer) = json["boolean"].as_bool() {
        return Table {
            columns: vec!["answer".to_string()],
            rows: vec![vec![answer.to_string()]],
        };
    }
    let columns: Vec<String> = json["head"]["vars"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(String::from))
        .collect();
    let rows = json["results"]["bindings"]
        .as_array()
        .into_iter()
        .flatten()
        .take(MAX_ROWS)
        .map(|row| {
            columns
                .iter()
                .map(|c| {
                    let cell = &row[c.as_str()];
                    let value = cell["value"].as_str().unwrap_or_default();
                    if cell["type"] == "uri" {
                        shorten(value)
                    } else {
                        value.to_string()
                    }
                })
                .collect()
        })
        .collect();
    Table { columns, rows }
}

/// Return `true` if the text is a Wikidata item identifier like `Q42`.
pub fn is_qid(text: &str) -> bool {
    text.len() > 1 && text.starts_with('Q') && text[1..].chars().all(|c| c.is_ascii_digit())
}

/// Return `true` if the text is a Wikidata property identifier like `P17`.
pub fn is_pid(text: &str) -> bool {
    text.len() > 1 && text.starts_with('P') && text[1..].chars().all(|c| c.is_ascii_digit())
}

/// The prefixes that the Wikidata Query Service knows with no declaration.
pub const WIKIDATA_PREFIXES: [(&str, &str); 10] = [
    ("wd", "http://www.wikidata.org/entity/"),
    ("wdt", "http://www.wikidata.org/prop/direct/"),
    ("p", "http://www.wikidata.org/prop/"),
    ("ps", "http://www.wikidata.org/prop/statement/"),
    ("pq", "http://www.wikidata.org/prop/qualifier/"),
    ("wikibase", "http://wikiba.se/ontology#"),
    ("bd", "http://www.bigdata.com/rdf#"),
    ("rdfs", "http://www.w3.org/2000/01/rdf-schema#"),
    ("schema", "http://schema.org/"),
    ("xsd", "http://www.w3.org/2001/XMLSchema#"),
];

/// Check the syntax of a query for Wikidata, with no network call.
/// It returns the error of the parser.
pub fn check_query(query: &str) -> std::result::Result<(), String> {
    let mut evaluator = oxigraph::sparql::SparqlEvaluator::new();
    for (name, iri) in WIKIDATA_PREFIXES {
        evaluator = evaluator.with_prefix(name, iri).map_err(|e| e.to_string())?;
    }
    evaluator.parse_query(query).map(|_| ()).map_err(|e| e.to_string())
}

/// Get the identifier from a Wikidata IRI.
pub fn qid_from_iri(iri: &str) -> Option<&str> {
    iri.strip_prefix(WD_ENTITY).filter(|q| is_qid(q))
}

/// Read the results of the `wbsearchentities` API.
pub fn parse_search(json: &Value) -> Vec<Candidate> {
    let Some(items) = json["search"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let qid = item["id"].as_str()?;
            if !is_qid(qid) && !is_pid(qid) {
                return None;
            }
            Some(Candidate {
                qid: qid.to_string(),
                label: item["label"].as_str().unwrap_or(qid).to_string(),
                description: item["description"].as_str().unwrap_or("").to_string(),
            })
        })
        .collect()
}

/// The data about one entity that we read from the `wbgetentities` API.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Entity {
    pub label: Option<String>,
    pub label_es: Option<String>,
    pub description: Option<String>,
    pub population: Option<u64>,
    /// The Wikidata identifier of the country (property P17).
    pub country_qid: Option<String>,
}

/// Read one entity from the result of the `wbgetentities` API.
pub fn parse_entity(json: &Value, qid: &str) -> Option<Entity> {
    let entity = &json["entities"][qid];
    if !entity.is_object() || entity.get("missing").is_some() {
        return None;
    }
    let text = |field: &str, lang: &str| entity[field][lang]["value"].as_str().map(String::from);
    let first_claim = |property: &str| &entity["claims"][property][0]["mainsnak"]["datavalue"]["value"];
    let population = first_claim("P1082")["amount"]
        .as_str()
        .and_then(|amount| amount.trim_start_matches('+').parse::<u64>().ok());
    let country_qid = first_claim("P17")["id"].as_str().map(String::from);
    Some(Entity {
        label: text("labels", "en").or_else(|| text("labels", "es")),
        label_es: text("labels", "es"),
        description: text("descriptions", "en"),
        population,
        country_qid,
    })
}

/// Make a `Place` from an entity. The country stays empty.
pub fn place_from_entity(qid: &str, entity: Entity) -> Place {
    Place {
        iri: format!("{WD_ENTITY}{qid}"),
        label: entity.label.unwrap_or_else(|| qid.to_string()),
        label_es: entity.label_es,
        description: entity.description,
        population: entity.population,
        country: None,
    }
}

/// A short error message when we cannot reach Wikidata.
fn connect_error(e: reqwest::Error) -> Error {
    Error::new(format!("Cannot connect to Wikidata. ({})", e.without_url()))
}

/// The message when Wikidata asked us to wait.
fn wait_error(left: Duration) -> Error {
    Error::new(format!(
        "Wikidata received too many requests (HTTP 429). Wait {} s and try again. You can also keep the place as text.",
        left.as_secs().max(1)
    ))
}

/// The time of the last request, and the end of a pause that Wikidata asked for.
#[derive(Default)]
struct Gate {
    last: Option<Instant>,
    paused_until: Option<Instant>,
}

/// The real place service. It calls the Wikidata API.
///
/// It follows the Wikimedia rules for API clients:
/// - The User-Agent header has a contact (`WIKIDATA_CONTACT`).
/// - It sends one request at a time, with a short gap between requests.
/// - It keeps the answers in a cache. It does not ask the same thing twice.
/// - After "429 Too Many Requests", it sends nothing until the pause ends (`Retry-After`).
/// - It accepts compressed (gzip) answers.
pub struct WikidataClient {
    http: reqwest::Client,
    api: String,
    sparql: String,
    user_agent: String,
    cache: Mutex<HashMap<String, Value>>,
    gate: tokio::sync::Mutex<Gate>,
}

impl WikidataClient {
    pub fn new() -> Self {
        Self::with_api(API)
    }

    /// Use another API address. Tests use this to call a fake server.
    pub fn with_api(api: &str) -> Self {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(15))
            .build()
            .expect("the HTTP client must start");
        WikidataClient {
            http,
            api: api.to_string(),
            sparql: SPARQL_ENDPOINT.to_string(),
            user_agent: user_agent(None),
            cache: Mutex::new(HashMap::new()),
            gate: tokio::sync::Mutex::new(Gate::default()),
        }
    }

    /// Use another SPARQL endpoint. Tests use this to call a fake server.
    pub fn with_sparql(mut self, endpoint: &str) -> Self {
        self.sparql = endpoint.to_string();
        self
    }

    /// Put a contact (an email address or a URL) in the User-Agent header.
    pub fn with_contact(mut self, contact: Option<&str>) -> Self {
        self.user_agent = user_agent(contact);
        self
    }

    /// The User-Agent header that the client sends.
    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    fn cached(&self, key: &str) -> Option<Value> {
        self.cache.lock().expect("the cache lock must work").get(key).cloned()
    }

    /// Send a GET request and read the JSON answer. Use the cache first.
    async fn get_json(&self, url: &str, params: &[(&str, &str)], accept: Option<&str>) -> Result<Value> {
        let key = format!("{url}?{}", serde_json::to_string(params).unwrap_or_default());
        if let Some(json) = self.cached(&key) {
            return Ok(json);
        }
        // One request at a time. Other requests wait here.
        let mut gate = self.gate.lock().await;
        // Another request can have got the same answer while we waited.
        if let Some(json) = self.cached(&key) {
            return Ok(json);
        }
        let now = Instant::now();
        if let Some(until) = gate.paused_until.filter(|u| *u > now) {
            return Err(wait_error(until - now));
        }
        if let Some(last) = gate.last {
            let next = last + MIN_GAP;
            if next > now {
                tokio::time::sleep(next - now).await;
            }
        }
        let mut request = self
            .http
            .get(url)
            .header(reqwest::header::USER_AGENT, &self.user_agent)
            .query(params);
        if let Some(accept) = accept {
            request = request.header(reqwest::header::ACCEPT, accept);
        }
        let sent = request.send().await;
        gate.last = Some(Instant::now());
        let response = sent.map_err(connect_error)?;
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let header = response.headers().get(reqwest::header::RETRY_AFTER);
            let pause = retry_after(header.and_then(|v| v.to_str().ok()));
            gate.paused_until = Some(Instant::now() + pause);
            return Err(wait_error(pause));
        }
        if !status.is_success() {
            return Err(Error::new(format!("Wikidata answered HTTP {status}.")));
        }
        let json: Value = response.json().await?;
        let mut cache = self.cache.lock().expect("the cache lock must work");
        if cache.len() >= MAX_CACHED {
            cache.clear();
        }
        cache.insert(key, json.clone());
        Ok(json)
    }

    async fn entity(&self, qid: &str) -> Result<Entity> {
        let params = [
            ("action", "wbgetentities"),
            ("ids", qid),
            ("props", "labels|descriptions|claims"),
            ("languages", "en|es"),
            ("format", "json"),
        ];
        let json = self.get_json(&self.api, &params, None).await?;
        parse_entity(&json, qid).ok_or_else(|| Error::new(format!("Wikidata has no item {qid}")))
    }
}

impl Default for WikidataClient {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl PlaceService for WikidataClient {
    async fn search(&self, text: &str) -> Result<Vec<Candidate>> {
        self.search_in(text, Lang::En).await
    }

    async fn search_in(&self, text: &str, lang: Lang) -> Result<Vec<Candidate>> {
        // The same search with other upper and lower case letters gives the same answer.
        let text = text.trim().to_lowercase();
        let params = [
            ("action", "wbsearchentities"),
            ("search", text.as_str()),
            ("language", lang.code()),
            ("uselang", lang.code()),
            ("type", "item"),
            ("limit", "8"),
            ("format", "json"),
        ];
        let json = self.get_json(&self.api, &params, None).await?;
        Ok(parse_search(&json))
    }

    async fn search_occupation(&self, text: &str, lang: Lang) -> Result<Vec<Candidate>> {
        let text = text.trim().to_lowercase();
        let params = [
            ("action", "wbsearchentities"),
            ("search", text.as_str()),
            ("language", lang.code()),
            ("uselang", lang.code()),
            ("type", "item"),
            ("limit", "20"),
            ("format", "json"),
        ];
        let json = self.get_json(&self.api, &params, None).await?;
        let found = parse_search(&json);
        if found.is_empty() {
            return Ok(found);
        }
        // Keep only the occupations. If Wikidata cannot answer the query, keep all items.
        let qids: Vec<String> = found.iter().map(|c| c.qid.clone()).collect();
        match self.sparql(&occupation_query(&qids)).await {
            Ok(table) => {
                let keep: Vec<String> = table
                    .rows
                    .iter()
                    .filter_map(|r| r.first())
                    .map(|q| q.replace("wd:", ""))
                    .collect();
                Ok(found.into_iter().filter(|c| keep.contains(&c.qid)).take(8).collect())
            }
            Err(_) => Ok(found.into_iter().take(8).collect()),
        }
    }

    async fn search_property(&self, text: &str, lang: Lang) -> Result<Vec<Candidate>> {
        let text = text.trim().to_lowercase();
        let params = [
            ("action", "wbsearchentities"),
            ("search", text.as_str()),
            ("language", lang.code()),
            ("uselang", lang.code()),
            ("type", "property"),
            ("limit", "3"),
            ("format", "json"),
        ];
        let json = self.get_json(&self.api, &params, None).await?;
        Ok(parse_search(&json))
    }

    async fn place(&self, qid: &str) -> Result<Place> {
        if !is_qid(qid) {
            return Err(Error::new(format!("'{qid}' is not a Wikidata identifier")));
        }
        let entity = self.entity(qid).await?;
        let country_qid = entity.country_qid.clone();
        let mut place = place_from_entity(qid, entity);
        if let Some(country_qid) = country_qid.filter(|c| c != qid) {
            // The country is not necessary. We continue if this call fails.
            if let Ok(country) = self.entity(&country_qid).await {
                place.country = Some(Box::new(place_from_entity(&country_qid, country)));
            }
        }
        Ok(place)
    }

    async fn hierarchy(&self, qids: &[String]) -> Result<Hierarchy> {
        if !qids.iter().any(|q| is_qid(q)) {
            return Ok(Hierarchy::default());
        }
        let query = hierarchy_query(qids);
        let params = [("query", query.as_str()), ("format", "json")];
        let json = self
            .get_json(&self.sparql, &params, Some("application/sparql-results+json"))
            .await?;
        Ok(parse_hierarchy(&json))
    }

    async fn sparql(&self, query: &str) -> Result<Table> {
        let params = [("query", query), ("format", "json")];
        let json = self
            .get_json(&self.sparql, &params, Some("application/sparql-results+json"))
            .await?;
        Ok(parse_sparql_table(&json))
    }
}

/// Wikidata item for "occupation". A profession is a subclass of occupation.
pub const OCCUPATION_QID: &str = "Q12737077";

/// A query that keeps the items that are occupations: an instance of an occupation class,
/// or a subclass of occupation (for example "software engineer").
pub fn occupation_query(qids: &[String]) -> String {
    let values: Vec<String> = qids.iter().filter(|q| is_qid(q)).map(|q| format!("wd:{q}")).collect();
    format!(
        "SELECT DISTINCT ?item WHERE {{ VALUES ?item {{ {} }} ?item (wdt:P31|wdt:P279)/wdt:P279* wd:{OCCUPATION_QID} . }}",
        values.join(" ")
    )
}

/// A place service that does not use the network.
/// Use it when there is no Internet connection.
pub struct NoPlaces;

#[async_trait]
impl PlaceService for NoPlaces {
    async fn search(&self, _text: &str) -> Result<Vec<Candidate>> {
        Err(Error::new("Wikidata is off. You can keep the place as text."))
    }
    async fn place(&self, _qid: &str) -> Result<Place> {
        Err(Error::new("Wikidata is off."))
    }
    async fn hierarchy(&self, _qids: &[String]) -> Result<Hierarchy> {
        Err(Error::new("Wikidata is off."))
    }
}

#[cfg(test)]
mod occupation_tests {
    use super::*;

    #[test]
    fn the_occupation_query_lists_the_items() {
        let q = occupation_query(&["Q81096".into(), "bad".into()]);
        assert!(q.contains("VALUES ?item { wd:Q81096 }"), "{q}");
        assert!(q.contains("wd:Q12737077"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn we_check_the_syntax_of_a_wikidata_query() {
        let good = r#"SELECT ?p ?pLabel WHERE { VALUES ?p { wd:Q2807 } ?p wdt:P1082 ?n . SERVICE wikibase:label { bd:serviceParam wikibase:language "en". } }"#;
        assert_eq!(check_query(good), Ok(()));
        assert!(check_query("SELECT ?p WHERE { ?p wdt:P31 }").is_err());
        assert!(is_pid("P1082") && !is_pid("Q1"));
    }

    #[test]
    fn the_search_also_gives_properties() {
        let json =
            serde_json::json!({"search": [{"id": "P1082", "label": "population", "description": "number of people"}]});
        assert_eq!(parse_search(&json)[0].qid, "P1082");
    }
    use serde_json::json;

    #[test]
    fn a_qid_starts_with_q_and_has_digits() {
        assert!(is_qid("Q2807"));
        assert!(!is_qid("Q"));
        assert!(!is_qid("P17"));
        assert!(!is_qid("Q12> . DROP"));
    }

    #[test]
    fn we_get_the_qid_from_a_wikidata_iri() {
        assert_eq!(qid_from_iri("http://www.wikidata.org/entity/Q29"), Some("Q29"));
        assert_eq!(qid_from_iri("http://example.org/kg/place/x"), None);
    }

    #[test]
    fn a_local_place_has_a_safe_iri() {
        let place = Place::local(" San José ");
        assert_eq!(place.label, "San José");
        assert_eq!(place.iri, "http://example.org/kg/place/san-josé");
        assert_eq!(place.qid(), None);
    }

    #[test]
    fn the_display_name_shows_the_country() {
        let mut madrid = Place {
            iri: format!("{WD_ENTITY}Q2807"),
            label: "Madrid".into(),
            ..Default::default()
        };
        assert_eq!(madrid.display_name(), "Madrid");
        madrid.country = Some(Box::new(Place {
            iri: format!("{WD_ENTITY}Q29"),
            label: "Spain".into(),
            ..Default::default()
        }));
        assert_eq!(madrid.display_name(), "Madrid (Spain)");
    }

    #[test]
    fn we_read_search_results() {
        let json = json!({"search": [
            {"id": "Q2807", "label": "Madrid", "description": "capital of Spain"},
            {"id": "Q8717", "label": "Madrid"},
            {"id": "L123", "label": "not an item"}
        ]});
        let found = parse_search(&json);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].qid, "Q2807");
        assert_eq!(found[0].description, "capital of Spain");
        assert_eq!(found[1].description, "");
    }

    #[test]
    fn we_read_an_entity() {
        let json = json!({"entities": {"Q2807": {
            "labels": {"en": {"value": "Madrid"}, "es": {"value": "Madrid"}},
            "descriptions": {"en": {"value": "capital of Spain"}},
            "claims": {
                "P17": [{"mainsnak": {"datavalue": {"value": {"id": "Q29"}}}}],
                "P1082": [{"mainsnak": {"datavalue": {"value": {"amount": "+3223334"}}}}]
            }
        }}});
        let entity = parse_entity(&json, "Q2807").unwrap();
        assert_eq!(entity.label.as_deref(), Some("Madrid"));
        assert_eq!(entity.description.as_deref(), Some("capital of Spain"));
        assert_eq!(entity.population, Some(3223334));
        assert_eq!(entity.country_qid.as_deref(), Some("Q29"));
    }

    #[test]
    fn a_missing_entity_gives_none() {
        let json = json!({"entities": {"Q1": {"id": "Q1", "missing": ""}}});
        assert_eq!(parse_entity(&json, "Q1"), None);
        assert_eq!(parse_entity(&json!({}), "Q1"), None);
    }

    #[test]
    fn the_spanish_label_is_used_when_there_is_no_english_label() {
        let json = json!({"entities": {"Q5": {"labels": {"es": {"value": "Alcalá"}}}}});
        let place = place_from_entity("Q5", parse_entity(&json, "Q5").unwrap());
        assert_eq!(place.label, "Alcalá");
        assert_eq!(place.iri, "http://www.wikidata.org/entity/Q5");
    }

    #[test]
    fn we_read_the_hierarchy_of_a_place() {
        let row = |child: &str, parent: &str, en: &str, es: &str| {
            json!({"child": {"value": format!("{WD_ENTITY}{child}")}, "parent": {"value": format!("{WD_ENTITY}{parent}")},
                   "en": {"value": en}, "es": {"value": es}})
        };
        // Seville (Q8717) -> Province of Seville (Q95088) -> Andalusia (Q5783) -> Spain (Q29) -> Europe (Q46).
        // Seville also has a direct link to Spain (P17).
        let json = json!({"results": {"bindings": [
            row("Q5783", "Q29", "Spain", "España"),
            row("Q8717", "Q29", "Spain", "España"),
            row("Q95088", "Q5783", "Andalusia", "Andalucía"),
            row("Q8717", "Q95088", "Province of Seville", "provincia de Sevilla"),
            row("Q29", "Q46", "Europe", "Europa"),
        ]}});
        let h = parse_hierarchy(&json);
        assert_eq!(h.links.len(), 5);
        assert_eq!(h.places["Q5783"].label, "Andalusia");
        assert_eq!(h.places["Q5783"].label_es.as_deref(), Some("Andalucía"));
        assert_eq!(h.ancestors("Q8717"), ["Q95088", "Q5783", "Q29", "Q46"]);
        assert_eq!(h.ancestors("Q46"), Vec::<String>::new());
    }

    #[test]
    fn a_cycle_does_not_stop_the_order() {
        let order = ancestors_in_order("a", |n| match n {
            "a" => vec!["b".into()],
            "b" => vec!["c".into()],
            "c" => vec!["b".into()],
            _ => vec![],
        });
        assert_eq!(order.len(), 2);
    }

    #[test]
    fn the_hierarchy_query_has_only_safe_identifiers() {
        let q = hierarchy_query(&["Q1".to_string(), "Q2 } DROP".to_string()]);
        assert!(q.contains("VALUES ?place { wd:Q1 }"));
        assert!(!q.contains("DROP"));
    }

    #[test]
    fn the_user_agent_has_the_contact() {
        assert_eq!(
            user_agent(Some(" teacher@school.example ")),
            "kgrag-demo/0.2 (teacher@school.example; teaching demo) reqwest/0.13"
        );
        assert!(user_agent(None).contains("no contact set"));
        assert!(user_agent(Some("")).contains("no contact set"));
        // A line break cannot break the header.
        assert!(!user_agent(Some("a\r\nX-Bad: 1")).contains('\n'));
    }

    #[test]
    fn we_read_the_retry_after_header() {
        assert_eq!(retry_after(Some("5")), Duration::from_secs(5));
        assert_eq!(retry_after(Some("0")), Duration::from_secs(1));
        assert_eq!(retry_after(None), DEFAULT_PAUSE);
        assert_eq!(retry_after(Some("Wed, 21 Oct 2026 07:28:00 GMT")), DEFAULT_PAUSE);
    }

    #[test]
    fn we_read_any_sparql_result_as_a_table() {
        let json = serde_json::json!({
            "head": {"vars": ["place", "name"]},
            "results": {"bindings": [
                {"place": {"type": "uri", "value": "http://www.wikidata.org/entity/Q2807"},
                 "name": {"type": "literal", "value": "Madrid", "xml:lang": "es"}},
                {"place": {"type": "uri", "value": "http://www.wikidata.org/entity/Q8717"}}
            ]}
        });
        let table = parse_sparql_table(&json);
        assert_eq!(table.columns, vec!["place", "name"]);
        assert_eq!(table.rows[0], vec!["wd:Q2807", "Madrid"]);
        assert_eq!(table.rows[1], vec!["wd:Q8717", ""]);
        let ask = parse_sparql_table(&serde_json::json!({"head": {}, "boolean": true}));
        assert_eq!(ask.rows, vec![vec!["true".to_string()]]);
    }
}
