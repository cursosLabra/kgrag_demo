//! The person page, the merge pages and the list of the people with their roles.

use super::*;

pub fn birth_place_text(lang: Lang, person: &Person) -> String {
    match &person.birth_place {
        Some(place) => esc(&place.display_name_in(lang)),
        None => format!(r#"<span class="muted">{}</span>"#, tr(lang, "not given")),
    }
}

/// How we show a person in a list: the name and the relations to the students.
/// For example: "Juan: father of Ana, father of Luis".
pub fn person_with_roles(lang: Lang, person: &Person, roles: &[(Relation, String)]) -> String {
    let name = person.name.clone().unwrap_or_else(|| tr(lang, "(no name)").to_string());
    let mut parts: Vec<String> = Vec::new();
    if person.is_student {
        parts.push(tr(lang, "student").to_string());
    }
    for (relation, student) in roles {
        parts.push(trf(
            lang,
            "{relation} of {student}",
            &[
                ("relation", &relation.label_in(lang).to_lowercase()),
                ("student", student),
            ],
        ));
    }
    if parts.is_empty() {
        name
    } else {
        format!("{name}: {}", parts.join(", "))
    }
}

/// The card to merge this person with another person of the graph.
pub(super) fn same_person_card(lang: Lang, person: &Person, people: &[PersonWithRoles]) -> String {
    let t = |s: &'static str| tr(lang, s);
    // A person with another gender cannot be the same person.
    let options: String = people
        .iter()
        .filter(|(p, _)| p.id != person.id)
        .filter(|(p, _)| p.gender.is_none() || person.gender.is_none() || p.gender == person.gender)
        .map(|(p, roles)| {
            format!(
                r#"<option value="{}">{}</option>"#,
                p.id,
                esc(&person_with_roles(lang, p, roles))
            )
        })
        .collect();
    let form = if options.is_empty() {
        format!(
            r#"<p class="muted">{}</p>"#,
            t("No other person can be the same person.")
        )
    } else {
        // No person is chosen at the start. The button shows a preview first. It does not merge.
        format!(
            r#"<form class="row" method="get" action="/people/{id}/merge">
<select name="other" required><option value="">{choose}</option>{options}</select><button>{preview}</button></form>"#,
            id = person.id,
            choose = t("Choose a person"),
            preview = t("See what changes"),
        )
    };
    let warning = if person.is_student {
        format!(
            r#"<p><strong>{}</strong></p>"#,
            esc(&trf(
                lang,
                "This card merges the student {name}. To join two parents, open the page of one parent.",
                &[("name", &person.display_name())]
            ))
        )
    } else {
        String::new()
    };
    format!(
        r#"<div class="card"><h2>{title}</h2><p class="muted">{help}</p>{warning}{form}</div>"#,
        title = t("Same person"),
        help = t(
            "Is this person also in the graph a second time? For example, two students have the same father. Choose the other entry and merge. This person keeps its values. The other entry adds the values that this person does not have, and all its family links."
        ),
    )
}

/// The page before a merge: what will change. The user confirms or cancels.
pub fn merge_preview(lang: Lang, person: &Person, other: &Person, preview: &MergePreview) -> String {
    let t = |s: &'static str| tr(lang, s);
    let list = |items: &[String]| -> String {
        if items.is_empty() {
            format!(r#"<p class="muted">{}</p>"#, t("Nothing."))
        } else {
            let li: String = items
                .iter()
                .map(|i| format!("<li><code>{}</code></li>", esc(i)))
                .collect();
            format!("<ul>{li}</ul>")
        }
    };
    let merges: Vec<String> = preview
        .report
        .merged
        .iter()
        .map(|(keep, removed)| {
            trf(
                lang,
                "{removed} is now the same node as {kept}.",
                &[
                    ("removed", &format!("person:{removed}")),
                    ("kept", &format!("person:{keep}")),
                ],
            )
        })
        .collect();
    let dropped: Vec<String> = preview
        .report
        .dropped
        .iter()
        .map(|(id, property, value)| format!("person:{id} kg:{property} {value}"))
        .collect();
    let warning = if preview.students.len() >= 2 {
        format!(
            r#"<p class="error"><strong>{}</strong></p>"#,
            esc(&trf(
                lang,
                "Warning: this merge joins the students {names} into one student. Their families also merge. Is this what you want?",
                &[("names", &preview.students.join(", "))]
            ))
        )
    } else {
        String::new()
    };
    page(
        lang,
        t("Same person"),
        &format!(
            r#"<h1>{title}</h1>
<p>{question}</p>
{warning}
<div class="card"><h2>{merges_t}</h2>{merges}</div>
<div class="card"><h2>{dropped_t}</h2>{dropped}</div>
<div class="card"><h2>{removed_t}</h2>{removed}</div>
<div class="card"><h2>{added_t}</h2>{added}</div>
<div class="card"><h2>{inferred_t}</h2>{inferred}</div>
<div class="card"><h2>{lost_t}</h2>{lost}</div>
<form class="row" method="post" action="/people/{id}/merge"><input type="hidden" name="other" value="{other}">
<button>{confirm}</button> <a href="/people/{id}">{cancel}</a></form>"#,
            title = t("Same person"),
            question = esc(&trf(
                lang,
                "Merge {other} into {person}? Nothing changed yet. Check the changes below.",
                &[("other", &other.display_name()), ("person", &person.display_name())]
            )),
            merges_t = t("The persons that become one"),
            merges = list(&merges),
            dropped_t = t("The values that go away"),
            dropped = list(&dropped),
            removed_t = t("The stored facts that go away"),
            removed = list(&preview.removed),
            added_t = t("The new stored facts"),
            added = list(&preview.added),
            inferred_t = t("The new inferred relations"),
            inferred = list(&preview.new_inferred),
            lost_t = t("The inferred relations that go away"),
            lost = list(&preview.lost_inferred),
            id = person.id,
            other = other.id,
            confirm = t("Confirm the merge"),
            cancel = t("Cancel"),
        ),
    )
}

/// The page after a merge: what the graph did.
pub fn merged(lang: Lang, report: &MergeReport, people: &[PersonWithRoles]) -> String {
    let t = |s: &'static str| tr(lang, s);
    let shown = |id: &str| -> String {
        people
            .iter()
            .find(|(p, _)| p.id == id)
            .map(|(p, roles)| person_with_roles(lang, p, roles))
            .unwrap_or_else(|| id.to_string())
    };
    let merges: String = report
        .merged
        .iter()
        .map(|(keep, removed)| {
            format!(
                "<li>{}</li>",
                esc(&trf(
                    lang,
                    "{removed} is now the same node as {kept}.",
                    &[
                        ("removed", &format!("person:{removed}")),
                        ("kept", &format!("person:{keep}"))
                    ]
                ))
            )
        })
        .collect();
    let dropped = if report.dropped.is_empty() {
        String::new()
    } else {
        let items: String = report
            .dropped
            .iter()
            .map(|(id, property, value)| {
                format!(
                    "<li>{}</li>",
                    esc(&trf(
                        lang,
                        "We did not keep the value {value} of kg:{property} of person:{id}.",
                        &[("value", value), ("property", property), ("id", id)]
                    ))
                )
            })
            .collect();
        format!(
            r#"<p>{}</p><ul>{items}</ul>"#,
            t("The two persons had different values. We kept the values of the person that stays:")
        )
    };
    page(
        lang,
        t("Same person"),
        &format!(
            r#"<h1>{title}</h1><div class="card"><p>{done}</p><ul>{merges}</ul>{dropped}
<p class="muted">{rules}</p>
<p><a href="/people/{id}">{open}</a> · <a href="/people/{id}/graph">{see_graph}</a></p></div>"#,
            title = t("Same person"),
            done = t("The graph merged these persons:"),
            rules = t(
                "The family rules ran again. They infer the new relations, for example: two students with the same father are siblings."
            ),
            id = report.kept,
            open = esc(&trf(
                lang,
                "Open the page of {person}",
                &[("person", &shown(&report.kept))]
            )),
            see_graph = t("See the family graph (rudof)"),
        ),
    )
}

/// The page of one student, with the family.
/// The page of a person: a student or a relative.
/// Each relative has a link to its own page. There you can add its family,
/// for example the father of the father.
pub fn person(lang: Lang, person: &Person, relatives: &[Relative], people: &[PersonWithRoles], cards: &str) -> String {
    let t = |s: &'static str| tr(lang, s);
    let back = &person.id;
    let mut rows = String::new();
    for r in relatives {
        let p = &r.person;
        let student_mark = if p.is_student {
            format!(r#" <span class="muted">({})</span>"#, t("student"))
        } else {
            String::new()
        };
        rows += &format!(
            r#"<tr><td><a href="/people/{id}" title="{open_title}">{relation}</a>{student_mark}</td>
<td><form class="inline" method="post" action="/people/{id}/name"><input type="hidden" name="back" value="{back}">
<input name="name" value="{name}" placeholder="{no_name}" size="10"> <button class="plain">{save}</button></form></td>
<td>{place} <a href="/people/{id}/birthplace?back={back}">{change}</a></td>
<td><a href="/people/{id}">{family_of}</a></td>
<td><form class="inline" method="post" action="/people/{id}/delete" onsubmit="return confirm('{confirm}')">
<input type="hidden" name="back" value="{back}"><button class="danger">{remove}</button></form></td></tr>"#,
            relation = esc(&r.relation.label_in(lang)),
            id = p.id,
            name = esc(p.name.as_deref().unwrap_or("")),
            place = birth_place_text(lang, p),
            no_name = t("(no name)"),
            save = t("Save"),
            change = t("change"),
            open_title = t("Open the page of this person"),
            family_of = t("Family of this person"),
            confirm = t("Remove this person?"),
            remove = t("Remove"),
        );
    }
    if relatives.is_empty() {
        rows = format!(
            r#"<tr><td colspan="5" class="muted">{}</td></tr>"#,
            t("No family data. This is fine.")
        );
    }
    let mut options = String::new();
    for relation in Relation::all() {
        options += &format!(
            r#"<option value="{}">{}</option>"#,
            relation.key(),
            esc(&relation.label_in(lang))
        );
    }
    let name = esc(&person.display_name());
    let base = if person.is_student { "students" } else { "people" };
    let title_note = if person.is_student {
        format!(r#" <span class="muted">({})</span>"#, t("student"))
    } else {
        String::new()
    };
    let intro = format!(
        r#"<p class="muted">{}</p>"#,
        t("The relations below are from the point of view of this person.")
    );
    // After we remove a person, we go to the page of the first relative.
    let next = relatives.first().map(|r| r.person.id.as_str()).unwrap_or("");
    let remove_card = format!(
        r#"<div class="card"><h2>{remove}</h2>
<form class="row" method="post" action="/people/{id}/delete" onsubmit="return confirm('{confirm}')">
<input type="hidden" name="back" value="{next}"><button class="danger">{remove_one}</button></form>
<form class="row" method="post" action="/people/{id}/delete" onsubmit="return confirm('{confirm_all}')">
<input type="hidden" name="back" value=""><input type="hidden" name="family" value="on"><button class="danger">{remove_all}</button></form>
<p class="muted">{remove_note}</p></div>"#,
        id = person.id,
        remove = t("Remove"),
        confirm = t("Remove this person?"),
        remove_one = t("Remove only this person"),
        confirm_all = t("Remove this person and the family data?"),
        remove_all = t("Remove this person and the family data"),
        remove_note = t(
            "The second button also removes the relatives of this person. It does not remove relatives that are students or teachers: they have their own data."
        ),
    );
    page(
        lang,
        &person.display_name(),
        &format!(
            r#"<p><a href="/people">&larr; {all}</a></p>
<h1>{name}{title_note}</h1>
{intro}
<p><a href="/{base}/{id}/graph">{see_graph}</a></p>
<div class="card"><p>{birth}: {place} <a href="/people/{id}/birthplace?back={id}">{change}</a></p>
<form class="row" method="post" action="/people/{id}/name"><input type="hidden" name="back" value="{id}">
<label>{first} <input name="name" value="{name}" size="12"></label><button class="plain">{save}</button></form></div>
{cards}
<div class="card"><h2>{family}</h2>
<p class="muted">{voluntary}</p>
<div class="scroll"><table><tr><th>{relation}</th><th>{first}</th><th>{birth}</th><th></th><th></th></tr>{rows}</table></div>
<p class="muted">{navigate}</p></div>
<div class="card"><h2>{add_relative}</h2>
<form class="row" method="post" action="/{base}/{id}/relatives">
<select name="relation">{options}</select>
<select name="existing" onchange="this.form.name.disabled = this.value !== ''"><option value="">{new_person}</option>{existing}</select>
<input name="name" placeholder="{first_optional}">
<button>{add}</button></form>
<p class="muted">{existing_note}</p>
<p class="muted">{side_note}</p></div>
{same_card}
{remove_card}"#,
            same_card = same_person_card(lang, person, people),
            id = person.id,
            place = birth_place_text(lang, person),
            all = t("All people"),
            see_graph = t("See the family graph (rudof)"),
            birth = t("Birth place"),
            change = t("change"),
            first = t("First name"),
            save = t("Save"),
            family = t("Family"),
            voluntary = t("All family data is voluntary. Add only what the person wants to share."),
            relation = t("Relation"),
            navigate = t(
                "Click a relation to open the page of that person. There you can add its family, for example the father of the father."
            ),
            add_relative = t("Add a relative"),
            new_person = t("A new person"),
            existing = people
                .iter()
                .filter(|(p, _)| p.id != person.id)
                .map(|(p, roles)| format!(
                    r#"<option value="{}">{}</option>"#,
                    p.id,
                    esc(&person_with_roles(lang, p, roles))
                ))
                .collect::<String>(),
            existing_note = t(
                "Is the relative already in the graph? For example, the father of another student, or a teacher. Choose this person in the list. Then the graph does not have the same person two times."
            ),
            first_optional = t("First name (optional)"),
            add = t("Add"),
            side_note = t(
                "If you add a grandparent, uncle or aunt, we also add the parent on that side. The parent can have no name."
            ),
        ),
    )
}
