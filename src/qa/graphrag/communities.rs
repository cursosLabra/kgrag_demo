//! The communities of the graph.
//!
//! 1. The code makes an entity graph from the Knowledge Graph. The nodes are the persons,
//!    their birth places and the courses. The edges are the family links (strong),
//!    the inferred family links (grandparents, uncles and aunts, cousins), and the links
//!    to the birth places and to the courses (weak).
//! 2. The Louvain algorithm puts the nodes in communities. A node goes to the community
//!    of its neighbours if this makes the modularity larger: more edges inside the communities
//!    and fewer edges between them. Then each community becomes one node and the algorithm
//!    runs again. Each run gives a level: the first level has the smallest communities.
//!
//! The algorithm is deterministic: the same graph always gives the same communities.

use crate::error::Result;
use crate::graph::{COURSE, FamilyGraph, PERSON, shorten};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The weight of a family link (`kg:hasParent`, `kg:hasSibling`).
pub const FAMILY_WEIGHT: f64 = 1.0;
/// The weight of an inferred family link (`kg:hasGrandparent`, `kg:hasUncleOrAunt`, `kg:hasCousin`).
/// These links make a family a dense group. Without them, a family is a long chain
/// (grandmother, mother, child, father), and the algorithm can cut the chain.
pub const INFERRED_FAMILY_WEIGHT: f64 = 0.5;
/// The weight of a link to a birth place, to a course, or from a course to its teacher.
pub const WEAK_WEIGHT: f64 = 0.3;

/// The type of a node of the entity graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntityKind {
    Person,
    Place,
    Course,
}

/// One node of the entity graph.
#[derive(Debug, Clone, PartialEq)]
pub struct Entity {
    /// The short IRI, for example `person:p3`, `wd:Q2807` or `course:c1`.
    pub iri: String,
    /// The name for people, for example "Ana" or "Madrid".
    pub label: String,
    pub kind: EntityKind,
}

/// The entity graph: the nodes and the weighted edges between them.
#[derive(Debug, Clone, Default)]
pub struct EntityGraph {
    pub nodes: Vec<Entity>,
    pub edges: Vec<(usize, usize, f64)>,
}

/// A community: the indices of its nodes in the entity graph.
#[derive(Debug, Clone, PartialEq)]
pub struct Community {
    pub members: Vec<usize>,
}

/// Make the entity graph from the Knowledge Graph.
pub fn entity_graph(graph: &FamilyGraph) -> Result<EntityGraph> {
    let mut nodes: Vec<Entity> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    let mut add = |nodes: &mut Vec<Entity>, iri: String, label: String, kind: EntityKind| -> usize {
        *index.entry(iri.clone()).or_insert_with(|| {
            nodes.push(Entity { iri, label, kind });
            nodes.len() - 1
        })
    };
    for person in graph.people() {
        let iri = shorten(&format!("{PERSON}{}", person.id));
        add(&mut nodes, iri, person.display_name(), EntityKind::Person);
        if let Some(place) = &person.birth_place {
            add(&mut nodes, shorten(&place.iri), place.label.clone(), EntityKind::Place);
        }
    }
    for course in graph.courses() {
        let iri = shorten(&format!("{COURSE}{}", course.id));
        add(&mut nodes, iri, course.name.clone(), EntityKind::Course);
    }

    let table = graph.query(
        "SELECT ?s ?p ?o WHERE { VALUES ?p { kg:hasParent kg:hasSibling kg:hasGrandparent kg:hasUncleOrAunt kg:hasCousin kg:bornIn kg:enrolledIn kg:teacher } ?s ?p ?o }",
    )?;
    let position = |iri: &str| nodes.iter().position(|n| n.iri == iri);
    let mut weights: BTreeMap<(usize, usize), f64> = BTreeMap::new();
    for row in &table.rows {
        let [s, p, o] = [&row[0], &row[1], &row[2]];
        let (Some(a), Some(b)) = (position(s), position(o)) else {
            continue;
        };
        if a == b {
            continue;
        }
        let weight = match p.as_str() {
            "kg:hasParent" | "kg:hasSibling" => FAMILY_WEIGHT,
            "kg:hasGrandparent" | "kg:hasUncleOrAunt" | "kg:hasCousin" => INFERRED_FAMILY_WEIGHT,
            _ => WEAK_WEIGHT,
        };
        // An edge has no direction. A link in both directions (siblings) counts one time.
        let key = (a.min(b), a.max(b));
        let w = weights.entry(key).or_insert(0.0);
        *w = w.max(weight);
    }
    let edges = weights.into_iter().map(|((a, b), w)| (a, b, w)).collect();
    Ok(EntityGraph { nodes, edges })
}

/// The communities of the first level, with at least one person.
/// The largest communities come first.
pub fn communities(eg: &EntityGraph) -> Vec<Community> {
    let levels = louvain(eg.nodes.len(), &eg.edges);
    let first = &levels[0];
    let mut groups: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (node, community) in first.iter().enumerate() {
        groups.entry(*community).or_default().push(node);
    }
    let mut list: Vec<Community> = groups
        .into_values()
        .filter(|m| m.iter().any(|&n| eg.nodes[n].kind == EntityKind::Person))
        .map(|members| Community { members })
        .collect();
    list.sort_by_key(|c| (std::cmp::Reverse(c.members.len()), c.members[0]));
    list
}

/// The Louvain algorithm. `edges` has no direction. Return one list for each level:
/// for each node, the number of its community at that level.
/// If no change makes the modularity larger, each node is alone in its community.
pub fn louvain(n: usize, edges: &[(usize, usize, f64)]) -> Vec<Vec<usize>> {
    let mut levels: Vec<Vec<usize>> = Vec::new();
    let mut node_of: Vec<usize> = (0..n).collect();
    let mut size = n;
    let mut edges = edges.to_vec();
    while size > 1 {
        let Some(community) = local_moves(size, &edges) else {
            break;
        };
        let (community, count) = renumber(&community);
        node_of = node_of.iter().map(|&s| community[s]).collect();
        levels.push(node_of.clone());
        // Each community becomes one node. The edges between two communities become one edge.
        let mut joined: BTreeMap<(usize, usize), f64> = BTreeMap::new();
        for &(a, b, w) in &edges {
            let (x, y) = (community[a], community[b]);
            *joined.entry((x.min(y), x.max(y))).or_insert(0.0) += w;
        }
        edges = joined.into_iter().map(|((a, b), w)| (a, b, w)).collect();
        size = count;
    }
    if levels.is_empty() {
        levels.push((0..n).collect());
    }
    levels
}

/// The first phase of Louvain: move each node to the neighbour community with the
/// largest modularity gain, until no node moves. Return `None` if no node moved.
fn local_moves(n: usize, edges: &[(usize, usize, f64)]) -> Option<Vec<usize>> {
    let mut neighbours: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    let mut degree = vec![0.0; n];
    let mut total = 0.0; // two times the sum of the weights
    for &(a, b, w) in edges {
        if a == b {
            degree[a] += 2.0 * w;
        } else {
            neighbours[a].push((b, w));
            neighbours[b].push((a, w));
            degree[a] += w;
            degree[b] += w;
        }
        total += 2.0 * w;
    }
    if total == 0.0 {
        return None;
    }
    let mut community: Vec<usize> = (0..n).collect();
    let mut community_degree = degree.clone();
    let mut moved_any = false;
    // Each pass makes the modularity larger. Thus the loop stops. The limit is only a safety.
    for _ in 0..100 {
        let mut moved = false;
        for i in 0..n {
            let old = community[i];
            let mut links: BTreeMap<usize, f64> = BTreeMap::new();
            for &(j, w) in &neighbours[i] {
                *links.entry(community[j]).or_insert(0.0) += w;
            }
            community_degree[old] -= degree[i];
            let gain = |c: usize, w: f64| w - community_degree[c] * degree[i] / total;
            let mut best = old;
            let mut best_gain = gain(old, links.get(&old).copied().unwrap_or(0.0));
            for (&c, &w) in &links {
                let g = gain(c, w);
                if g > best_gain + 1e-12 {
                    best = c;
                    best_gain = g;
                }
            }
            community_degree[best] += degree[i];
            if best != old {
                community[i] = best;
                moved = true;
                moved_any = true;
            }
        }
        if !moved {
            break;
        }
    }
    moved_any.then_some(community)
}

/// Give the communities the numbers 0, 1, 2... in the order of their first node.
fn renumber(community: &[usize]) -> (Vec<usize>, usize) {
    let mut numbers: BTreeMap<usize, usize> = BTreeMap::new();
    let out = community
        .iter()
        .map(|c| {
            let next = numbers.len();
            *numbers.entry(*c).or_insert(next)
        })
        .collect();
    let count = numbers.values().collect::<BTreeSet<_>>().len();
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fakes::{madrid, seville};
    use crate::relation::{Gender, Kind, Relation, Side};

    #[test]
    fn louvain_finds_two_groups_with_a_weak_bridge() {
        // Two triangles (0, 1, 2) and (3, 4, 5), and one weak edge between them.
        let edges = [
            (0, 1, 1.0),
            (1, 2, 1.0),
            (0, 2, 1.0),
            (3, 4, 1.0),
            (4, 5, 1.0),
            (3, 5, 1.0),
            (2, 3, 0.1),
        ];
        let levels = louvain(6, &edges);
        let first = &levels[0];
        assert_eq!(first[0], first[1]);
        assert_eq!(first[1], first[2]);
        assert_eq!(first[3], first[4]);
        assert_eq!(first[4], first[5]);
        assert_ne!(first[0], first[3]);
    }

    #[test]
    fn louvain_is_deterministic_and_keeps_lonely_nodes_alone() {
        let edges = [(0, 1, 1.0)];
        assert_eq!(louvain(3, &edges), louvain(3, &edges));
        let first = &louvain(3, &edges)[0];
        assert_eq!(first[0], first[1]);
        assert_ne!(first[0], first[2]);
        assert_eq!(louvain(2, &[]), vec![vec![0, 1]]);
    }

    #[test]
    fn two_families_are_two_communities() {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        let father = Relation::new(Kind::Parent, Gender::Male);
        let grandma = Relation::new(Kind::Grandparent(Side::Mother), Gender::Female);
        g.add_relative(&ana, father, Some("Paco")).unwrap();
        g.add_relative(&ana, grandma, Some("Rosa")).unwrap();
        g.set_birth_place(&ana, &madrid()).unwrap();
        let luis = g.add_student("Luis").unwrap();
        g.add_relative(&luis, father, Some("Pedro")).unwrap();
        g.add_relative(&luis, grandma, Some("Carmen")).unwrap();
        g.set_birth_place(&luis, &seville()).unwrap();

        let eg = entity_graph(&g).unwrap();
        assert!(
            eg.nodes
                .iter()
                .any(|n| n.label == "Madrid" && n.kind == EntityKind::Place)
        );
        assert!(eg.nodes.iter().any(|n| n.kind == EntityKind::Course));
        let list = communities(&eg);
        let names =
            |c: &Community| -> BTreeSet<String> { c.members.iter().map(|&m| eg.nodes[m].label.clone()).collect() };
        let ana_group = list.iter().map(names).find(|s| s.contains("Ana")).unwrap();
        assert!(ana_group.contains("Paco") && ana_group.contains("Rosa"));
        assert!(!ana_group.contains("Luis") && !ana_group.contains("Pedro"));
    }
}
