//! The merge of two persons that are the same person, with a preview.

use super::*;

/// What a merge of two persons did.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MergeReport {
    /// The identifier of the person that stays.
    pub kept: String,
    /// The pairs (kept, removed) of all merges. The first pair is the one that the user asked.
    /// The next pairs are parents: a person has only one father and one mother.
    pub merged: Vec<(String, String)>,
    /// The values that we did not keep, because the kept person has another value.
    /// For example: `("p7", "name", "Juanito")`.
    pub dropped: Vec<(String, String, String)>,
}

/// What a merge will do, before we do it. We run the merge on a copy of the graph.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MergePreview {
    /// The merges and the dropped values, as `merge_persons` reports them.
    pub report: MergeReport,
    /// The stored facts that go away, as short text.
    pub removed: Vec<String>,
    /// The new stored facts, as short text.
    pub added: Vec<String>,
    /// The new inferred family links, as short text. For example: Ana kg:hasSibling Luis.
    pub new_inferred: Vec<String>,
    /// The inferred family links that go away.
    pub lost_inferred: Vec<String>,
    /// The names of the students that the merge joins. Two students are rarely the same person.
    pub students: Vec<String>,
}

impl FamilyGraph {
    /// Two persons in the graph are the same person. For example, the father of Ana and
    /// the father of Luis. We keep `keep` and move all the facts of `other` to it.
    ///
    /// - A link to or from `other` becomes a link to or from `keep`.
    /// - A name, a gender or a birth place: if `keep` has no value, it gets the value of `other`.
    ///   If both have different values, we keep the value of `keep` and report the other value.
    /// - A person has one father and one mother. If the merged person now has two fathers,
    ///   these two persons are also the same. We merge them too, and so on.
    ///
    /// We refuse the merge if the two persons have different genders, or if the graph links
    /// them (for example, siblings or a parent and a child). Then they are different persons.
    /// If the merge makes a person an ancestor of itself, we undo it.
    pub fn merge_persons(&self, keep: &str, other: &str) -> Result<MergeReport> {
        self.with_undo(|| {
            let mut report = MergeReport {
                kept: keep.to_string(),
                ..MergeReport::default()
            };
            self.merge_all(keep, other, &mut report)?;
            Ok(report)
        })
    }

    /// Show what `merge_persons` will do, with no change to the graph.
    pub fn preview_merge(&self, keep: &str, other: &str) -> Result<MergePreview> {
        let copy = self.copy()?;
        let declared_before = self.declared_triples();
        let inferred_before = self.inferred_triples();
        let report = copy.merge_persons(keep, other)?;
        let declared_after = copy.declared_triples();
        let inferred_after = copy.inferred_triples();
        // The names come from this graph: it still has the removed persons.
        let text = |t: &(String, String, String)| self.triple_text(t);
        let mut removed: Vec<String> = declared_before.difference(&declared_after).map(text).collect();
        let mut added: Vec<String> = declared_after.difference(&declared_before).map(text).collect();
        let mut new_inferred: Vec<String> = inferred_after
            .difference(&inferred_before)
            .filter(|(s, _, o)| s.starts_with(PERSON) && o.starts_with(PERSON))
            .map(text)
            .collect();
        let mut lost_inferred: Vec<String> = inferred_before
            .difference(&inferred_after)
            .filter(|(s, _, o)| s.starts_with(PERSON) && o.starts_with(PERSON))
            .map(text)
            .collect();
        removed.sort();
        added.sort();
        new_inferred.sort();
        lost_inferred.sort();
        let students = report
            .merged
            .iter()
            .flat_map(|(a, b)| [a, b])
            .filter_map(|id| self.person(id))
            .filter(|p| p.is_student)
            .map(|p| p.display_name())
            .collect();
        Ok(MergePreview {
            report,
            removed,
            added,
            new_inferred,
            lost_inferred,
            students,
        })
    }

    /// The stored facts with full IRIs: (subject, predicate, object). Literals are in quotes.
    pub(super) fn declared_triples(&self) -> std::collections::HashSet<(String, String, String)> {
        self.store
            .quads_for_pattern(None, None, None, Some(GraphNameRef::DefaultGraph))
            .filter_map(|q| q.ok())
            .filter_map(|q| match q.subject {
                NamedOrBlankNode::NamedNode(s) => {
                    let o = match &q.object {
                        Term::NamedNode(n) => n.as_str().to_string(),
                        other => other.to_string(),
                    };
                    Some((s.into_string(), q.predicate.into_string(), o))
                }
                _ => None,
            })
            .collect()
    }

    /// A triple as short text. A person has the name and the identifier: Ana (person:p1).
    pub(super) fn triple_text(&self, (s, p, o): &(String, String, String)) -> String {
        let node = |iri: &str| -> String {
            match person_id(iri).and_then(|id| self.person(id)) {
                Some(person) => format!("{} (person:{})", person.display_name(), person.id),
                None if iri.starts_with('"') => iri.to_string(),
                None => shorten(iri),
            }
        };
        format!("{} {} {}", node(s), shorten(p), node(o))
    }

    /// Merge two persons, then the parents with the same gender, as long as there are such pairs.
    pub(super) fn merge_all(&self, keep: &str, other: &str, report: &mut MergeReport) -> Result<()> {
        let mut todo = vec![(keep.to_string(), other.to_string())];
        while let Some((keep, other)) = todo.pop() {
            // The parents of `keep` before the merge. In the next merges, they stay.
            let before: Vec<String> = self
                .linked_persons(&person_node(&keep)?, &kg("hasParent"))
                .iter()
                .filter_map(|p| person_id(p.as_str()).map(String::from))
                .collect();
            self.merge_two(&keep, &other, report)?;
            report.merged.push((keep.clone(), other.clone()));
            // The inferred links (for example new siblings) are necessary for the next checks.
            self.refresh_inferences()?;
            // The children of the merged person can now have two fathers or two mothers.
            let node = person_node(&keep)?;
            let mut persons = self.subjects(&kg("hasParent"), &node.clone().into());
            persons.push(node);
            for person in persons {
                let parents = self.linked_persons(&person, &kg("hasParent"));
                for gender in [Gender::Male, Gender::Female] {
                    let same: Vec<&NamedNode> = parents
                        .iter()
                        .filter(|p| self.text(p, &kg("gender"), None).as_deref() == Some(gender.as_str()))
                        .collect();
                    if let [a, b, ..] = same.as_slice() {
                        let (a, b) = (person_id(a.as_str()), person_id(b.as_str()));
                        if let (Some(a), Some(b)) = (a, b) {
                            let pair = if before.iter().any(|p| p == b) { (b, a) } else { (a, b) };
                            todo.push((pair.0.to_string(), pair.1.to_string()));
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Move all the facts of `other` to `keep`, then remove `other`.
    pub(super) fn merge_two(&self, keep: &str, other: &str, report: &mut MergeReport) -> Result<()> {
        if keep == other {
            return Err(Error::new(
                "A person is always the same as itself. Choose another person.",
            ));
        }
        let a = self.person_node_checked(keep)?;
        let b = self.person_node_checked(other)?;
        let name_of = |n: &NamedNode, id: &str| {
            self.read_person(n)
                .map(|p| p.display_name())
                .unwrap_or_else(|| id.to_string())
        };
        let (a_name, b_name) = (name_of(&a, keep), name_of(&b, other));
        let gender = kg("gender");
        if let (Some(x), Some(y)) = (self.text(&a, &gender, None), self.text(&b, &gender, None))
            && x != y
        {
            return Err(Error::new(format!(
                "{a_name} and {b_name} have different genders. They cannot be the same person."
            )));
        }
        // A link between the two persons (declared or inferred) shows that they are different.
        let links = self.query(&format!(
            "SELECT DISTINCT ?p WHERE {{ {{ <{a}> ?p <{b}> }} UNION {{ <{b}> ?p <{a}> }} FILTER(?p NOT IN (kg:hasClassmate, kg:hasTeacher, kg:teacher)) }}",
            a = a.as_str(),
            b = b.as_str()
        ))?;
        if let Some(row) = links.rows.first() {
            return Err(Error::new(format!(
                "The graph links {a_name} and {b_name} ({link}). They are different persons.",
                link = row[0]
            )));
        }
        // The facts about `other`.
        let single = [kg("name"), kg("gender"), kg("bornIn")];
        let facts: Vec<Quad> = self
            .store
            .quads_for_pattern(Some((&b).into()), None, None, Some(GraphNameRef::DefaultGraph))
            .collect::<std::result::Result<_, _>>()?;
        for quad in facts {
            let predicate = NamedNode::new_unchecked(quad.predicate.as_str());
            if single.contains(&predicate) {
                let current = self.objects(&a, &predicate);
                if current.is_empty() {
                    self.add(&a, &predicate, quad.object.clone())?;
                } else if !current.contains(&quad.object) {
                    report.dropped.push((
                        other.to_string(),
                        predicate.as_str().trim_start_matches(KG).to_string(),
                        short_term(&quad.object),
                    ));
                }
            } else {
                self.add(&a, &predicate, quad.object.clone())?;
            }
        }
        // The links to `other`.
        let as_object: Term = b.clone().into();
        let links: Vec<Quad> = self
            .store
            .quads_for_pattern(None, None, Some((&as_object).into()), Some(GraphNameRef::DefaultGraph))
            .collect::<std::result::Result<_, _>>()?;
        for quad in links {
            if let NamedOrBlankNode::NamedNode(subject) = &quad.subject {
                self.add(subject, &NamedNode::new_unchecked(quad.predicate.as_str()), a.clone())?;
            }
        }
        self.remove_node(&b)
    }

    // ----- Regions -----
}
