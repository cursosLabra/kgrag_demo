//! The persons: add, read, change and remove persons and their family links.

use super::*;

impl FamilyGraph {
    pub(super) fn new_person(&self, name: Option<&str>, gender: Option<Gender>) -> Result<NamedNode> {
        let n = self.next_id.fetch_add(1, Ordering::SeqCst);
        let node = NamedNode::new_unchecked(format!("{PERSON}p{n}"));
        self.add(&node, &rdf::TYPE.into_owned(), kg("Person"))?;
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty()) {
            self.add(&node, &kg("name"), Literal::new_simple_literal(name))?;
        }
        if let Some(gender) = gender {
            self.add(&node, &kg("gender"), Literal::new_simple_literal(gender.as_str()))?;
        }
        Ok(node)
    }

    /// Add a new person. We keep only the first name. The name and the gender are not necessary.
    pub fn add_person(&self, name: Option<&str>, gender: Option<Gender>) -> Result<String> {
        let node = self.new_person(name, gender)?;
        self.changed()?;
        Ok(person_id(node.as_str()).unwrap_or_default().to_string())
    }

    /// Add a new person and enroll the person in the default course.
    /// If there is no course, we make the course "My class".
    pub fn add_student(&self, name: &str) -> Result<String> {
        let name = name.trim();
        if name.is_empty() {
            return Err(Error::new("The name must not be empty."));
        }
        let course = self.default_course()?;
        let node = self.new_person(Some(name), None)?;
        self.add(&node, &kg("enrolledIn"), course_node(&course)?)?;
        self.changed()?;
        Ok(person_id(node.as_str()).unwrap_or_default().to_string())
    }

    /// Add many students. Each line of the text is one first name.
    pub fn add_students(&self, lines: &str) -> Result<usize> {
        let names: Vec<&str> = lines.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        for name in &names {
            self.add_student(name)?;
        }
        Ok(names.len())
    }

    /// All students, sorted by name.
    pub fn students(&self) -> Result<Vec<Person>> {
        let mut list: Vec<Person> = self
            .enrolled_persons()
            .iter()
            .filter_map(|node| self.read_person(node))
            .collect();
        list.sort_by_key(|p| (p.display_name().to_lowercase(), p.id.clone()));
        Ok(list)
    }

    /// All persons, sorted by name.
    pub fn people(&self) -> Vec<Person> {
        let mut list: Vec<Person> = self
            .subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
            .iter()
            .filter_map(|node| self.read_person(node))
            .collect();
        list.sort_by_key(|p| (p.display_name().to_lowercase(), p.id.clone()));
        list
    }

    /// The persons that are enrolled in at least one course, with no repetition.
    pub(super) fn enrolled_persons(&self) -> Vec<NamedNode> {
        let mut found: Vec<NamedNode> = Vec::new();
        for quad in self
            .store
            .quads_for_pattern(
                None,
                Some((&kg("enrolledIn")).into()),
                None,
                Some(GraphNameRef::DefaultGraph),
            )
            .filter_map(|q| q.ok())
        {
            if let NamedOrBlankNode::NamedNode(n) = quad.subject
                && !found.contains(&n)
            {
                found.push(n);
            }
        }
        found
    }

    /// Find a person by the short identifier.
    pub fn person(&self, id: &str) -> Option<Person> {
        self.read_person(&person_node(id).ok()?)
    }

    pub(super) fn read_person(&self, node: &NamedNode) -> Option<Person> {
        let is_person = self
            .objects(node, &rdf::TYPE.into_owned())
            .contains(&kg("Person").into());
        if !is_person {
            return None;
        }
        let birth_place = self
            .linked_persons(node, &kg("bornIn"))
            .first()
            .map(|p| self.read_place(p, true));
        Some(Person {
            id: person_id(node.as_str())?.to_string(),
            name: self.text(node, &kg("name"), None),
            gender: self.text(node, &kg("gender"), None).and_then(|g| Gender::parse(&g)),
            // A rule infers kg:Student from kg:enrolledIn. Here we read the stored link.
            is_student: !self.objects(node, &kg("enrolledIn")).is_empty(),
            birth_place,
            occupations: {
                let mut list: Vec<Place> = self
                    .linked_persons(node, &kg("occupation"))
                    .iter()
                    .map(|o| self.read_place(o, false))
                    .collect();
                list.sort_by(|a, b| a.label.cmp(&b.label));
                list
            },
        })
    }

    /// Add a relative to a person (a student or a relative). The name is not necessary.
    /// For example, add the father of the father of a student.
    /// Return the identifier of the new person.
    pub fn add_relative(&self, id: &str, relation: Relation, name: Option<&str>) -> Result<String> {
        let student = self.person_node_checked(id)?;
        let has_parent = kg("hasParent");
        // A person has one father and one mother.
        if relation.kind == Kind::Parent {
            let parents = self.linked_persons(&student, &has_parent);
            let same = parents.iter().find(|p| {
                relation.gender.is_some()
                    && self.text(p, &kg("gender"), None).as_deref() == relation.gender.map(Gender::as_str)
            });
            if let Some(parent) = same {
                let who = self.read_person(parent).map(|p| p.display_name()).unwrap_or_default();
                return Err(Error::new(format!(
                    "This person already has this parent: {who}. Change the name of {who} instead."
                )));
            }
            if parents.len() >= 2 {
                return Err(Error::new("This person already has two parents."));
            }
        }
        let relative = self.new_person(name, relation.gender)?;
        match relation.kind {
            Kind::Parent => self.add(&student, &has_parent, relative.clone())?,
            Kind::Child => self.add(&relative, &has_parent, student)?,
            Kind::Sibling => self.link_siblings(&student, &relative)?,
            Kind::Grandparent(side) => {
                let parent = self.parent_on_side(&student, side)?;
                self.add(&parent, &has_parent, relative.clone())?;
            }
            Kind::ParentSibling(side) => {
                let parent = self.parent_on_side(&student, side)?;
                self.link_siblings(&parent, &relative)?;
            }
        }
        self.changed()?;
        Ok(person_id(relative.as_str()).unwrap_or_default().to_string())
    }

    /// Add a person that is already in the graph as a relative of another person.
    /// For example, the father of Luis is the same man as the father of Ana.
    /// This is better than a new person and a merge later.
    pub fn link_relative(&self, id: &str, relation: Relation, existing: &str) -> Result<()> {
        let person = self.person_node_checked(id)?;
        let relative = self.person_node_checked(existing)?;
        if id == existing {
            return Err(Error::new("A person cannot be a relative of itself."));
        }
        let name = |n: &NamedNode| self.read_person(n).map(|p| p.display_name()).unwrap_or_default();
        // The gender of the relation must match the gender of the person.
        // If the person has no gender, the relation gives it.
        let mut new_gender = None;
        if let Some(gender) = relation.gender {
            match self.text(&relative, &kg("gender"), None) {
                Some(g) if g != gender.as_str() => {
                    return Err(Error::new(format!(
                        "{} has another gender. Choose another relation or another person.",
                        name(&relative)
                    )));
                }
                Some(_) => {}
                None => new_gender = Some(gender),
            }
        }
        let has_parent = kg("hasParent");
        self.with_undo(|| {
            if let Some(gender) = new_gender {
                self.add(&relative, &kg("gender"), Literal::new_simple_literal(gender.as_str()))?;
            }
            match relation.kind {
                Kind::Parent => {
                    let parents = self.linked_persons(&person, &has_parent);
                    if parents.contains(&relative) {
                        return Ok(());
                    }
                    let gender = self.text(&relative, &kg("gender"), None);
                    if let Some(same) = parents
                        .iter()
                        .find(|p| gender.is_some() && self.text(p, &kg("gender"), None) == gender)
                    {
                        return Err(Error::new(format!(
                            "{} already has this parent: {}. If they are the same person, merge them on the page of {}.",
                            name(&person),
                            name(same),
                            name(same)
                        )));
                    }
                    if parents.len() >= 2 {
                        return Err(Error::new("This person already has two parents."));
                    }
                    self.add(&person, &has_parent, relative.clone())
                }
                Kind::Child => self.add(&relative, &has_parent, person.clone()),
                Kind::Sibling => self.link_siblings(&person, &relative),
                Kind::Grandparent(side) => {
                    let parent = self.parent_on_side(&person, side)?;
                    if parent == relative {
                        return Err(Error::new("A parent cannot also be a grandparent of the same person."));
                    }
                    self.add(&parent, &has_parent, relative.clone())
                }
                Kind::ParentSibling(side) => {
                    let parent = self.parent_on_side(&person, side)?;
                    if parent == relative {
                        return Err(Error::new("A parent cannot also be an uncle or an aunt of the same person."));
                    }
                    self.link_siblings(&parent, &relative)
                }
            }
        })
    }

    /// Store one sibling link, from `a` to `b`.
    /// A rule in `rules/family.srl` infers the link from `b` to `a`.
    pub(super) fn link_siblings(&self, a: &NamedNode, b: &NamedNode) -> Result<()> {
        self.add(a, &kg("hasSibling"), b.clone())
    }

    /// Find the father or the mother of a person.
    /// If we do not know this parent, we add a parent with no name.
    pub(super) fn parent_on_side(&self, person: &NamedNode, side: Side) -> Result<NamedNode> {
        let gender = side.parent_gender();
        let known = self
            .linked_persons(person, &kg("hasParent"))
            .into_iter()
            .find(|p| self.text(p, &kg("gender"), None).as_deref() == Some(gender.as_str()));
        if let Some(parent) = known {
            return Ok(parent);
        }
        let parent = self.new_person(None, Some(gender))?;
        self.add(person, &kg("hasParent"), parent.clone())?;
        Ok(parent)
    }

    /// The node of a person. It is an error if there is no such person.
    pub(super) fn person_node_checked(&self, id: &str) -> Result<NamedNode> {
        let node = person_node(id)?;
        if !self
            .objects(&node, &rdf::TYPE.into_owned())
            .contains(&kg("Person").into())
        {
            return Err(Error::new(format!("There is no person with the identifier '{id}'.")));
        }
        Ok(node)
    }

    /// All the known relatives of a person (a student or a relative), parents first.
    /// A relative with no gender gets a general name, for example "Child".
    pub fn relatives(&self, id: &str) -> Result<Vec<Relative>> {
        let person = self.person_node_checked(id)?;
        // The family rules (rules/family.srl) infer all these links. Here we only read them.
        let links = [
            ("hasParent", Kind::Parent),
            ("hasSibling", Kind::Sibling),
            ("hasChild", Kind::Child),
            ("hasGrandparentFatherSide", Kind::Grandparent(Side::Father)),
            ("hasGrandparentMotherSide", Kind::Grandparent(Side::Mother)),
            ("hasUncleOrAuntFatherSide", Kind::ParentSibling(Side::Father)),
            ("hasUncleOrAuntMotherSide", Kind::ParentSibling(Side::Mother)),
        ];
        let mut relatives: Vec<Relative> = Vec::new();
        for (property, kind) in links {
            for node in self.linked_any(&person, &kg(property)) {
                if let Some(relative) = self.read_person(&node) {
                    let relation = Relation {
                        kind,
                        gender: relative.gender,
                    };
                    relatives.push(Relative {
                        relation,
                        person: relative,
                    });
                }
            }
        }
        relatives.sort_by_key(|r| (r.relation.order(), r.person.id.clone()));
        relatives.dedup_by(|a, b| a.person.id == b.person.id && a.relation == b.relation);
        Ok(relatives)
    }

    /// Change the name of a person. An empty name removes the name.
    pub fn set_name(&self, id: &str, name: &str) -> Result<()> {
        let node = person_node(id)?;
        self.remove_all(&node, &kg("name"))?;
        if !name.trim().is_empty() {
            self.add(&node, &kg("name"), Literal::new_simple_literal(name.trim()))?;
        }
        self.changed()
    }

    /// Set or remove the gender of a person.
    /// The graph refuses a change that gives a person two fathers or two mothers.
    pub fn set_gender(&self, id: &str, gender: Option<Gender>) -> Result<()> {
        let node = self.person_node_checked(id)?;
        self.with_undo(|| {
            self.remove_all(&node, &kg("gender"))?;
            if let Some(gender) = gender {
                self.add(&node, &kg("gender"), Literal::new_simple_literal(gender.as_str()))?;
            }
            let two =
                self.query("ASK { ?c kg:hasParent ?a, ?b . ?a kg:gender ?g . ?b kg:gender ?g . FILTER(?a != ?b) }")?;
            if two.rows.first().and_then(|r| r.first()).map(String::as_str) == Some("true") {
                return Err(Error::new(
                    "After this change, a person has two fathers or two mothers. We did not change the graph.",
                ));
            }
            Ok(())
        })
    }

    /// Set the birth place of a person. We also store the data about the place.
    pub fn set_birth_place(&self, id: &str, place: &Place) -> Result<()> {
        let person = person_node(id)?;
        if self.read_person(&person).is_none() {
            return Err(Error::new(format!("There is no person with the identifier '{id}'.")));
        }
        let place_node = self.write_place(place)?;
        self.remove_all(&person, &kg("bornIn"))?;
        self.add(&person, &kg("bornIn"), place_node)?;
        self.changed()
    }

    /// Remove the birth place of a person.
    pub fn clear_birth_place(&self, id: &str) -> Result<()> {
        self.remove_all(&person_node(id)?, &kg("bornIn"))?;
        self.changed()
    }

    /// Remove a person and all the links to this person. The relatives stay.
    /// After that, we remove the parents with no name and no data, that we made for a link
    /// (for example, the father with no name of a grandfather).
    pub fn remove_person(&self, id: &str) -> Result<()> {
        let node = self.person_node_checked(id)?;
        self.remove_node(&node)?;
        self.remove_empty_persons()?;
        self.changed()
    }

    /// Remove a person and the family of the person. This is for a student who
    /// does not want to share the family data any more.
    /// We keep the relatives that are enrolled in a course or teach a course:
    /// they have their own data.
    pub fn remove_person_and_family(&self, id: &str) -> Result<()> {
        let node = self.person_node_checked(id)?;
        let mut to_remove = vec![node];
        for relative in self.relatives(id)? {
            let n = person_node(&relative.person.id)?;
            if !relative.person.is_student && !self.is_teacher(&n) {
                to_remove.push(n);
            }
        }
        for node in to_remove {
            self.remove_node(&node)?;
        }
        self.remove_empty_persons()?;
        self.changed()
    }

    /// `true` if the person teaches a course.
    pub(super) fn is_teacher(&self, node: &NamedNode) -> bool {
        !self.subjects(&kg("teacher"), &node.clone().into()).is_empty()
    }

    pub(super) fn remove_node(&self, node: &NamedNode) -> Result<()> {
        let mut quads: Vec<Quad> = self
            .store
            .quads_for_pattern(Some(node.into()), None, None, Some(GraphNameRef::DefaultGraph))
            .collect::<std::result::Result<_, _>>()?;
        let as_object: Term = node.clone().into();
        quads.extend(
            self.store
                .quads_for_pattern(None, None, Some((&as_object).into()), Some(GraphNameRef::DefaultGraph))
                .collect::<std::result::Result<Vec<_>, _>>()?,
        );
        for quad in quads {
            self.store.remove(&quad)?;
        }
        Ok(())
    }

    /// A person with no name, no data and no links is not useful. We remove it.
    /// Such persons come from links, for example the father with no name of a grandfather.
    pub(super) fn remove_empty_persons(&self) -> Result<()> {
        loop {
            let empty: Vec<NamedNode> = self
                .subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
                .into_iter()
                .filter(|p| {
                    let own = self
                        .store
                        .quads_for_pattern(Some(p.into()), None, None, Some(GraphNameRef::DefaultGraph))
                        .filter_map(|q| q.ok())
                        .all(|q| {
                            q.predicate.as_str() == rdf::TYPE.as_str() || q.predicate.as_str() == kg("gender").as_str()
                        });
                    let as_object: Term = p.clone().into();
                    let linked = self
                        .store
                        .quads_for_pattern(None, None, Some((&as_object).into()), Some(GraphNameRef::DefaultGraph))
                        .next()
                        .is_some();
                    own && !linked
                })
                .collect();
            if empty.is_empty() {
                return Ok(());
            }
            for node in empty {
                self.remove_node(&node)?;
            }
        }
    }

    // ----- Merge -----

    /// All persons, with their relations to the students, for example (father, "Ana").
    /// A student has no relation to itself in the list. Sorted by name.
    pub fn people_with_roles(&self) -> Result<Vec<PersonWithRoles>> {
        let mut people: Vec<PersonWithRoles> = self
            .subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
            .iter()
            .filter_map(|n| self.read_person(n))
            .map(|p| (p, Vec::new()))
            .collect();
        for student in self.students()? {
            for r in self.relatives(&student.id)? {
                if let Some((_, roles)) = people.iter_mut().find(|(p, _)| p.id == r.person.id) {
                    roles.push((r.relation, student.display_name()));
                }
            }
        }
        people.sort_by_key(|(p, _)| (p.display_name().to_lowercase(), p.id.clone()));
        Ok(people)
    }

    /// All the persons with this first name. We ignore case and accents.
    pub fn persons_named(&self, name: &str) -> Vec<Person> {
        let wanted = normalize(name);
        self.subjects(&rdf::TYPE.into_owned(), &kg("Person").into())
            .iter()
            .filter_map(|n| self.read_person(n))
            .filter(|p| p.name.as_deref().is_some_and(|n| normalize(n) == wanted))
            .collect()
    }
}
