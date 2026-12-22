//! The people page, the cards of the person page and the Wikidata picker.

use super::*;
use crate::graph::{Course, Person, PersonWithRoles};
use crate::relation::Gender;
use crate::wikidata::{Candidate, Place};

/// One row of the people page.
pub struct PersonRow {
    pub person: Person,
    pub roles: Vec<(crate::relation::Relation, String)>,
    pub courses: Vec<Course>,
    pub teaches: Vec<Course>,
}

/// The name of an item in the language of the page, with a link to Wikidata.
pub(super) fn item_text(lang: Lang, item: &Place) -> String {
    let name = esc(&item.display_name_in(lang));
    match item.qid() {
        Some(qid) => {
            format!(r#"{name} <a class="src" href="https://www.wikidata.org/wiki/{qid}" target="_blank">{qid}</a>"#)
        }
        None => name,
    }
}

pub(super) fn course_links(courses: &[Course]) -> String {
    courses
        .iter()
        .map(|c| format!(r#"<a href="/courses/{}">{}</a>"#, c.id, esc(&c.name)))
        .collect::<Vec<_>>()
        .join(", ")
}

pub(super) fn gender_options(lang: Lang, selected: Option<Gender>) -> String {
    let option = |value: &str, label: &str, on: bool| {
        format!(
            r#"<option value="{value}"{}>{}</option>"#,
            if on { " selected" } else { "" },
            esc(label)
        )
    };
    option("", tr(lang, "Gender: not given"), selected.is_none())
        + &option("female", tr(lang, "Female"), selected == Some(Gender::Female))
        + &option("male", tr(lang, "Male"), selected == Some(Gender::Male))
}

pub(super) fn course_options(lang: Lang, courses: &[Course], first: &str, selected: &str) -> String {
    let mut out = format!(r#"<option value="">{}</option>"#, esc(&tr_dynamic(lang, first)));
    for c in courses {
        out += &format!(
            r#"<option value="{id}"{sel}>{name}</option>"#,
            id = c.id,
            sel = if c.id == selected { " selected" } else { "" },
            name = esc(&c.name)
        );
    }
    out
}

pub(super) fn people_options(lang: Lang, people: &[PersonWithRoles], skip: &[&str]) -> String {
    people
        .iter()
        .filter(|(p, _)| !skip.contains(&p.id.as_str()))
        .map(|(p, roles)| {
            format!(
                r#"<option value="{}">{}</option>"#,
                p.id,
                esc(&person_with_roles(lang, p, roles))
            )
        })
        .collect()
}

pub fn people(lang: Lang, rows: &[PersonRow], all_courses: &[Course], filter: &str) -> String {
    let t = |s: &'static str| tr(lang, s);
    let mut body = String::new();
    for row in rows {
        let p = &row.person;
        let roles = person_with_roles(lang, p, &row.roles);
        let roles = roles.split_once(": ").map(|(_, r)| r.to_string()).unwrap_or_default();
        let mut courses = course_links(&row.courses);
        if !row.teaches.is_empty() {
            courses += &format!(
                r#" <span class="muted">{}: {}</span>"#,
                t("teaches"),
                course_links(&row.teaches)
            );
        }
        body += &format!(
            r#"<tr><td><a href="/people/{id}">{name}</a></td><td>{gender}</td><td>{courses}</td><td>{occupations}</td><td>{place}</td><td class="muted">{roles}</td></tr>"#,
            id = p.id,
            name = esc(&tr_dynamic(lang, &p.display_name())),
            gender = match p.gender {
                Some(Gender::Female) => t("Female"),
                Some(Gender::Male) => t("Male"),
                None => "",
            },
            occupations = p
                .occupations
                .iter()
                .map(|o| item_text(lang, o))
                .collect::<Vec<_>>()
                .join(", "),
            place = p
                .birth_place
                .as_ref()
                .map(|b| esc(&b.display_name_in(lang)))
                .unwrap_or_default(),
            roles = esc(&roles),
        );
    }
    if rows.is_empty() {
        body = format!(
            r#"<tr><td colspan="6" class="muted">{}</td></tr>"#,
            t("There are no people. Add a person below, or import the students of a course.")
        );
    }
    page(
        lang,
        t("People"),
        &format!(
            r#"<h1>{people}</h1>
<form class="row" method="get" action="/people"><select name="course" onchange="this.form.submit()">{filter}</select><noscript><button>{show}</button></noscript></form>
<div class="card scroll"><table><tr><th>{first}</th><th>{gender}</th><th>{courses}</th><th>{occupation}</th><th>{birth}</th><th>{family}</th></tr>{body}</table></div>
<div class="card"><h2>{add_person}</h2>
<form class="row" method="post" action="/people">
<input name="name" placeholder="{first}" required>
<select name="gender">{genders}</select>
<select name="course">{course_list}</select>
<button>{add}</button></form>
<p class="muted">{note}</p>
<p class="muted">{import_note} <a href="/courses">{courses}</a></p></div>"#,
            people = t("People"),
            filter = course_options(lang, all_courses, "All people", filter),
            show = t("Show"),
            first = t("First name"),
            gender = t("Gender"),
            courses = t("Courses"),
            occupation = t("Occupation"),
            birth = t("Birth place"),
            family = t("Family"),
            add_person = t("Add a person"),
            genders = gender_options(lang, None),
            course_list = course_options(lang, all_courses, "No course", ""),
            add = t("Add"),
            note = t(
                "Write only the first name. A person in a course is a student. The family, the occupation and the birth place go on the page of the person."
            ),
            import_note = t("To import the students of a course from a CSV table, open the course."),
        ),
    )
}

/// The cards about a person: gender, occupations and courses. The person page shows them.
pub fn person_cards(lang: Lang, person: &Person, courses: &[Course], teaches: &[Course], all: &[Course]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let id = &person.id;
    let occupations: String = person
        .occupations
        .iter()
        .map(|o| {
            format!(
                r#"<li>{text} <form class="inline" method="post" action="/people/{id}/occupation/remove"><input type="hidden" name="iri" value="{iri}"><button class="plain">{remove}</button></form></li>"#,
                text = item_text(lang, o),
                iri = esc(&o.iri),
                remove = t("Remove"),
            )
        })
        .collect();
    let enrolled: String = courses
        .iter()
        .map(|c| {
            format!(
                r#"<li><a href="/courses/{cid}">{name}</a> <form class="inline" method="post" action="/people/{id}/courses/{cid}/remove"><button class="plain">{remove}</button></form></li>"#,
                cid = c.id,
                name = esc(&c.name),
                remove = t("Remove from the course"),
            )
        })
        .collect();
    let others: Vec<Course> = all
        .iter()
        .filter(|c| !courses.iter().any(|e| e.id == c.id))
        .cloned()
        .collect();
    let enroll = if others.is_empty() {
        format!(
            r#"<p class="muted">{} <a href="/courses">{}</a></p>"#,
            t("There is no other course."),
            t("Courses")
        )
    } else {
        format!(
            r#"<form class="row" method="post" action="/people/{id}/courses"><select name="course" required>{options}</select><button>{enroll}</button></form>"#,
            options = course_options(lang, &others, "Choose a course", ""),
            enroll = t("Enroll"),
        )
    };
    let teaches = if teaches.is_empty() {
        String::new()
    } else {
        format!("<p>{}: {}</p>", t("Teaches"), course_links(teaches))
    };
    format!(
        r#"<div class="card"><h2>{about}</h2>
<form class="row" method="post" action="/people/{id}/gender"><select name="gender">{genders}</select><button class="plain">{save}</button></form>
<p>{occupation_t}:</p><ul>{occupations}</ul>
<p><a href="/people/{id}/occupation">{add_occupation}</a> <span class="muted">{optional}</span></p></div>
<div class="card"><h2>{courses_t}</h2>
<ul>{enrolled}</ul>{none}{enroll}{teaches}</div>"#,
        about = t("About this person"),
        genders = gender_options(lang, person.gender),
        save = t("Save"),
        occupation_t = t("Occupation"),
        add_occupation = t("Add an occupation (Wikidata)"),
        optional = t("(optional)"),
        courses_t = t("Courses"),
        none = if courses.is_empty() {
            format!(
                r#"<p class="muted">{}</p>"#,
                t("This person is not enrolled in a course.")
            )
        } else {
            String::new()
        },
    )
}

/// A page to search an item in Wikidata, with autocomplete.
pub struct Picker {
    pub title: String,
    /// The page to go back to.
    pub back: String,
    /// The search (GET) and the choice (POST) go to this address.
    pub action: String,
    /// The kind of suggestions: `occupation`, `item` or `place`.
    pub kind: &'static str,
    pub placeholder: &'static str,
    pub hint: &'static str,
    pub none_found: &'static str,
    pub use_it: &'static str,
}

pub fn picker(lang: Lang, spec: &Picker, query: &str, found: Option<Result<&[Candidate], &str>>) -> String {
    let t = |s: &'static str| tr(lang, s);
    let action = &spec.action;
    let mut results = String::new();
    match found {
        None => {}
        Some(Err(message)) => results += &format!(r#"<p class="error">{}</p>"#, esc(&tr_dynamic(lang, message))),
        Some(Ok([])) => results += &format!("<p>{}</p>", spec.none_found),
        Some(Ok(candidates)) => {
            results += &format!(r#"<form method="post" action="{action}">"#);
            for (i, c) in candidates.iter().enumerate() {
                results += &format!(
                    r#"<p><label><input type="radio" name="qid" value="{qid}" {checked}> <b>{label}</b> <span class="muted">{desc}</span> <a href="https://www.wikidata.org/wiki/{qid}" target="_blank">{qid}</a></label></p>"#,
                    qid = esc(&c.qid),
                    checked = if i == 0 { "checked" } else { "" },
                    label = esc(&c.label),
                    desc = esc(&c.description),
                );
            }
            results += &format!("<button>{}</button></form>", spec.use_it);
        }
    }
    let keep_text = if query.is_empty() {
        String::new()
    } else {
        format!(
            r#"<div class="card"><form method="post" action="{action}"><input type="hidden" name="local" value="{q}"><button class="plain">{keep}</button></form></div>"#,
            q = esc(query),
            keep = esc(&trf(
                lang,
                "Keep '{q}' as text only (no Wikidata link)",
                &[("q", query)]
            )),
        )
    };
    page(
        lang,
        &spec.title,
        &format!(
            r#"<p><a href="{back}">&larr; {back_l}</a></p>
<h1>{title}</h1>
<div class="card"><form class="row" method="get" action="{action}">
<input name="q" id="pickInput" value="{q}" placeholder="{placeholder}" autocomplete="off" autofocus> <button>{search}</button></form>
<ul class="suggest" id="suggest" aria-live="polite"></ul>
<form method="post" action="{action}" id="pick"><input type="hidden" name="qid" id="pickQid"></form>
<p class="muted">{hint}</p>
{results}</div>
{keep_text}
<script>
(function () {{
  var input = document.getElementById('pickInput'), list = document.getElementById('suggest'), timer = null, last = '', seen = {{}};
  function show(items) {{
    list.innerHTML = '';
    items.forEach(function (c) {{
      var li = document.createElement('li'), b = document.createElement('button'), d = document.createElement('span');
      b.type = 'button';
      b.textContent = c.label + ' ';
      d.className = 'muted'; d.textContent = (c.description || '') + ' · ' + c.qid;
      b.appendChild(d);
      b.onclick = function () {{ document.getElementById('pickQid').value = c.qid; document.getElementById('pick').submit(); }};
      li.appendChild(b); list.appendChild(li);
    }});
  }}
  input.addEventListener('input', function () {{
    clearTimeout(timer);
    var text = input.value.trim();
    if (text.length < 2) {{ show([]); return; }}
    // Wait until the user stops typing. Do not ask Wikidata twice for the same text.
    timer = setTimeout(function () {{
      last = text;
      var key = text.toLowerCase();
      if (seen[key]) {{ show(seen[key]); return; }}
      fetch('/suggest/{kind}?lang={code}&q=' + encodeURIComponent(text))
        .then(function (r) {{ return r.ok ? r.json() : []; }})
        .then(function (items) {{ seen[key] = items; if (text === last) {{ show(items); }} }})
        .catch(function () {{ show([]); }});
    }}, 500);
  }});
}})();
</script>"#,
            back = esc(&spec.back),
            back_l = t("Back"),
            title = esc(&spec.title),
            q = esc(query),
            placeholder = spec.placeholder,
            search = t("Search in Wikidata"),
            hint = spec.hint,
            kind = spec.kind,
            code = lang.code(),
        ),
    )
}
