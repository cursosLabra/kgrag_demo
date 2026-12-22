//! The places: birth places, labels and the regions from Wikidata.

use super::*;

impl FamilyGraph {
    pub(super) fn read_place(&self, node: &NamedNode, with_country: bool) -> Place {
        let label = rdfs::LABEL.into_owned();
        let country = if with_country {
            self.linked_persons(node, &kg("country"))
                .first()
                .map(|c| Box::new(self.read_place(c, false)))
        } else {
            None
        };
        Place {
            iri: node.as_str().to_string(),
            label: self
                .text(node, &label, Some("en"))
                .unwrap_or_else(|| node.as_str().to_string()),
            label_es: self.text(node, &label, Some("es")),
            description: self.text(node, &kg("description"), Some("en")),
            population: None,
            country,
        }
    }

    pub(super) fn write_place(&self, place: &Place) -> Result<NamedNode> {
        let node = NamedNode::new(&place.iri).map_err(|e| Error::new(e.to_string()))?;
        let label = rdfs::LABEL.into_owned();
        self.remove_all(&node, &label)?;
        self.remove_all(&node, &kg("description"))?;
        self.add(&node, &rdf::TYPE.into_owned(), kg("Place"))?;
        self.add(&node, &label, lang_literal(&place.label, "en")?)?;
        if let Some(es) = &place.label_es {
            self.add(&node, &label, lang_literal(es, "es")?)?;
        }
        if let Some(description) = &place.description {
            self.add(&node, &kg("description"), lang_literal(description, "en")?)?;
        }
        if let Some(country) = &place.country {
            let country_node = self.write_place(country)?;
            self.add(&country_node, &rdf::TYPE.into_owned(), kg("Country"))?;
            self.remove_all(&node, &kg("country"))?;
            if country_node != node {
                self.add(&node, &kg("country"), country_node)?;
            }
        }
        Ok(node)
    }

    /// Store the hierarchy of places from Wikidata as `kg:locatedIn` links.
    /// We add the names of the larger places. We do not change places that have names.
    pub fn add_hierarchy(&self, hierarchy: &Hierarchy) -> Result<()> {
        let label = rdfs::LABEL.into_owned();
        for place in hierarchy.places.values() {
            let node = NamedNode::new(&place.iri).map_err(|e| Error::new(e.to_string()))?;
            self.add(&node, &rdf::TYPE.into_owned(), kg("Place"))?;
            if self.objects(&node, &label).is_empty() {
                self.add(&node, &label, lang_literal(&place.label, "en")?)?;
                if let Some(es) = &place.label_es {
                    self.add(&node, &label, lang_literal(es, "es")?)?;
                }
            }
        }
        for (child, parent) in &hierarchy.links {
            let child = NamedNode::new_unchecked(format!("{}{child}", crate::wikidata::WD_ENTITY));
            let parent = NamedNode::new_unchecked(format!("{}{parent}", crate::wikidata::WD_ENTITY));
            self.add(&child, &kg("locatedIn"), parent)?;
        }
        self.changed()
    }

    /// All the places that contain a place, the smallest first. They come from `kg:locatedIn`.
    pub fn place_ancestors(&self, place_iri: &str) -> Vec<Place> {
        ancestors_in_order(place_iri, |iri| {
            self.linked_persons(&NamedNode::new_unchecked(iri), &kg("locatedIn"))
                .into_iter()
                .map(|n| n.as_str().to_string())
                .collect()
        })
        .into_iter()
        .map(|iri| self.read_place(&NamedNode::new_unchecked(iri), false))
        .collect()
    }

    /// The Wikidata identifiers of the birth places that have no `kg:locatedIn` link yet.
    pub fn birth_places_without_hierarchy(&self) -> Vec<String> {
        let mut qids: Vec<String> = Vec::new();
        for quad in self
            .store
            .quads_for_pattern(
                None,
                Some((&kg("bornIn")).into()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .filter_map(|q| q.ok())
        {
            let Term::NamedNode(place) = quad.object else { continue };
            if self.objects(&place, &kg("locatedIn")).is_empty()
                && let Some(qid) = qid_from_iri(place.as_str())
                && !qids.iter().any(|q| q == qid)
            {
                qids.push(qid.to_string());
            }
        }
        qids
    }

    /// All the places with this name, in English or in Spanish. We ignore case and accents.
    pub fn places_named(&self, name: &str) -> Vec<Place> {
        let wanted = normalize(name);
        self.subjects(&rdf::TYPE.into_owned(), &kg("Place").into())
            .iter()
            .map(|n| self.read_place(n, true))
            .filter(|p| p.names().iter().any(|n| normalize(n) == wanted))
            .collect()
    }

    // ----- Queries -----
}
