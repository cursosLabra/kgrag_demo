//! Places and the link to Wikidata.
//!
//! We use the public Wikidata API to find places.
//! We keep the Wikidata IRI of each place in our graph.
//! Later the chat can get more facts about the place from Wikidata.

use crate::error::{Error, Result};
use async_trait::async_trait;
use serde_json::Value;

/// The start of all Wikidata entity IRIs.
pub const WD_ENTITY: &str = "http://www.wikidata.org/entity/";
/// The start of the IRIs for places that are not in Wikidata.
pub const LOCAL_PLACE: &str = "http://example.org/kg/place/";

const API: &str = "https://www.wikidata.org/w/api.php";
const USER_AGENT: &str = "kgrag-demo/0.1 (teaching demo; Rust)";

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

    /// A name for people to read, for example "Madrid (Spain)".
    pub fn display_name(&self) -> String {
        match &self.country {
            Some(country) if country.iri != self.iri => {
                format!("{} ({})", self.label, country.label)
            }
            _ => self.label.clone(),
        }
    }
}

/// One result of a place search.
#[derive(Debug, Clone, PartialEq)]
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
    /// Get all the data about one place, with its country.
    async fn place(&self, qid: &str) -> Result<Place>;
}

/// Return `true` if the text is a Wikidata item identifier like `Q42`.
pub fn is_qid(text: &str) -> bool {
    text.len() > 1 && text.starts_with('Q') && text[1..].chars().all(|c| c.is_ascii_digit())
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
            if !is_qid(qid) {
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

/// The real place service. It calls the Wikidata API.
pub struct WikidataClient {
    http: reqwest::Client,
    api: String,
}

impl WikidataClient {
    pub fn new() -> Self {
        Self::with_api(API)
    }

    /// Use another API address. Tests use this to call a fake server.
    pub fn with_api(api: &str) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .expect("the HTTP client must start");
        WikidataClient {
            http,
            api: api.to_string(),
        }
    }

    async fn entity(&self, qid: &str) -> Result<Entity> {
        let json: Value = self
            .http
            .get(&self.api)
            .query(&[
                ("action", "wbgetentities"),
                ("ids", qid),
                ("props", "labels|descriptions|claims"),
                ("languages", "en|es"),
                ("format", "json"),
            ])
            .send()
            .await
            .map_err(connect_error)?
            .error_for_status()?
            .json()
            .await?;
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
        let json: Value = self
            .http
            .get(&self.api)
            .query(&[
                ("action", "wbsearchentities"),
                ("search", text),
                ("language", "en"),
                ("uselang", "en"),
                ("type", "item"),
                ("limit", "8"),
                ("format", "json"),
            ])
            .send()
            .await
            .map_err(connect_error)?
            .error_for_status()?
            .json()
            .await?;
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
}

#[cfg(test)]
mod tests {
    use super::*;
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
}
