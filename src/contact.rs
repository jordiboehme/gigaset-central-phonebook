//! The fields of a contact.

use serde_json::{Map, Number, Value};

use crate::error::{Error, Result};

pub const PHONE_FIELDS: [&str; 6] = ["office1", "office2", "mobile1", "mobile2", "home1", "home2"];
pub const FIELDS: [&str; 8] = [
    "surname", "name", "office1", "office2", "mobile1", "mobile2", "home1", "home2",
];

/// A contact, or only some fields of one. All known fields are text. Stored
/// contacts can have more fields, they stay in the file.
pub type Contact = Map<String, Value>;

pub fn field<'a>(contact: &'a Contact, name: &str) -> &'a str {
    contact
        .get(name)
        .and_then(Value::as_str)
        .unwrap_or_default()
}

fn number_text(number: &Number) -> String {
    match number.as_f64() {
        // 123.0 is 123
        Some(float) if number.is_f64() => float.to_string(),
        _ => number.to_string(),
    }
}

/// Check contact data from a request. Returns only the known fields that are
/// present. Numbers are accepted, because hand-written JSON files often contain
/// phone numbers without quotes.
pub fn parse_updates(data: &Value) -> Result<Contact> {
    let data = data
        .as_object()
        .ok_or_else(|| Error::bad_request("A contact must be a JSON object"))?;
    let mut result = Contact::new();
    for name in FIELDS {
        let text = match data.get(name) {
            None => continue,
            Some(Value::Null) => String::new(),
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number_text(number),
            Some(_) => {
                return Err(Error::bad_request(format!("The field {name} must be text")));
            }
        };
        result.insert(name.into(), text.into());
    }
    Ok(result)
}

/// Like `parse_updates`, but with all fields.
pub fn parse_contact(data: &Value) -> Result<Contact> {
    let updates = parse_updates(data)?;
    let all = FIELDS.map(|name| (name.to_owned(), field(&updates, name).into()));
    Ok(all.into_iter().collect())
}

/// Repair a stored contact. Versions before 1.3.2 saved values of any type, and
/// one of them was enough to break the XML for all phones.
pub fn repair_stored(mut contact: Contact) -> Contact {
    for name in FIELDS {
        let text = match contact.get(name) {
            Some(Value::String(_)) => continue,
            Some(Value::Number(number)) => number_text(number),
            _ => String::new(),
        };
        contact.insert(name.into(), text.into());
    }
    contact
}
