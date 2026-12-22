//! Read the names of the students of a course from a CSV table.
//!
//! A teacher can export the list of a course from a school system and import it here.
//! The rules:
//! - The separator can be a comma, a semicolon or a tab. We use the one in the first line.
//! - If the first line has a column with a known name ("name", "nombre", "first name",
//!   "student", "alumno"...), we use that column and we skip the first line.
//!   Otherwise we use the first column, and the first line is data.
//! - We keep only the first word of each name: the demo keeps only first names.
//!   The other columns (for example, family names or emails) are not read.
//! - Empty rows are skipped.

use crate::graph::{FamilyGraph, Person, normalize};

/// The column names that tell where the first names are. We compare with `normalize`.
const NAME_COLUMNS: [&str; 12] = [
    "first name",
    "firstname",
    "given name",
    "name",
    "nombre",
    "nombre de pila",
    "student",
    "estudiante",
    "alumno",
    "alumna",
    "pupil",
    "participant",
];

/// One name of the table, and the persons of the graph with the same name.
#[derive(Debug, Clone, PartialEq)]
pub struct RosterRow {
    pub name: String,
    /// Persons of the graph with this first name.
    pub matches: Vec<Person>,
    /// One of the matches is already in the course.
    pub in_course: Option<String>,
}

/// Find the first names in a CSV text.
pub fn first_names(csv: &str) -> Vec<String> {
    let text = csv.trim_start_matches('\u{feff}');
    let Some(first_line) = text.lines().find(|l| !l.trim().is_empty()) else {
        return Vec::new();
    };
    let separator = [',', ';', '\t']
        .into_iter()
        .max_by_key(|s| first_line.matches(*s).count())
        .filter(|s| first_line.contains(*s))
        .unwrap_or(',');
    let rows: Vec<Vec<String>> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| split_row(l, separator))
        .collect();
    let header = rows[0]
        .iter()
        .position(|cell| NAME_COLUMNS.contains(&normalize(cell).as_str()));
    let (column, data) = match header {
        Some(column) => (column, &rows[1..]),
        None => (0, &rows[..]),
    };
    data.iter()
        .filter_map(|row| row.get(column))
        .filter_map(|cell| first_word(cell))
        .collect()
}

/// The first word of a name, for example "Ana" from "Ana María".
/// A name with a comma ("García, Ana") has the first name after the comma.
fn first_word(cell: &str) -> Option<String> {
    let cell = cell.rsplit(',').next().unwrap_or(cell);
    cell.split_whitespace().next().map(str::to_string)
}

/// Split one CSV line. A field in double quotes can have the separator and "" for a quote.
fn split_row(line: &str, separator: char) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                cell.push('"');
                chars.next();
            }
            '"' => quoted = !quoted,
            c if c == separator && !quoted => cells.push(std::mem::take(&mut cell).trim().to_string()),
            c => cell.push(c),
        }
    }
    cells.push(cell.trim().to_string());
    cells
}

/// Read the names and find the persons of the graph with the same names.
pub fn preview(graph: &FamilyGraph, course: &str, csv: &str) -> crate::error::Result<Vec<RosterRow>> {
    let enrolled = graph.course_students(course)?;
    Ok(first_names(csv)
        .into_iter()
        .map(|name| {
            let matches = graph.persons_named(&name);
            let in_course = matches
                .iter()
                .find(|m| enrolled.iter().any(|e| e.id == m.id))
                .map(|m| m.id.clone());
            RosterRow {
                name,
                matches,
                in_course,
            }
        })
        .collect())
}

/// What to do with one row of the table.
#[derive(Debug, Clone, PartialEq)]
pub enum Choice {
    /// Add a new person with this name.
    New(String),
    /// Enroll a person that is already in the graph.
    Existing(String),
    /// Do nothing.
    Skip,
}

/// Do the import: add the new persons and enroll all of them in the course.
/// Return the number of persons that are now enrolled because of the import.
pub fn import(graph: &FamilyGraph, course: &str, choices: &[Choice]) -> crate::error::Result<usize> {
    let mut count = 0;
    for choice in choices {
        let id = match choice {
            Choice::New(name) if !name.trim().is_empty() => graph.add_person(Some(name), None)?,
            Choice::Existing(id) => id.clone(),
            _ => continue,
        };
        graph.enroll(&id, course)?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_tells_the_column_of_the_names() {
        let csv = "Apellidos;Nombre;Email\nGarcía López;Ana María;a@x.org\nPérez;Luis;l@x.org\n\n";
        assert_eq!(first_names(csv), ["Ana", "Luis"]);
    }

    #[test]
    fn with_no_header_we_use_the_first_column() {
        assert_eq!(first_names("Ana\nLuis\n"), ["Ana", "Luis"]);
        assert_eq!(first_names("Ana,12\nLuis,13"), ["Ana", "Luis"]);
    }

    #[test]
    fn quotes_tabs_and_family_names_first() {
        let csv = "\u{feff}Student\tGroup\n\"García, Ana\"\tA\n\"Luis \"\"Lucho\"\"\"\tB";
        assert_eq!(first_names(csv), ["Ana", "Luis"]);
    }

    #[test]
    fn the_preview_finds_persons_with_the_same_name() {
        let g = FamilyGraph::in_memory().unwrap();
        let c = g.add_course("Knowledge Graphs").unwrap();
        let ana = g.add_person(Some("Ana"), None).unwrap();
        g.enroll(&ana, &c).unwrap();
        let juan = g.add_person(Some("Juan"), None).unwrap();
        let rows = preview(&g, &c, "name\nAna\nJuan\nEva").unwrap();
        assert_eq!(rows[0].in_course.as_deref(), Some(ana.as_str()));
        assert_eq!(rows[1].matches[0].id, juan);
        assert!(rows[1].in_course.is_none());
        assert!(rows[2].matches.is_empty());
        let n = import(
            &g,
            &c,
            &[Choice::Skip, Choice::Existing(juan.clone()), Choice::New("Eva".into())],
        )
        .unwrap();
        assert_eq!(n, 2);
        let names: Vec<String> = g
            .course_students(&c)
            .unwrap()
            .iter()
            .map(|p| p.display_name())
            .collect();
        assert_eq!(names, ["Ana", "Eva", "Juan"]);
        assert_eq!(g.people().len(), 3);
    }
}
