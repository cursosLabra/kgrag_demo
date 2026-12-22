//! The courses page, the course page and the CSV import page.

use super::*;
use crate::graph::{Course, Person, PersonWithRoles};
use crate::roster::RosterRow;
use crate::wikidata::Place;

pub fn courses(lang: Lang, list: &[Course]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut rows = String::new();
    for c in list {
        rows += &format!(
            r#"<tr><td><a href="/courses/{id}">{name}</a></td><td>{year}</td><td>{institution}</td><td>{location}</td><td>{teacher}</td><td class="num">{n}</td></tr>"#,
            id = c.id,
            name = esc(&c.name),
            year = esc(c.year.as_deref().unwrap_or("")),
            institution = c.institution.as_ref().map(|i| item_text(lang, i)).unwrap_or_default(),
            location = c
                .location
                .as_ref()
                .map(|l| esc(&l.display_name_in(lang)))
                .unwrap_or_default(),
            teacher = c
                .teacher
                .as_ref()
                .map(|p| format!(r#"<a href="/people/{}">{}</a>"#, p.id, esc(&p.display_name())))
                .unwrap_or_default(),
            n = c.students,
        );
    }
    if list.is_empty() {
        rows = format!(
            r#"<tr><td colspan="6" class="muted">{}</td></tr>"#,
            t("There are no courses.")
        );
    }
    page(
        lang,
        t("Courses"),
        &format!(
            r#"<h1>{courses}</h1>
<div class="card scroll"><table><tr><th>{course}</th><th>{year}</th><th>{institution}</th><th>{location}</th><th>{teacher}</th><th>{students}</th></tr>{rows}</table></div>
<div class="card"><h2>{add_course}</h2>
<form class="row" method="post" action="/courses"><input name="name" placeholder="{course_name}" required><button>{add}</button></form></div>"#,
            courses = t("Courses"),
            course = t("Course"),
            year = t("Year"),
            institution = t("Institution"),
            location = t("Location"),
            teacher = t("Teacher"),
            students = t("Students"),
            add_course = t("Add a course"),
            course_name = t("Name of the course"),
            add = t("Add"),
        ),
    )
}

pub fn course_html(lang: Lang, course: &Course, students: &[Person], people: &[PersonWithRoles]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let id = &course.id;
    let mut rows = String::new();
    for s in students {
        rows += &format!(
            r#"<tr><td><a href="/people/{pid}">{name}</a></td><td>{place}</td><td>{occupations}</td>
<td><form class="inline" method="post" action="/courses/{id}/students/{pid}/remove"><button class="plain">{remove}</button></form></td></tr>"#,
            pid = s.id,
            name = esc(&s.display_name()),
            place = s
                .birth_place
                .as_ref()
                .map(|b| esc(&b.display_name_in(lang)))
                .unwrap_or_default(),
            occupations = s
                .occupations
                .iter()
                .map(|o| item_text(lang, o))
                .collect::<Vec<_>>()
                .join(", "),
            remove = t("Remove from the course"),
        );
    }
    if students.is_empty() {
        rows = format!(
            r#"<tr><td colspan="4" class="muted">{}</td></tr>"#,
            t("No students yet. Add them below or import a CSV table.")
        );
    }
    let enrolled: Vec<&str> = students.iter().map(|s| s.id.as_str()).collect();
    let item_line = |label: &str, item: &Option<Place>, path: &str| {
        let value = item
            .as_ref()
            .map(|i| item_text(lang, i))
            .unwrap_or_else(|| format!(r#"<span class="muted">{}</span>"#, t("not given")));
        let clear = if item.is_some() {
            format!(
                r#" <form class="inline" method="post" action="/courses/{id}/{path}/clear"><button class="plain">{}</button></form>"#,
                t("Remove")
            )
        } else {
            String::new()
        };
        format!(
            r#"<p>{label}: {value} <a href="/courses/{id}/{path}">{change}</a>{clear}</p>"#,
            change = t("change")
        )
    };
    let teacher = match &course.teacher {
        Some(p) => format!(r#"<a href="/people/{}">{}</a>"#, p.id, esc(&p.display_name())),
        None => format!(r#"<span class="muted">{}</span>"#, t("not given")),
    };
    page(
        lang,
        &course.name,
        &format!(
            r#"<p><a href="/courses">&larr; {all}</a></p>
<h1>{name}</h1>
<div class="card"><h2>{details}</h2>
<form method="post" action="/courses/{id}">
<p class="row"><label>{name_t} <input name="name" value="{name}" required></label>
<label>{year_t} <input name="year" value="{year}" placeholder="2026-2027" size="10"></label></p>
<p><label>{description_t}<br><textarea name="description" rows="2">{description}</textarea></label></p>
<p><button class="plain">{save}</button></p></form>
{institution}{location}
<p>{teacher_t}: {teacher}</p>
<form class="row" method="post" action="/courses/{id}/teacher">
<select name="existing" onchange="this.form.name.disabled = this.value !== ''"><option value="">{new_person}</option>{teachers}</select>
<input name="name" placeholder="{first_optional}"><button class="plain">{set_teacher}</button></form>
<p class="muted">{teacher_note}</p></div>
<div class="card"><h2>{students_t} ({n})</h2>
<p><a href="/people?course={id}">{see_people}</a></p>
<div class="scroll"><table><tr><th>{first}</th><th>{birth}</th><th>{occupation}</th><th></th></tr>{rows}</table></div>
<h3>{add_student}</h3>
<form class="row" method="post" action="/courses/{id}/students">
<select name="existing" onchange="this.form.name.disabled = this.value !== ''"><option value="">{new_person}</option>{candidates}</select>
<input name="name" placeholder="{first}"><button>{add}</button></form></div>
<div class="card"><h2>{import_t}</h2>
<p class="muted">{import_note}</p>
<form method="post" action="/courses/{id}/import">
<p><input type="file" accept=".csv,.tsv,.txt,text/csv" id="csvFile"></p>
<textarea name="csv" id="csvText" rows="6" placeholder="name&#10;Ana&#10;Luis" required></textarea>
<p><button>{check}</button></p></form>
<script>
document.getElementById('csvFile').addEventListener('change', function (e) {{
  var file = e.target.files[0]; if (!file) return;
  var reader = new FileReader();
  reader.onload = function () {{ document.getElementById('csvText').value = reader.result; }};
  reader.readAsText(file);
}});
</script></div>
<div class="card"><h2>{remove_t}</h2>
<form method="post" action="/courses/{id}/delete" onsubmit="return confirm('{confirm}')"><button class="danger">{remove_course}</button></form>
<p class="muted">{remove_note}</p></div>"#,
            all = t("All courses"),
            name = esc(&course.name),
            details = t("Details"),
            name_t = t("Name"),
            year_t = t("Year"),
            year = esc(course.year.as_deref().unwrap_or("")),
            description_t = t("Description"),
            description = esc(course.description.as_deref().unwrap_or("")),
            save = t("Save"),
            institution = item_line(t("Institution"), &course.institution, "institution"),
            location = item_line(t("Location"), &course.location, "location"),
            teacher_t = t("Teacher"),
            new_person = t("A new person"),
            teachers = people_options(lang, people, &[]),
            first_optional = t("First name"),
            set_teacher = t("Set the teacher"),
            teacher_note = t(
                "The teacher is a person of the graph. Choose a person in the list, or write the name of a new person. To remove the teacher, leave both empty."
            ),
            students_t = t("Students"),
            n = students.len(),
            see_people = t("See these students on the People page"),
            first = t("First name"),
            birth = t("Birth place"),
            occupation = t("Occupation"),
            add_student = t("Add a student"),
            candidates = people_options(lang, people, &enrolled),
            add = t("Add"),
            import_t = t("Import students from a CSV table"),
            import_note = t(
                "Choose a CSV file or paste the table. We read the column 'name' or 'nombre', or else the first column. We keep only the first word of each name. The next page shows what changes. Nothing changes before you confirm."
            ),
            check = t("Check the table"),
            remove_t = t("Remove"),
            confirm = t("Remove the course? The persons stay in the graph."),
            remove_course = t("Remove this course"),
            remove_note = t("The persons stay in the graph. They are only not enrolled in this course."),
        ),
    )
}

pub fn import_html(lang: Lang, course: &Course, rows: &[RosterRow], people: &[PersonWithRoles]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut body = String::new();
    let mut new = 0;
    let mut matched = 0;
    for (i, row) in rows.iter().enumerate() {
        let mut options = String::new();
        let selected = |on: bool| if on { " selected" } else { "" };
        if row.in_course.is_some() {
            options += &format!(
                r#"<option value="skip" selected>{}</option>"#,
                t("Already in the course: do nothing")
            );
        } else {
            options += &format!(
                r#"<option value="new" selected>{}</option>"#,
                esc(&trf(lang, "A new person: {name}", &[("name", &row.name)]))
            );
            new += 1;
        }
        for m in &row.matches {
            if Some(&m.id) == row.in_course.as_ref() {
                continue;
            }
            let roles = people
                .iter()
                .find(|(p, _)| p.id == m.id)
                .map(|(_, r)| r.as_slice())
                .unwrap_or(&[]);
            options += &format!(
                r#"<option value="{id}">{text}</option>"#,
                id = m.id,
                text = esc(&trf(
                    lang,
                    "The person of the graph: {person}",
                    &[("person", &format!("{} ({})", person_with_roles(lang, m, roles), m.id))]
                )),
            );
        }
        if row.in_course.is_none() {
            options += &format!(
                r#"<option value="skip"{}>{}</option>"#,
                selected(false),
                t("Do not import")
            );
        }
        if !row.matches.is_empty() && row.in_course.is_none() {
            matched += 1;
        }
        let note = if row.in_course.is_some() {
            t("This name is already in the course.")
        } else if !row.matches.is_empty() {
            t("The graph has a person with this name. Is it the same person?")
        } else {
            ""
        };
        body += &format!(
            r#"<tr><td>{n}</td><td><b>{name}</b><input type="hidden" name="name_{i}" value="{name}"></td><td><select name="choice_{i}">{options}</select></td><td class="muted">{note}</td></tr>"#,
            n = i + 1,
            name = esc(&row.name),
        );
    }
    page(
        lang,
        t("Import students"),
        &format!(
            r#"<p><a href="/courses/{id}">&larr; {back}</a></p>
<h1>{title}</h1>
<p>{summary}</p>
<p class="muted">{same_name}</p>
<form method="post" action="/courses/{id}/import/confirm">
<div class="card scroll"><table><tr><th>#</th><th>{first}</th><th>{what}</th><th></th></tr>{body}</table></div>
<p><button>{confirm}</button> <a href="/courses/{id}">{cancel}</a></p></form>"#,
            id = course.id,
            back = t("Cancel"),
            title = esc(&trf(lang, "Import students into {course}", &[("course", &course.name)])),
            summary = esc(&trf(
                lang,
                "Names in the table: {rows}. New names: {new}. Names that are also in the graph: {matched}. Nothing changed yet.",
                &[
                    ("rows", &rows.len().to_string()),
                    ("new", &new.to_string()),
                    ("matched", &matched.to_string())
                ]
            )),
            same_name = t(
                "Two persons can have the same first name. For a name that is already in the graph, choose the person of the graph only if it is the same person."
            ),
            first = t("First name"),
            what = t("What to do"),
            confirm = t("Import"),
            cancel = t("Cancel"),
        ),
    )
}
