//! The regions of the birth places, from Wikidata.
//!
//! The graph keeps them as `kg:locatedIn` links. Thus a question like
//! "Who was born in Andalucía?" works. The module `qa::grounding` checks the facts of the answers.

use crate::error::Result;
use crate::graph::FamilyGraph;
use crate::sparql_log::{LoggedQuery, Target};
use crate::wikidata::{Hierarchy, PlaceService, hierarchy_query};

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
    let hierarchy = logged_hierarchy(graph, places, qids, "Regions of the birth places").await?;
    graph.add_hierarchy(&hierarchy)
}

/// Ask Wikidata for the regions of some places, and put the query in the log of the graph.
async fn logged_hierarchy(
    graph: &FamilyGraph,
    places: &dyn PlaceService,
    qids: &[String],
    source: &'static str,
) -> Result<Hierarchy> {
    let started = std::time::Instant::now();
    let result = places.hierarchy(qids).await;
    graph.query_log().record(LoggedQuery {
        source,
        target: Target::Wikidata,
        query: hierarchy_query(qids),
        ms: started.elapsed().as_millis() as u64,
        outcome: result.as_ref().map(|h| h.places.len()).map_err(|e| e.0.clone()),
    });
    result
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
    use crate::fakes::{FakeWikidata, lima, madrid, seville};
    use crate::relation::{Gender, Kind, Relation, Side};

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
}
