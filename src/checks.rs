//! Regions from Wikidata, and the check of the facts in an answer.
//!
//! The "verified" chat method works like this:
//!
//! 1. The LLM writes an answer. After the answer, it writes a list of claims:
//!    - `BORN | <first name> | <place>`: a person was born in a place.
//!    - `IN | <place> | <larger place>`: a place is in a larger place.
//! 2. The code checks each claim. It does not use the LLM for this.
//!    It asks Wikidata now for the regions of the places.
//! 3. If a claim is wrong, the LLM writes the answer again, without the wrong facts.

use crate::error::Result;
use crate::graph::{FamilyGraph, normalize};
use crate::wikidata::{Hierarchy, Place, PlaceService};

/// Get the regions of the birth places that have none yet, and store them in the graph.
/// Return the number of places that we asked Wikidata about.
pub async fn add_missing_regions(graph: &FamilyGraph, places: &dyn PlaceService) -> Result<usize> {
    let missing = graph.birth_places_without_hierarchy();
    if missing.is_empty() {
        return Ok(0);
    }
    add_regions(graph, places, &missing).await?;
    Ok(missing.len())
}

/// Get the regions of these places (Wikidata identifiers) and store them in the graph.
pub async fn add_regions(graph: &FamilyGraph, places: &dyn PlaceService, qids: &[String]) -> Result<()> {
    let hierarchy = places.hierarchy(qids).await?;
    graph.add_hierarchy(&hierarchy)
}

/// A fact that we can check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Claim {
    /// A person was born in a place (a city, a region, a country or a continent).
    Born { person: String, place: String },
    /// A place is in a larger place.
    In { place: String, region: String },
}

impl Claim {
    /// The claim as a short text.
    pub fn text(&self) -> String {
        match self {
            Claim::Born { person, place } => format!("{person} was born in {place}"),
            Claim::In { place, region } => format!("{place} is in {region}"),
        }
    }
}

/// The result of a check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The graph and Wikidata confirm the claim.
    Verified,
    /// The graph and Wikidata show that the claim is false.
    Wrong,
    /// We cannot check the claim.
    Unknown,
}

impl Verdict {
    pub fn label(self) -> &'static str {
        match self {
            Verdict::Verified => "VERIFIED",
            Verdict::Wrong => "WRONG",
            Verdict::Unknown => "CANNOT CHECK",
        }
    }
}

/// A claim, the result of its check, and the reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub claim: Claim,
    pub verdict: Verdict,
    pub evidence: String,
}

/// Split the text of the LLM into the answer and the claims.
/// The claims start after a line with the word `CLAIMS`.
pub fn split_claims(text: &str) -> (String, Vec<Claim>) {
    let mut answer = Vec::new();
    let mut claims = Vec::new();
    let mut in_claims = false;
    for line in text.lines() {
        let clean = line.trim().trim_start_matches(['-', '*', ' ']).trim();
        if clean.trim_matches(['*', '#', ':', ' ']).eq_ignore_ascii_case("claims") {
            in_claims = true;
            continue;
        }
        if !in_claims {
            answer.push(line);
            continue;
        }
        let parts: Vec<&str> = clean.split('|').map(|p| p.trim().trim_matches('"')).collect();
        if parts.len() != 3 || parts[1].is_empty() || parts[2].is_empty() {
            continue;
        }
        let claim = match parts[0].to_uppercase().as_str() {
            "BORN" => Claim::Born {
                person: parts[1].to_string(),
                place: parts[2].to_string(),
            },
            "IN" => Claim::In {
                place: parts[1].to_string(),
                region: parts[2].to_string(),
            },
            _ => continue,
        };
        if !claims.contains(&claim) {
            claims.push(claim);
        }
    }
    (answer.join("\n").trim().to_string(), claims)
}

/// The names of a place and of all the larger places that contain it.
struct Chain {
    place: Place,
    ancestors: Vec<Place>,
    /// Where the ancestors come from: "Wikidata" or "the stored copy of Wikidata".
    source: &'static str,
}

impl Chain {
    fn contains(&self, name: &str) -> bool {
        let wanted = normalize(name);
        std::iter::once(&self.place)
            .chain(self.ancestors.iter())
            .any(|p| p.names().iter().any(|n| normalize(n) == wanted))
    }

    fn describe(&self) -> String {
        if self.ancestors.is_empty() {
            return format!("{} has no larger places in {}", self.place.label, self.source);
        }
        let names: Vec<&str> = self.ancestors.iter().map(|p| p.label.as_str()).collect();
        format!("{} is in: {} ({})", self.place.label, names.join(", "), self.source)
    }
}

/// Ask Wikidata now for the regions of a place.
/// If Wikidata does not answer, use the copy in the graph.
async fn chain(graph: &FamilyGraph, places: &dyn PlaceService, place: &Place) -> Chain {
    if let Some(qid) = place.qid()
        && let Ok(h) = places.hierarchy(&[qid.to_string()]).await
    {
        let ancestors = h
            .ancestors(qid)
            .iter()
            .filter_map(|q| h.places.get(q).cloned())
            .collect();
        return Chain {
            place: place.clone(),
            ancestors,
            source: "Wikidata",
        };
    }
    Chain {
        place: place.clone(),
        ancestors: graph.place_ancestors(&place.iri),
        source: "the stored copy of Wikidata",
    }
}

/// Check one claim.
pub async fn check(graph: &FamilyGraph, places: &dyn PlaceService, claim: &Claim) -> Check {
    let (verdict, evidence) = match claim {
        Claim::Born { person, place } => check_born(graph, places, person, place).await,
        Claim::In { place, region } => check_in(graph, places, place, region).await,
    };
    Check {
        claim: claim.clone(),
        verdict,
        evidence,
    }
}

async fn check_born(graph: &FamilyGraph, places: &dyn PlaceService, person: &str, place: &str) -> (Verdict, String) {
    let persons = graph.persons_named(person);
    if persons.is_empty() {
        return (
            Verdict::Unknown,
            format!("The graph has no person with the name {person}."),
        );
    }
    let mut reasons = Vec::new();
    for p in &persons {
        let Some(birth_place) = &p.birth_place else {
            reasons.push(format!("The graph has no birth place for {}.", p.display_name()));
            continue;
        };
        let chain = chain(graph, places, birth_place).await;
        if chain.contains(place) {
            return (
                Verdict::Verified,
                format!(
                    "{} was born in {}. {}.",
                    p.display_name(),
                    birth_place.label,
                    chain.describe()
                ),
            );
        }
        reasons.push(format!(
            "{} was born in {}. {}. It is not in {place}.",
            p.display_name(),
            birth_place.label,
            chain.describe()
        ));
    }
    let known = persons.iter().any(|p| p.birth_place.is_some());
    let verdict = if known { Verdict::Wrong } else { Verdict::Unknown };
    (verdict, reasons.join(" "))
}

async fn check_in(graph: &FamilyGraph, places: &dyn PlaceService, place: &str, region: &str) -> (Verdict, String) {
    let found = graph.places_named(place);
    let Some(first) = found.first() else {
        return (
            Verdict::Unknown,
            format!("The graph has no place with the name {place}."),
        );
    };
    for p in &found {
        let chain = chain(graph, places, p).await;
        if chain.contains(region) {
            return (Verdict::Verified, format!("{}.", chain.describe()));
        }
    }
    let chain = chain(graph, places, first).await;
    if chain.ancestors.is_empty() {
        return (Verdict::Unknown, format!("{}.", chain.describe()));
    }
    (Verdict::Wrong, format!("{}. It is not in {region}.", chain.describe()))
}

/// Check all the claims. Wikidata gets one question for each place.
pub async fn check_all(graph: &FamilyGraph, places: &dyn PlaceService, claims: &[Claim]) -> Vec<Check> {
    futures::future::join_all(claims.iter().map(|c| check(graph, places, c))).await
}

/// The checks as text for the LLM.
pub fn report(checks: &[Check]) -> String {
    checks
        .iter()
        .map(|c| format!("- {}: {}. {}", c.verdict.label(), c.claim.text(), c.evidence))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Keep only the hierarchy part of a `Hierarchy`. This is for tests and tools.
pub fn hierarchy_names(h: &Hierarchy, qid: &str) -> Vec<String> {
    h.ancestors(qid)
        .iter()
        .filter_map(|q| h.places.get(q).map(|p| p.label.clone()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{FakeWikidata, fake_hierarchy, lima, madrid, seville};
    use crate::relation::{Gender, Kind, Relation, Side};
    use crate::wikidata::NoPlaces;

    /// Ana: born in Madrid. Her grandfather Paco: born in Seville. Luis: born in Lima.
    fn graph() -> FamilyGraph {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let paco = g
            .add_relative(
                &ana,
                Relation::new(Kind::Grandparent(Side::Father), Gender::Male),
                Some("Paco"),
            )
            .unwrap();
        g.set_birth_place(&paco, &seville()).unwrap();
        let luis = g.add_student("Luis").unwrap();
        g.set_birth_place(&luis, &lima()).unwrap();
        g
    }

    #[test]
    fn we_split_the_answer_and_the_claims() {
        let text = "Paco was born in Seville.\nLuis too.\n\n**CLAIMS:**\n- BORN | Paco | Seville\nBORN | Luis | Andalucía\nIN | Seville | Andalusia\nbad line\nBORN | Paco | Seville";
        let (answer, claims) = split_claims(text);
        assert_eq!(answer, "Paco was born in Seville.\nLuis too.");
        assert_eq!(
            claims,
            [
                Claim::Born {
                    person: "Paco".into(),
                    place: "Seville".into()
                },
                Claim::Born {
                    person: "Luis".into(),
                    place: "Andalucía".into()
                },
                Claim::In {
                    place: "Seville".into(),
                    region: "Andalusia".into()
                },
            ]
        );
    }

    #[test]
    fn a_text_with_no_claims_is_all_answer() {
        assert_eq!(split_claims("Hello."), ("Hello.".to_string(), vec![]));
    }

    async fn verdict(claim: Claim) -> (Verdict, String) {
        let c = check(&graph(), &FakeWikidata::default(), &claim).await;
        (c.verdict, c.evidence)
    }

    fn born(person: &str, place: &str) -> Claim {
        Claim::Born {
            person: person.into(),
            place: place.into(),
        }
    }

    #[tokio::test]
    async fn a_birth_in_a_region_is_checked_with_wikidata() {
        let (v, evidence) = verdict(born("paco", "Andalucía")).await;
        assert_eq!(v, Verdict::Verified);
        assert!(
            evidence.contains("Seville is in: Andalusia, Spain, Europe (Wikidata)"),
            "{evidence}"
        );
    }

    #[tokio::test]
    async fn a_birth_in_another_region_is_wrong() {
        let (v, evidence) = verdict(born("Luis", "Andalusia")).await;
        assert_eq!(v, Verdict::Wrong);
        assert!(evidence.contains("Luis was born in Lima"), "{evidence}");
        assert!(evidence.contains("It is not in Andalusia"), "{evidence}");
    }

    #[tokio::test]
    async fn the_city_itself_and_the_continent_are_correct() {
        assert_eq!(verdict(born("Ana", "Madrid")).await.0, Verdict::Verified);
        assert_eq!(verdict(born("Ana", "Europa")).await.0, Verdict::Verified);
        assert_eq!(verdict(born("Luis", "América del Sur")).await.0, Verdict::Verified);
    }

    #[tokio::test]
    async fn an_unknown_person_cannot_be_checked() {
        assert_eq!(verdict(born("Zoe", "Spain")).await.0, Verdict::Unknown);
    }

    #[tokio::test]
    async fn a_place_in_a_region_is_checked() {
        let claim = |place: &str, region: &str| Claim::In {
            place: place.into(),
            region: region.into(),
        };
        assert_eq!(verdict(claim("Sevilla", "Andalusia")).await.0, Verdict::Verified);
        assert_eq!(verdict(claim("Madrid", "Andalusia")).await.0, Verdict::Wrong);
        assert_eq!(verdict(claim("Atlantis", "Andalusia")).await.0, Verdict::Unknown);
    }

    #[tokio::test]
    async fn with_no_wikidata_we_use_the_stored_regions() {
        let g = graph();
        g.add_hierarchy(&fake_hierarchy()).unwrap();
        let c = check(&g, &NoPlaces, &born("Paco", "Andalusia")).await;
        assert_eq!(c.verdict, Verdict::Verified);
        assert!(c.evidence.contains("stored copy"), "{}", c.evidence);
    }

    #[tokio::test]
    async fn we_add_the_missing_regions_to_the_graph() {
        let g = graph();
        let wikidata = FakeWikidata::default();
        assert_eq!(add_missing_regions(&g, &wikidata).await.unwrap(), 3);
        assert_eq!(add_missing_regions(&g, &wikidata).await.unwrap(), 0);
        assert!(
            g.facts_text()
                .unwrap()
                .contains("Seville (Sevilla) [wd:Q8717] is in: Andalusia (Andalucía)")
        );
    }

    #[test]
    fn the_report_has_one_line_for_each_check() {
        let checks = vec![Check {
            claim: born("Luis", "Andalusia"),
            verdict: Verdict::Wrong,
            evidence: "Luis was born in Lima.".into(),
        }];
        assert_eq!(
            report(&checks),
            "- WRONG: Luis was born in Andalusia. Luis was born in Lima."
        );
        assert_eq!(
            hierarchy_names(&fake_hierarchy(), "Q8717"),
            ["Andalusia", "Spain", "Europe"]
        );
    }
}
