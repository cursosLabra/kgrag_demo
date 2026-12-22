//! The family relations that a student can add.
//!
//! All relations are from the point of view of the student.
//! The graph stores only three basic links:
//! `kg:hasParent`, `kg:hasSibling` and `kg:gender`.
//! All other relations come from these links.

use crate::i18n::Lang;
use std::fmt;

/// The gender of a person.
/// We need it to tell "father" from "mother".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gender {
    Male,
    Female,
}

impl Gender {
    /// The text that we store in the graph.
    pub fn as_str(self) -> &'static str {
        match self {
            Gender::Male => "male",
            Gender::Female => "female",
        }
    }

    /// Read a gender from the text in the graph.
    pub fn parse(text: &str) -> Option<Gender> {
        match text {
            "male" => Some(Gender::Male),
            "female" => Some(Gender::Female),
            _ => None,
        }
    }
}

/// The side of the family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// The family of the father.
    Father,
    /// The family of the mother.
    Mother,
}

impl Side {
    /// The gender of the parent on this side.
    pub fn parent_gender(self) -> Gender {
        match self {
            Side::Father => Gender::Male,
            Side::Mother => Gender::Female,
        }
    }

    /// The side that a parent with this gender gives.
    pub fn of_parent(gender: Gender) -> Side {
        match gender {
            Gender::Male => Side::Father,
            Gender::Female => Side::Mother,
        }
    }
}

/// The type of link from the student to the relative.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Parent,
    Sibling,
    Child,
    /// A parent of a parent.
    Grandparent(Side),
    /// A sibling of a parent.
    ParentSibling(Side),
}

/// A family relation from the point of view of a student.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relation {
    pub kind: Kind,
    pub gender: Gender,
}

impl Relation {
    pub const fn new(kind: Kind, gender: Gender) -> Self {
        Relation { kind, gender }
    }

    /// All the relations, in the order for the web form.
    pub fn all() -> Vec<Relation> {
        use Gender::*;
        use Kind::*;
        let mut list = Vec::new();
        for kind in [
            Parent,
            Sibling,
            Child,
            Grandparent(Side::Father),
            Grandparent(Side::Mother),
            ParentSibling(Side::Father),
            ParentSibling(Side::Mother),
        ] {
            list.push(Relation::new(kind, Male));
            list.push(Relation::new(kind, Female));
        }
        list
    }

    /// A short text key for web forms, for example `grandmother-mother-side`.
    pub fn key(self) -> String {
        self.label()
            .to_lowercase()
            .replace(" (", "-")
            .replace(')', "")
            .replace(' ', "-")
    }

    /// Find the relation that has this key.
    pub fn from_key(key: &str) -> Option<Relation> {
        Relation::all().into_iter().find(|r| r.key() == key)
    }

    /// The English name of the relation.
    pub fn label(self) -> String {
        self.label_in(Lang::En)
    }

    /// The name of the relation for people, in a language.
    pub fn label_in(self, lang: Lang) -> String {
        use Gender::*;
        use Kind::*;
        if lang == Lang::Es {
            let base = match (self.kind, self.gender) {
                (Parent, Male) => "Padre",
                (Parent, Female) => "Madre",
                (Sibling, Male) => "Hermano",
                (Sibling, Female) => "Hermana",
                (Child, Male) => "Hijo",
                (Child, Female) => "Hija",
                (Grandparent(_), Male) => "Abuelo",
                (Grandparent(_), Female) => "Abuela",
                (ParentSibling(_), Male) => "Tío",
                (ParentSibling(_), Female) => "Tía",
            };
            return match self.kind {
                Grandparent(side) | ParentSibling(side) => {
                    let side = match side {
                        Side::Father => "lado del padre",
                        Side::Mother => "lado de la madre",
                    };
                    format!("{base} ({side})")
                }
                _ => base.to_string(),
            };
        }
        let base = match (self.kind, self.gender) {
            (Parent, Male) => "Father",
            (Parent, Female) => "Mother",
            (Sibling, Male) => "Brother",
            (Sibling, Female) => "Sister",
            (Child, Male) => "Son",
            (Child, Female) => "Daughter",
            (Grandparent(_), Male) => "Grandfather",
            (Grandparent(_), Female) => "Grandmother",
            (ParentSibling(_), Male) => "Uncle",
            (ParentSibling(_), Female) => "Aunt",
        };
        match self.kind {
            Grandparent(side) | ParentSibling(side) => {
                let side = match side {
                    Side::Father => "father side",
                    Side::Mother => "mother side",
                };
                format!("{base} ({side})")
            }
            _ => base.to_string(),
        }
    }
}

impl fmt::Display for Relation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_are_fourteen_relations() {
        assert_eq!(Relation::all().len(), 14);
    }

    #[test]
    fn labels_are_simple_english() {
        let father = Relation::new(Kind::Parent, Gender::Male);
        assert_eq!(father.label(), "Father");
        let grandma = Relation::new(Kind::Grandparent(Side::Mother), Gender::Female);
        assert_eq!(grandma.label(), "Grandmother (mother side)");
    }

    #[test]
    fn keys_are_simple_and_unique() {
        let aunt = Relation::new(Kind::ParentSibling(Side::Father), Gender::Female);
        assert_eq!(aunt.key(), "aunt-father-side");
        let mut keys: Vec<String> = Relation::all().iter().map(|r| r.key()).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), 14);
    }

    #[test]
    fn a_key_gives_back_the_same_relation() {
        for relation in Relation::all() {
            assert_eq!(Relation::from_key(&relation.key()), Some(relation));
        }
        assert_eq!(Relation::from_key("cousin"), None);
    }

    #[test]
    fn gender_text_goes_both_ways() {
        assert_eq!(Gender::parse(Gender::Male.as_str()), Some(Gender::Male));
        assert_eq!(Gender::parse("female"), Some(Gender::Female));
        assert_eq!(Gender::parse("other"), None);
    }

    #[test]
    fn the_side_comes_from_the_parent_gender() {
        assert_eq!(Side::of_parent(Gender::Female), Side::Mother);
        assert_eq!(Side::Father.parent_gender(), Gender::Male);
    }

    #[test]
    fn relations_have_spanish_names() {
        let r = Relation::from_key("grandmother-mother-side").unwrap();
        assert_eq!(r.label_in(Lang::Es), "Abuela (lado de la madre)");
        assert_eq!(r.label_in(Lang::En), "Grandmother (mother side)");
        assert_eq!(
            Relation::from_key("uncle-father-side").unwrap().label_in(Lang::Es),
            "Tío (lado del padre)"
        );
    }
}
