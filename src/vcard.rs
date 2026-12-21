//! Reads contacts from vCard files (3.0 and 4.0, types also as in 2.1).

use crate::contact::{Contact, FIELDS};

/// One line like `item1.TEL;TYPE="voice,cell":0176`.
struct Property<'a> {
    name: String,
    types: Vec<String>,
    value: &'a str,
}

fn is_name(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
}

fn parse_line(line: &str) -> Option<Property<'_>> {
    // The first colon that is not in quotes
    let mut quoted = false;
    let colon = line.find(|c| {
        quoted ^= c == '"';
        c == ':' && !quoted
    })?;
    let mut params = line[..colon].split(';');
    let name = params.next()?;
    // Apple puts a group like "item1." in front
    let name = match name.split_once('.') {
        Some((group, name)) if is_name(group) => name,
        _ => name,
    };
    if !is_name(name) {
        return None;
    }
    let mut types = Vec::new();
    for param in params {
        match param.split_once('=') {
            // vCard 2.1 writes types without "TYPE="
            None => types.push(param.trim().to_uppercase()),
            Some((key, values)) if key.trim().eq_ignore_ascii_case("TYPE") => {
                let values = values.replace('"', "");
                types.extend(values.split(',').map(|value| value.trim().to_uppercase()));
            }
            Some(_) => {}
        }
    }
    Some(Property {
        name: name.to_uppercase(),
        types,
        value: &line[colon + 1..],
    })
}

/// Split at semicolons that are not escaped, and unescape the parts.
fn split_value(value: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == ';' {
            parts.push(String::new());
            continue;
        }
        let part = parts.last_mut().expect("starts with one part");
        match (c, chars.clone().next()) {
            ('\\', Some(escaped)) => {
                chars.next();
                part.push(if matches!(escaped, 'n' | 'N') {
                    '\n'
                } else {
                    escaped
                });
            }
            _ => part.push(c),
        }
    }
    parts.iter().map(|part| part.trim().to_owned()).collect()
}

fn unescape(value: &str) -> String {
    split_value(value).join(";")
}

/// vCard 4.0 writes numbers as URI, like tel:+49-176-1;ext=5
fn parse_phone(value: &str) -> String {
    let phone = unescape(value);
    match phone.get(..4) {
        Some(scheme) if scheme.eq_ignore_ascii_case("tel:") => {
            phone[4..].split(';').next().unwrap_or_default().to_owned()
        }
        _ => phone,
    }
}

fn parse_card(card: &str) -> Option<Contact> {
    let (mut surname, mut name) = (String::new(), String::new());
    let (mut full_name, mut org) = (String::new(), String::new());
    let mut has_n = false;
    let (mut work, mut cell, mut home) = (Vec::new(), Vec::new(), Vec::new());

    let card = card.replace("\r\n", "\n");
    // Long lines continue on the next line after a space or tab
    let card = card.replace("\n ", "").replace("\n\t", "");
    for property in card.split('\n').filter_map(parse_line) {
        match property.name.as_str() {
            // surname;firstname;additional;prefix;suffix
            "N" => {
                let mut parts = split_value(property.value).into_iter();
                surname = parts.next().unwrap_or_default();
                name = parts.next().unwrap_or_default();
                has_n = true;
            }
            "FN" => full_name = unescape(property.value),
            // company;department
            "ORG" => org = split_value(property.value).swap_remove(0),
            "TEL" => {
                let is = |prefixes: &[&str]| {
                    property
                        .types
                        .iter()
                        .any(|kind| prefixes.iter().any(|prefix| kind.starts_with(prefix)))
                };
                let phones = if is(&["CELL", "MOBILE", "IPHONE"]) {
                    &mut cell
                } else if is(&["WORK", "OFFICE", "MAIN"]) {
                    &mut work
                } else {
                    &mut home
                };
                phones.push(parse_phone(property.value));
            }
            _ => {}
        }
    }

    // After all lines, because FN, N and ORG can come in any order
    if surname.is_empty() && name.is_empty() {
        if !org.is_empty() && (has_n || full_name.is_empty()) {
            // A company stays in one piece
            surname = org;
        } else if let Some((first, last)) = full_name.split_once(' ') {
            name = first.to_owned();
            surname = last.to_owned();
        } else {
            surname = full_name;
        }
    }

    let phone = |phones: &[String], index: usize| phones.get(index).cloned().unwrap_or_default();
    let values = [
        surname,
        name,
        phone(&work, 0),
        phone(&work, 1),
        phone(&cell, 0),
        phone(&cell, 1),
        phone(&home, 0),
        phone(&home, 1),
    ];
    if values.iter().all(String::is_empty) {
        return None;
    }
    let fields = FIELDS.iter().zip(values);
    Some(
        fields
            .map(|(field, value)| ((*field).to_owned(), value.into()))
            .collect(),
    )
}

pub fn parse(content: &str) -> Vec<Contact> {
    const BEGIN: &str = "BEGIN:VCARD";
    // Only changes ASCII letters, so the positions stay the same
    let upper = content.to_ascii_uppercase();
    let starts: Vec<_> = upper.match_indices(BEGIN).map(|(start, _)| start).collect();
    let ends = starts.iter().skip(1).copied().chain([content.len()]);
    starts
        .iter()
        .zip(ends)
        .filter_map(|(start, end)| parse_card(&content[*start..end]))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contact::field;

    fn card(lines: &[&str]) -> String {
        format!(
            "BEGIN:VCARD\r\nVERSION:3.0\r\n{}\r\nEND:VCARD\r\n",
            lines.join("\r\n")
        )
    }

    #[track_caller]
    fn check(lines: &[&str], expected: &[(&str, &str)]) {
        let contacts = parse(&card(lines));
        assert_eq!(contacts.len(), 1);
        for (name, value) in expected {
            assert_eq!(field(&contacts[0], name), *value, "{name}");
        }
    }

    #[test]
    fn reads_names_and_phone_types() {
        check(
            &[
                "N:Doe;Jane;;;",
                "TEL;TYPE=CELL:1",
                "TEL;TYPE=WORK:2",
                "TEL;TYPE=HOME:3",
                "TEL:4",
            ],
            &[
                ("surname", "Doe"),
                ("name", "Jane"),
                ("mobile1", "1"),
                ("office1", "2"),
                ("home1", "3"),
                ("home2", "4"),
            ],
        );
    }

    #[test]
    fn takes_two_numbers_of_each_kind() {
        check(
            &[
                "N:Doe",
                "TEL;TYPE=CELL:1",
                "TEL;TYPE=CELL:2",
                "TEL;TYPE=CELL:3",
            ],
            &[("mobile1", "1"), ("mobile2", "2"), ("home1", "")],
        );
    }

    #[test]
    fn reads_all_ways_to_write_types() {
        check(
            &[
                "N:Doe",
                "item1.TEL;type=CELL;type=pref:1",
                "TEL;TYPE=voice,work:2",
                "TEL;TYPE=\"voice,cell\":3",
                "TEL;WORK;VOICE:4",
            ],
            &[
                ("mobile1", "1"),
                ("office1", "2"),
                ("mobile2", "3"),
                ("office2", "4"),
            ],
        );
    }

    #[test]
    fn reads_tel_uris() {
        check(
            &["N:Doe", "TEL;VALUE=uri;TYPE=cell:tel:+49-176-1;ext=5"],
            &[("mobile1", "+49-176-1")],
        );
    }

    #[test]
    fn finds_a_name_without_n() {
        check(
            &["FN:Jane Doe", "TEL:1"],
            &[("name", "Jane"), ("surname", "Doe")],
        );
        check(
            &["FN:Pizza Place", "N:;;;;", "TEL:1"],
            &[("name", "Pizza"), ("surname", "Place")],
        );
        let taxi = [
            "N:;;;;",
            "FN:City Taxi",
            "ORG:City Taxi;Office",
            "TEL;TYPE=MAIN:1",
        ];
        check(
            &taxi,
            &[("surname", "City Taxi"), ("name", ""), ("office1", "1")],
        );
    }

    #[test]
    fn unfolds_and_unescapes() {
        check(
            &["N:Doe\\, Sr.;", " Jane;;;", "TEL:1"],
            &[("surname", "Doe, Sr."), ("name", "Jane")],
        );
        check(
            &["N:Doe\\; Sons;Jane", "TEL:1"],
            &[("surname", "Doe; Sons"), ("name", "Jane")],
        );
    }

    #[test]
    fn reads_several_cards_and_skips_empty_ones() {
        let file = [card(&["N:A"]), card(&["NOTE:nothing"]), card(&["N:B"])].concat();
        assert_eq!(parse(&file).len(), 2);
        assert!(parse("not a vcard").is_empty());
        assert!(parse("").is_empty());
    }
}
