//! Fake services for tests.
//! They do not use the network. Thus the tests are fast and stable.

use crate::error::{Error, Result};
use crate::i18n::Lang;
use crate::llm::{Llm, Message, Reply};
use crate::wikidata::{Candidate, Hierarchy, Place, PlaceService, WD_ENTITY};
use async_trait::async_trait;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

/// A fake LLM. It gives the replies in order and keeps the messages it got.
pub struct FakeLlm {
    replies: Mutex<VecDeque<String>>,
    seen: Mutex<Vec<Vec<Message>>>,
    name: String,
}

impl FakeLlm {
    pub fn new(replies: &[&str]) -> Arc<Self> {
        Self::named("fake", replies)
    }

    /// A fake LLM with another name. Tests with two LLMs use it.
    pub fn named(name: &str, replies: &[&str]) -> Arc<Self> {
        Arc::new(FakeLlm {
            replies: Mutex::new(replies.iter().map(|r| r.to_string()).collect()),
            seen: Mutex::new(Vec::new()),
            name: name.to_string(),
        })
    }

    /// All the calls, with the messages of each call.
    pub fn calls(&self) -> Vec<Vec<Message>> {
        self.seen.lock().unwrap().clone()
    }
}

#[async_trait]
impl Llm for FakeLlm {
    async fn chat(&self, messages: &[Message]) -> Result<Reply> {
        self.seen.lock().unwrap().push(messages.to_vec());
        self.replies
            .lock()
            .unwrap()
            .pop_front()
            .map(Reply::text)
            .ok_or_else(|| Error::new("The fake LLM has no more replies."))
    }

    fn name(&self) -> String {
        self.name.clone()
    }
}

/// Spain, as Wikidata gives it.
pub fn spain() -> Place {
    Place {
        iri: format!("{WD_ENTITY}Q29"),
        label: "Spain".into(),
        label_es: Some("España".into()),
        ..Default::default()
    }
}

/// Madrid, as Wikidata gives it.
pub fn madrid() -> Place {
    Place {
        iri: format!("{WD_ENTITY}Q2807"),
        label: "Madrid".into(),
        label_es: Some("Madrid".into()),
        description: Some("capital of Spain".into()),
        population: Some(3_000_000),
        country: Some(Box::new(spain())),
    }
}

/// A place with only a name.
fn named(qid: &str, en: &str, es: &str) -> Place {
    Place {
        iri: format!("{WD_ENTITY}{qid}"),
        label: en.into(),
        label_es: Some(es.into()),
        ..Default::default()
    }
}

/// Seville, as Wikidata gives it.
pub fn seville() -> Place {
    Place {
        country: Some(Box::new(spain())),
        ..named("Q8717", "Seville", "Sevilla")
    }
}

/// Lima, as Wikidata gives it.
pub fn lima() -> Place {
    Place {
        country: Some(Box::new(named("Q419", "Peru", "Perú"))),
        ..named("Q2868", "Lima", "Lima")
    }
}

/// The hierarchy that the fake Wikidata knows:
/// - Madrid -> Community of Madrid -> Spain -> Europe
/// - Seville -> Andalusia -> Spain -> Europe
/// - Lima -> Peru -> South America
pub fn fake_hierarchy() -> Hierarchy {
    let mut h = Hierarchy::default();
    for (qid, en, es) in [
        ("Q5756", "Community of Madrid", "Comunidad de Madrid"),
        ("Q5783", "Andalusia", "Andalucía"),
        ("Q29", "Spain", "España"),
        ("Q46", "Europe", "Europa"),
        ("Q419", "Peru", "Perú"),
        ("Q18", "South America", "América del Sur"),
    ] {
        h.places.insert(qid.into(), named(qid, en, es));
    }
    for (child, parent) in [
        ("Q2807", "Q5756"),
        ("Q5756", "Q29"),
        ("Q8717", "Q5783"),
        ("Q5783", "Q29"),
        ("Q29", "Q46"),
        ("Q2868", "Q419"),
        ("Q419", "Q18"),
    ] {
        h.link(child, parent);
    }
    h
}

/// Some facts of the fake Wikidata: subject, property, value, label of the value.
pub const FAKE_FACTS: [(&str, &str, &str, &str); 6] = [
    ("Q8717", "P17", "wd:Q29", "Spain"),
    ("Q2807", "P17", "wd:Q29", "Spain"),
    ("Q2868", "P17", "wd:Q419", "Peru"),
    ("Q2807", "P1082", "3400000", "3400000"),
    ("Q8717", "P1082", "690000", "690000"),
    ("Q2868", "P1082", "9700000", "9700000"),
];

/// A fake Wikidata that knows Madrid, Seville, Lima and their regions.
/// It counts the calls to `place`.
/// The occupation "engineer" (wd:Q81096).
pub fn engineer() -> Place {
    Place {
        iri: format!("{WD_ENTITY}Q81096"),
        label: "engineer".into(),
        label_es: Some("ingeniero".into()),
        description: Some("professional who practices engineering".into()),
        ..Place::default()
    }
}

/// The occupation "teacher" (wd:Q37226).
pub fn teacher() -> Place {
    Place {
        iri: format!("{WD_ENTITY}Q37226"),
        label: "teacher".into(),
        label_es: Some("docente".into()),
        description: Some("person who helps others to acquire knowledge".into()),
        ..Place::default()
    }
}

/// A fake institution. The identifier is not a real one.
pub fn university() -> Place {
    Place {
        iri: format!("{WD_ENTITY}Q99999"),
        label: "Demo University".into(),
        label_es: Some("Universidad de Demostración".into()),
        ..Place::default()
    }
}

#[derive(Default)]
pub struct FakeWikidata {
    pub place_calls: AtomicUsize,
    pub hierarchy_calls: AtomicUsize,
}

#[async_trait]
impl PlaceService for FakeWikidata {
    async fn search(&self, text: &str) -> Result<Vec<Candidate>> {
        if text.to_lowercase().contains("madrid") {
            return Ok(vec![Candidate {
                qid: "Q2807".into(),
                label: "Madrid".into(),
                description: "capital of Spain".into(),
            }]);
        }
        // The other places: only the exact name, in English or in Spanish.
        let wanted = crate::graph::normalize(text);
        let mut known: Vec<Place> = vec![seville(), lima()];
        known.extend(fake_hierarchy().places.into_values());
        Ok(known
            .into_iter()
            .filter(|p| p.names().iter().any(|n| crate::graph::normalize(n) == wanted))
            .map(|p| Candidate {
                qid: p.qid().unwrap_or_default().to_string(),
                label: p.label.clone(),
                description: String::new(),
            })
            .collect())
    }

    async fn search_occupation(&self, text: &str, _lang: Lang) -> Result<Vec<Candidate>> {
        let text = crate::graph::normalize(text);
        Ok([engineer(), teacher()]
            .into_iter()
            .filter(|o| o.names().iter().any(|n| crate::graph::normalize(n).starts_with(&text)))
            .map(|o| Candidate {
                qid: o.qid().unwrap_or_default().to_string(),
                label: o.label.clone(),
                description: o.description.clone().unwrap_or_default(),
            })
            .collect())
    }

    async fn search_item(&self, text: &str, lang: Lang) -> Result<Vec<Candidate>> {
        if crate::graph::normalize(text).contains("univers") {
            return Ok(vec![Candidate {
                qid: "Q99999".into(),
                label: university().label,
                description: "a fake university".into(),
            }]);
        }
        self.search_in(text, lang).await
    }

    async fn search_property(&self, text: &str, _lang: Lang) -> Result<Vec<Candidate>> {
        let found = match crate::graph::normalize(text).as_str() {
            "country" | "pais" => Some(("P17", "country")),
            "capital" => Some(("P36", "capital")),
            "population" | "poblacion" | "people" | "inhabitants" => Some(("P1082", "population")),
            _ => None,
        };
        Ok(found
            .map(|(pid, label)| Candidate {
                qid: pid.into(),
                label: label.into(),
                description: String::new(),
            })
            .into_iter()
            .collect())
    }

    async fn place(&self, qid: &str) -> Result<Place> {
        self.place_calls.fetch_add(1, Ordering::SeqCst);
        match qid {
            "Q2807" => Ok(madrid()),
            "Q8717" => Ok(seville()),
            "Q2868" => Ok(lima()),
            "Q29" => Ok(spain()),
            "Q81096" => Ok(engineer()),
            "Q37226" => Ok(teacher()),
            "Q99999" => Ok(university()),
            _ => Err(Error::new(format!("The fake Wikidata does not know {qid}."))),
        }
    }

    async fn sparql(&self, query: &str) -> Result<crate::graph::Table> {
        // The query of the graph-first method: which places are in a region.
        if let Some(rest) = query.split("(wdt:P131|wdt:P17|wdt:P30|wdt:P361)* wd:").nth(1) {
            let region: String = rest.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            let values = query.split("VALUES ?place {").nth(1).and_then(|v| v.split('}').next());
            let all = fake_hierarchy();
            let rows = values
                .unwrap_or_default()
                .split_whitespace()
                .filter_map(|v| v.strip_prefix("wd:"))
                .filter(|q| *q == region || all.ancestors(q).contains(&region))
                .map(|q| vec![format!("wd:{q}")])
                .collect();
            return Ok(crate::graph::Table {
                columns: vec!["place".into()],
                rows,
            });
        }
        // A value query of the grounding phase: `wd:S wdt:P ?value`.
        if let Some(rest) = query.split("WHERE { wd:").nth(1)
            && query.contains("?value")
        {
            let mut words = rest.split_whitespace();
            let subject = words.next().unwrap_or_default();
            let property = words.next().unwrap_or_default().trim_start_matches("wdt:");
            let rows = FAKE_FACTS
                .iter()
                .filter(|(s, p, _, _)| *s == subject && *p == property)
                .map(|(_, _, value, label)| vec![value.to_string(), label.to_string()])
                .collect();
            return Ok(crate::graph::Table {
                columns: vec!["value".into(), "valueLabel".into()],
                rows,
            });
        }
        // The population (P1082) of the places in `VALUES ?place { ... }`.
        if query.contains("wdt:P1082") {
            let values = query.split("VALUES ?place {").nth(1).and_then(|v| v.split('}').next());
            let rows = values
                .unwrap_or_default()
                .split_whitespace()
                .filter_map(|v| v.strip_prefix("wd:"))
                .filter_map(|q| {
                    FAKE_FACTS
                        .iter()
                        .find(|(s, p, _, _)| *s == q && *p == "P1082")
                        .map(|(_, _, n, _)| vec![format!("wd:{q}"), n.to_string()])
                })
                .collect();
            return Ok(crate::graph::Table {
                columns: vec!["place".into(), "population".into()],
                rows,
            });
        }
        // The capital (P36): Lima for Peru, Madrid for Spain.
        if query.contains("wdt:P36") {
            let capital = if query.contains("wd:Q419 ") {
                Some("wd:Q2868")
            } else if query.contains("wd:Q29 ") {
                Some("wd:Q2807")
            } else {
                None
            };
            return Ok(crate::graph::Table {
                columns: vec!["capital".into()],
                rows: capital.map(|c| vec![vec![c.to_string()]]).unwrap_or_default(),
            });
        }
        if query.contains("wd:Q2807") {
            Ok(crate::graph::Table {
                columns: vec!["name".into()],
                rows: vec![vec!["Madrid".into()]],
            })
        } else {
            Err(Error::new("The fake Wikidata knows only queries about wd:Q2807."))
        }
    }

    async fn hierarchy(&self, qids: &[String]) -> Result<Hierarchy> {
        self.hierarchy_calls.fetch_add(1, Ordering::SeqCst);
        let all = fake_hierarchy();
        let mut h = Hierarchy::default();
        for qid in qids {
            let mut todo = vec![qid.clone()];
            while let Some(node) = todo.pop() {
                for (c, p) in all.links.iter().filter(|(c, _)| *c == node) {
                    h.link(c, p);
                    h.places.insert(p.clone(), all.places[p].clone());
                    todo.push(p.clone());
                }
            }
        }
        Ok(h)
    }
}
