//! The courses of the graph, and the persons enrolled in them.
//!
//! A course has a name and some details: a school year, a description, an institution,
//! a location and a teacher. The institution and the location are Wikidata items when
//! possible, or local nodes with a name. The teacher is a person of the graph.
//!
//! A person is a student if the person is enrolled in a course (`kg:enrolledIn`).
//! A rule in `rules/family.srl` infers the type `kg:Student` for the SPARQL queries.

use super::{COURSE, FamilyGraph, INSTITUTION, OCCUPATION, Person, kg, lang_literal, person_id, person_node};
use crate::error::{Error, Result};
use crate::wikidata::Place;
use oxigraph::model::vocab::{rdf, rdfs};
use oxigraph::model::{GraphNameRef, Literal, NamedNode, NamedOrBlankNode, Quad, Term};

/// The name of the course that we make for students with no course.
pub const DEFAULT_COURSE: &str = "My class";

/// A course, with its details.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Course {
    /// A short identifier, for example `c1`.
    pub id: String,
    pub name: String,
    /// The school year or the term, for example "2026-2027".
    pub year: Option<String>,
    pub description: Option<String>,
    /// The institution: a Wikidata item or a local node.
    pub institution: Option<Place>,
    /// Where the course is: a place, like a birth place.
    pub location: Option<Place>,
    /// The teacher: a person of the graph.
    pub teacher: Option<Person>,
    /// The number of persons enrolled.
    pub students: usize,
}

/// The text details of a course, from a form.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CourseDetails {
    pub name: String,
    pub year: String,
    pub description: String,
}

/// The node of a course. It is an error if the identifier is not a course identifier.
pub(super) fn course_node(id: &str) -> Result<NamedNode> {
    let ok = id.len() > 1 && id.starts_with('c') && id[1..].chars().all(|c| c.is_ascii_digit());
    if !ok {
        return Err(Error::new(format!("'{id}' is not a course identifier.")));
    }
    Ok(NamedNode::new_unchecked(format!("{COURSE}{id}")))
}

/// The short identifier of a course IRI, for example `c1`.
pub fn course_id(iri: &str) -> Option<&str> {
    iri.strip_prefix(COURSE)
}

/// A local institution (not in Wikidata), with a name.
pub fn local_institution(name: &str) -> Place {
    let place = Place::local(name);
    let slug = place.iri.rsplit('/').next().unwrap_or_default().to_string();
    Place {
        iri: format!("{INSTITUTION}{slug}"),
        ..place
    }
}

/// A local occupation (not in Wikidata), with a name.
pub fn local_occupation(name: &str) -> Place {
    let place = Place::local(name);
    let slug = place.iri.rsplit('/').next().unwrap_or_default().to_string();
    Place {
        iri: format!("{OCCUPATION}{slug}"),
        ..place
    }
}

impl FamilyGraph {
    /// Add an occupation to a person. A person can have more than one occupation.
    /// We use the type `Place` for any item with a name in English and in Spanish.
    pub fn add_occupation(&self, person: &str, occupation: &Place) -> Result<()> {
        let p = self.person_node_checked(person)?;
        let node = self.write_label_node(occupation, "Occupation")?;
        self.add(&p, &kg("occupation"), node)?;
        self.changed()
    }

    /// Remove one occupation from a person.
    pub fn remove_occupation(&self, person: &str, occupation_iri: &str) -> Result<()> {
        let p = person_node(person)?;
        let o = NamedNode::new(occupation_iri).map_err(|e| Error::new(e.to_string()))?;
        self.store
            .remove(&Quad::new(p, kg("occupation"), o, GraphNameRef::DefaultGraph))?;
        self.changed()
    }

    /// Write a node with a type and labels in English and Spanish. We keep the labels
    /// that the node already has: other links can use the same node.
    fn write_label_node(&self, item: &Place, class: &str) -> Result<NamedNode> {
        if item.label.trim().is_empty() {
            return Err(Error::new("The name must not be empty."));
        }
        let node = NamedNode::new(&item.iri).map_err(|e| Error::new(e.to_string()))?;
        self.add(&node, &rdf::TYPE.into_owned(), kg(class))?;
        if self.objects(&node, &rdfs::LABEL.into_owned()).is_empty() {
            self.add(&node, &rdfs::LABEL.into_owned(), lang_literal(&item.label, "en")?)?;
            if let Some(es) = &item.label_es {
                self.add(&node, &rdfs::LABEL.into_owned(), lang_literal(es, "es")?)?;
            }
        }
        Ok(node)
    }

    /// Add a course with a name. Return its identifier.
    pub fn add_course(&self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new("The name of the course must not be empty."));
        }
        let n = self
            .course_nodes()
            .iter()
            .filter_map(|c| course_id(c.as_str()).and_then(|id| id[1..].parse::<u64>().ok()))
            .max()
            .unwrap_or(0)
            + 1;
        let node = NamedNode::new_unchecked(format!("{COURSE}c{n}"));
        self.add(&node, &rdf::TYPE.into_owned(), kg("Course"))?;
        self.add(&node, &kg("name"), Literal::new_simple_literal(name))?;
        self.changed()?;
        Ok(format!("c{n}"))
    }

    fn course_nodes(&self) -> Vec<NamedNode> {
        self.subjects(&rdf::TYPE.into_owned(), &kg("Course").into())
    }

    /// All courses, sorted by name.
    pub fn courses(&self) -> Vec<Course> {
        let mut list: Vec<Course> = self.course_nodes().iter().filter_map(|n| self.read_course(n)).collect();
        list.sort_by_key(|c| (c.name.to_lowercase(), c.id.clone()));
        list
    }

    /// Find a course by its identifier.
    pub fn course(&self, id: &str) -> Option<Course> {
        self.read_course(&course_node(id).ok()?)
    }

    fn read_course(&self, node: &NamedNode) -> Option<Course> {
        if !self
            .objects(node, &rdf::TYPE.into_owned())
            .contains(&kg("Course").into())
        {
            return None;
        }
        let first = |property: &str| self.linked_persons(node, &kg(property)).into_iter().next();
        Some(Course {
            id: course_id(node.as_str())?.to_string(),
            name: self.text(node, &kg("name"), None).unwrap_or_default(),
            year: self.text(node, &kg("year"), None),
            description: self.text(node, &kg("description"), None),
            institution: first("institution").map(|n| self.read_place(&n, false)),
            location: first("location").map(|n| self.read_place(&n, true)),
            teacher: first("teacher").and_then(|n| self.read_person(&n)),
            students: self.subjects(&kg("enrolledIn"), &node.clone().into()).len(),
        })
    }

    /// Change the name, the year and the description of a course.
    pub fn set_course_details(&self, id: &str, details: &CourseDetails) -> Result<()> {
        let node = self.course_checked(id)?;
        if details.name.trim().is_empty() {
            return Err(Error::new("The name of the course must not be empty."));
        }
        for (property, value) in [
            ("name", &details.name),
            ("year", &details.year),
            ("description", &details.description),
        ] {
            self.remove_all(&node, &kg(property))?;
            if !value.trim().is_empty() {
                self.add(&node, &kg(property), Literal::new_simple_literal(value.trim()))?;
            }
        }
        self.changed()
    }

    /// Set the institution of a course: a Wikidata item or a local name. `None` removes it.
    pub fn set_course_institution(&self, id: &str, institution: Option<&Place>) -> Result<()> {
        let node = self.course_checked(id)?;
        self.remove_all(&node, &kg("institution"))?;
        if let Some(inst) = institution {
            let inst_node = self.write_label_node(inst, "Institution")?;
            self.add(&node, &kg("institution"), inst_node)?;
        }
        self.changed()
    }

    /// Set the location of a course: a place, like a birth place. `None` removes it.
    pub fn set_course_location(&self, id: &str, place: Option<&Place>) -> Result<()> {
        let node = self.course_checked(id)?;
        self.remove_all(&node, &kg("location"))?;
        if let Some(place) = place {
            let place_node = self.write_place(place)?;
            self.add(&node, &kg("location"), place_node)?;
        }
        self.changed()
    }

    /// Set the teacher of a course: a person of the graph. `None` removes the teacher.
    pub fn set_course_teacher(&self, id: &str, teacher: Option<&str>) -> Result<()> {
        let node = self.course_checked(id)?;
        let teacher = teacher.map(|t| self.person_node_checked(t)).transpose()?;
        self.remove_all(&node, &kg("teacher"))?;
        if let Some(teacher) = teacher {
            self.add(&node, &kg("teacher"), teacher)?;
        }
        self.changed()
    }

    /// Remove a course. The persons stay, but they are not enrolled in it any more.
    pub fn remove_course(&self, id: &str) -> Result<()> {
        let node = self.course_checked(id)?;
        self.remove_node(&node)?;
        self.changed()
    }

    /// Enroll a person in a course. Nothing changes if the person is already enrolled.
    pub fn enroll(&self, person: &str, course: &str) -> Result<()> {
        let p = self.person_node_checked(person)?;
        let c = self.course_checked(course)?;
        self.add(&p, &kg("enrolledIn"), c)?;
        self.changed()
    }

    /// Remove a person from a course. The person stays in the graph.
    pub fn unenroll(&self, person: &str, course: &str) -> Result<()> {
        let p = person_node(person)?;
        let c = course_node(course)?;
        self.store
            .remove(&Quad::new(p, kg("enrolledIn"), c, GraphNameRef::DefaultGraph))?;
        self.changed()
    }

    /// The persons enrolled in a course, sorted by name.
    pub fn course_students(&self, course: &str) -> Result<Vec<Person>> {
        let c = self.course_checked(course)?;
        let mut list: Vec<Person> = self
            .subjects(&kg("enrolledIn"), &c.into())
            .iter()
            .filter_map(|n| self.read_person(n))
            .collect();
        list.sort_by_key(|p| (p.display_name().to_lowercase(), p.id.clone()));
        Ok(list)
    }

    /// The courses of a person, sorted by name.
    pub fn person_courses(&self, person: &str) -> Result<Vec<Course>> {
        let p = person_node(person)?;
        let mut list: Vec<Course> = self
            .linked_persons(&p, &kg("enrolledIn"))
            .iter()
            .filter_map(|n| self.read_course(n))
            .collect();
        list.sort_by_key(|c| (c.name.to_lowercase(), c.id.clone()));
        Ok(list)
    }

    /// The courses that a person teaches.
    pub fn taught_courses(&self, person: &str) -> Result<Vec<Course>> {
        let p = person_node(person)?;
        Ok(self
            .subjects(&kg("teacher"), &p.into())
            .iter()
            .filter_map(|n| self.read_course(n))
            .collect())
    }

    /// The course for students with no course: the first course, or a new course "My class".
    pub fn default_course(&self) -> Result<String> {
        if let Some(first) = self.courses().into_iter().next() {
            return Ok(first.id);
        }
        self.add_course(DEFAULT_COURSE)
    }

    fn course_checked(&self, id: &str) -> Result<NamedNode> {
        let node = course_node(id)?;
        if !self
            .objects(&node, &rdf::TYPE.into_owned())
            .contains(&kg("Course").into())
        {
            return Err(Error::new(format!("There is no course with the identifier '{id}'.")));
        }
        Ok(node)
    }

    /// Old data files store the type `kg:Student` and have no courses.
    /// We enroll these students in the default course and remove the stored type.
    /// The rule infers the type again from the enrollment.
    pub(super) fn migrate_students(&self) -> Result<()> {
        let student = kg("Student");
        let old: Vec<Quad> = self
            .store
            .quads_for_pattern(
                None,
                Some(rdf::TYPE),
                Some(student.as_ref().into()),
                Some(GraphNameRef::DefaultGraph),
            )
            .collect::<std::result::Result<_, _>>()?;
        if old.is_empty() {
            return Ok(());
        }
        let course = course_node(&self.default_course()?)?;
        for quad in old {
            if let NamedOrBlankNode::NamedNode(person) = &quad.subject
                && person_id(person.as_str()).is_some()
                && self.objects(person, &kg("enrolledIn")).is_empty()
            {
                self.add(person, &kg("enrolledIn"), Term::from(course.clone()))?;
            }
            self.store.remove(&quad)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::relation::{Gender, Kind, Relation};
    use crate::wikidata::WD_ENTITY;

    #[test]
    fn a_person_is_a_student_when_enrolled() {
        let g = FamilyGraph::in_memory().unwrap();
        let kg_course = g.add_course("Knowledge Graphs").unwrap();
        let ana = g.add_person(Some("Ana"), None).unwrap();
        assert!(!g.person(&ana).unwrap().is_student);
        g.enroll(&ana, &kg_course).unwrap();
        assert!(g.person(&ana).unwrap().is_student);
        // The rule infers kg:Student for SPARQL.
        let t = g.query("SELECT ?n WHERE { ?s a kg:Student ; kg:name ?n }").unwrap();
        assert_eq!(t.rows, vec![vec!["Ana".to_string()]]);
        assert_eq!(g.course(&kg_course).unwrap().students, 1);
        g.unenroll(&ana, &kg_course).unwrap();
        assert!(!g.person(&ana).unwrap().is_student);
        assert!(g.person(&ana).is_some());
    }

    #[test]
    fn a_course_has_details_and_a_teacher() {
        let g = FamilyGraph::in_memory().unwrap();
        let c = g.add_course("Knowledge Graphs").unwrap();
        g.set_course_details(
            &c,
            &CourseDetails {
                name: "Knowledge Graphs".into(),
                year: "2026-2027".into(),
                description: "RDF and SPARQL".into(),
            },
        )
        .unwrap();
        let uni = Place {
            iri: format!("{WD_ENTITY}Q99999"),
            label: "A university".into(),
            ..Place::default()
        };
        g.set_course_institution(&c, Some(&uni)).unwrap();
        g.set_course_location(&c, Some(&Place::local("Oviedo"))).unwrap();
        let jose = g.add_person(Some("Jose"), Some(Gender::Male)).unwrap();
        g.set_course_teacher(&c, Some(&jose)).unwrap();
        let ana = g.add_person(Some("Ana"), None).unwrap();
        g.enroll(&ana, &c).unwrap();
        let course = g.course(&c).unwrap();
        assert_eq!(course.year.as_deref(), Some("2026-2027"));
        assert_eq!(course.institution.unwrap().qid(), Some("Q99999"));
        assert_eq!(course.location.unwrap().label, "Oviedo");
        assert_eq!(course.teacher.unwrap().id, jose);
        // A rule: the students of a course have the teacher of the course.
        let t = g
            .query("SELECT ?t WHERE { ?s kg:name 'Ana' ; kg:hasTeacher/kg:name ?t }")
            .unwrap();
        assert_eq!(t.rows, vec![vec!["Jose".to_string()]]);
        // A local institution has a local IRI.
        g.set_course_institution(&c, Some(&local_institution("My School")))
            .unwrap();
        assert_eq!(
            g.course(&c).unwrap().institution.unwrap().iri,
            "http://example.org/kg/institution/my-school"
        );
        assert_eq!(g.taught_courses(&jose).unwrap().len(), 1);
        // Remove the course: the persons stay.
        g.remove_course(&c).unwrap();
        assert!(g.courses().is_empty());
        assert!(g.person(&ana).is_some() && !g.person(&ana).unwrap().is_student);
    }

    #[test]
    fn a_person_can_have_occupations() {
        let g = FamilyGraph::in_memory().unwrap();
        let juan = g.add_person(Some("Juan"), Some(Gender::Male)).unwrap();
        let engineer = Place {
            iri: format!("{WD_ENTITY}Q81096"),
            label: "engineer".into(),
            label_es: Some("ingeniero".into()),
            ..Place::default()
        };
        g.add_occupation(&juan, &engineer).unwrap();
        g.add_occupation(&juan, &local_occupation("Beekeeper")).unwrap();
        let names: Vec<String> = g
            .person(&juan)
            .unwrap()
            .occupations
            .iter()
            .map(|o| o.label.clone())
            .collect();
        assert_eq!(names, ["Beekeeper", "engineer"]);
        let t = g
            .query("SELECT ?l WHERE { ?p kg:occupation wd:Q81096 . wd:Q81096 rdfs:label ?l FILTER(LANG(?l) = 'es') }")
            .unwrap();
        assert_eq!(t.rows, vec![vec!["ingeniero".to_string()]]);
        g.remove_occupation(&juan, &engineer.iri).unwrap();
        assert_eq!(g.person(&juan).unwrap().occupations.len(), 1);
    }

    #[test]
    fn the_demo_data_has_a_course_with_a_teacher() {
        let g = FamilyGraph::in_memory().unwrap();
        g.load_turtle(include_str!("../../examples/demo.ttl")).unwrap();
        let courses = g.courses();
        assert_eq!(courses.len(), 1);
        assert_eq!(courses[0].students, 4);
        assert_eq!(courses[0].teacher.as_ref().unwrap().display_name(), "Irene");
        assert_eq!(g.students().unwrap().len(), 4);
        let t = g
            .query("SELECT DISTINCT ?t WHERE { ?s kg:name 'Ana' ; kg:hasTeacher/kg:name ?t }")
            .unwrap();
        assert_eq!(t.rows, vec![vec!["Irene".to_string()]]);
    }

    #[test]
    fn old_students_go_to_the_default_course() {
        let g = FamilyGraph::in_memory().unwrap();
        g.load_turtle(
            "@prefix kg: <http://example.org/kg#> . @prefix person: <http://example.org/kg/person/> .
             person:p1 a kg:Person, kg:Student ; kg:name \"Ana\" .
             person:p2 a kg:Person ; kg:name \"Juan\" . person:p1 kg:hasParent person:p2 .",
        )
        .unwrap();
        let courses = g.courses();
        assert_eq!(courses.len(), 1);
        assert_eq!(courses[0].name, DEFAULT_COURSE);
        assert_eq!(g.students().unwrap().len(), 1);
        assert!(!g.to_turtle().unwrap().contains("kg:Student"));
        // A new student goes to the same course.
        g.add_student("Luis").unwrap();
        assert_eq!(g.course(&courses[0].id).unwrap().students, 2);
    }

    #[test]
    fn removing_a_person_keeps_the_relatives_or_removes_them() {
        let g = FamilyGraph::in_memory().unwrap();
        let ana = g.add_student("Ana").unwrap();
        let luis = g.add_student("Luis").unwrap();
        let juan = g
            .add_relative(&ana, Relation::new(Kind::Parent, Gender::Male), Some("Juan"))
            .unwrap();
        g.link_relative(&luis, Relation::new(Kind::Sibling, Gender::Male), &ana)
            .ok();
        // Only Ana goes. Juan stays.
        g.remove_person(&ana).unwrap();
        assert!(g.person(&juan).is_some());
        // Ana and her family go, but not Luis: he is a student.
        let ana = g.add_student("Ana").unwrap();
        g.link_relative(&ana, Relation::new(Kind::Parent, Gender::Male), &juan)
            .unwrap();
        g.link_relative(&ana, Relation::new(Kind::Sibling, Gender::Male), &luis)
            .unwrap();
        g.remove_person_and_family(&ana).unwrap();
        assert!(g.person(&juan).is_none());
        assert!(g.person(&luis).is_some());
    }
}
