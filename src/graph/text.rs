//! The graph as text for the LLM: one line for each person.

use super::*;

impl FamilyGraph {
    /// All facts about the students as simple text, one fact on each line.
    /// The chat uses this text when a SPARQL query does not work.
    pub fn facts_text(&self) -> Result<String> {
        let mut out = String::new();
        for student in self.students()? {
            out += &format!("Student {}\n", person_line(&student));
            for relative in self.relatives(&student.id)? {
                out += &format!(
                    "  - {} of {}: {}\n",
                    relative.relation,
                    student.display_name(),
                    person_line(&relative.person)
                );
            }
        }
        // Links that the lines above do not show, for example the parents of a grandparent.
        let mut known: Vec<String> = Vec::new();
        for student in self.students()? {
            known.push(student.id.clone());
            known.extend(self.relatives(&student.id)?.into_iter().map(|r| r.person.id));
        }
        let mut other = String::new();
        for (link, text) in [("hasParent", "has the parent"), ("hasSibling", "has the sibling")] {
            for quad in self
                .store
                .quads_for_pattern(None, Some((&kg(link)).into()), None, Some(GraphNameRef::DefaultGraph))
                .filter_map(|q| q.ok())
            {
                let (NamedOrBlankNode::NamedNode(a), Term::NamedNode(b)) = (quad.subject, quad.object) else {
                    continue;
                };
                let (Some(a), Some(b)) = (self.read_person(&a), self.read_person(&b)) else {
                    continue;
                };
                if known.contains(&a.id) && known.contains(&b.id) {
                    continue;
                }
                other += &format!("- {} {text} {}\n", person_line(&a), person_line(&b));
            }
        }
        if !other.is_empty() {
            out += &format!("\nOTHER FAMILY LINKS\n{other}");
        }
        // The persons that are not in the family of a student, for example a teacher.
        let alone: Vec<String> = self
            .people()
            .iter()
            .filter(|p| !known.contains(&p.id))
            .map(|p| format!("- {}\n", person_line(p)))
            .collect();
        if !alone.is_empty() {
            out += &format!("\nOTHER PEOPLE\n{}", alone.concat());
        }
        // The courses, with the teacher and the students.
        let mut courses = String::new();
        for course in self.courses() {
            let mut parts = vec![format!("{} [course:{}]", course.name, course.id)];
            if let Some(year) = &course.year {
                parts.push(format!("year {year}"));
            }
            if let Some(i) = &course.institution {
                parts.push(format!("institution {} [{}]", i.label, shorten(&i.iri)));
            }
            if let Some(l) = &course.location {
                parts.push(format!("in {} [{}]", l.display_name(), shorten(&l.iri)));
            }
            if let Some(t) = &course.teacher {
                parts.push(format!("teacher {} [person:{}]", t.display_name(), t.id));
            }
            let students: Vec<String> = self
                .course_students(&course.id)?
                .iter()
                .map(|s| format!("{} [person:{}]", s.display_name(), s.id))
                .collect();
            parts.push(format!("students: {}", students.join(", ")));
            courses += &format!("- {}\n", parts.join("; "));
        }
        if !courses.is_empty() {
            out += &format!("\nCOURSES\n{courses}");
        }
        // The regions of the birth places. They help with questions like "Who was born in Andalusia?".
        let mut places: Vec<Place> = Vec::new();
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
            if let Term::NamedNode(node) = quad.object
                && !places.iter().any(|p| p.iri == node.as_str())
            {
                places.push(self.read_place(&node, false));
            }
        }
        places.sort_by(|a, b| a.label.cmp(&b.label));
        let mut lines = String::new();
        for place in places {
            let ancestors = self.place_ancestors(&place.iri);
            if !ancestors.is_empty() {
                let names: Vec<String> = ancestors.iter().map(both_names).collect();
                lines += &format!(
                    "- {} [{}] is in: {}\n",
                    both_names(&place),
                    shorten(&place.iri),
                    names.join(", ")
                );
            }
        }
        if !lines.is_empty() {
            out += &format!("\nPLACES (from Wikidata)\n{lines}");
        }
        Ok(out)
    }
}

pub(super) fn person_line(person: &Person) -> String {
    let place = match &person.birth_place {
        Some(place) => format!("born in {} [{}]", place.display_name(), shorten(&place.iri)),
        None => "birth place unknown".to_string(),
    };
    let mut line = format!("{} [person:{}]: {}", person.display_name(), person.id, place);
    if !person.occupations.is_empty() {
        let jobs: Vec<String> = person
            .occupations
            .iter()
            .map(|o| format!("{} [{}]", both_names(o), shorten(&o.iri)))
            .collect();
        line += &format!("; occupation: {}", jobs.join(", "));
    }
    line
}

/// A place name in English, with the Spanish name if it is different.
fn both_names(place: &Place) -> String {
    match &place.label_es {
        Some(es) if *es != place.label => format!("{} ({es})", place.label),
        _ => place.label.clone(),
    }
}
