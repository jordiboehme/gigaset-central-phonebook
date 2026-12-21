//! Finds contacts with the same name or phone number.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::contact::{Contact, PHONE_FIELDS, field};

fn name_key(contact: &Contact) -> Option<String> {
    let lower = |name| field(contact, name).to_lowercase();
    let key = format!("{}|{}", lower("surname"), lower("name"));
    (key != "|").then_some(key)
}

/// Every phone number once.
fn phones(contact: &Contact) -> Vec<&str> {
    let mut phones = Vec::new();
    for name in PHONE_FIELDS {
        let phone = field(contact, name).trim();
        if !phone.is_empty() && !phones.contains(&phone) {
            phones.push(phone);
        }
    }
    phones
}

/// Contacts by a key, in the order of the phonebook.
#[derive(Default)]
struct Index {
    groups: Vec<(String, Vec<usize>)>,
    positions: HashMap<String, usize>,
}

impl Index {
    fn add(&mut self, key: &str, contact: usize) {
        if let Some(position) = self.positions.get(key) {
            self.groups[*position].1.push(contact);
            return;
        }
        self.positions.insert(key.to_owned(), self.groups.len());
        self.groups.push((key.to_owned(), vec![contact]));
    }

    fn first(&self, key: &str) -> Option<usize> {
        let position = self.positions.get(key)?;
        self.groups[*position].1.first().copied()
    }

    fn duplicates(&self) -> impl Iterator<Item = &(String, Vec<usize>)> {
        self.groups
            .iter()
            .filter(|(_, contacts)| contacts.len() > 1)
    }
}

fn index(contacts: &[Contact]) -> (Index, Index) {
    let (mut by_name, mut by_phone) = (Index::default(), Index::default());
    for (position, contact) in contacts.iter().enumerate() {
        if let Some(key) = name_key(contact) {
            by_name.add(&key, position);
        }
        for phone in phones(contact) {
            by_phone.add(phone, position);
        }
    }
    (by_name, by_phone)
}

/// Split imported contacts into new ones and duplicates of existing ones.
pub fn preview(imported: Vec<Contact>, existing: &[Contact]) -> Value {
    let (by_name, by_phone) = index(existing);
    let total = imported.len();
    let (mut new, mut duplicates) = (Vec::new(), Vec::new());
    for contact in imported {
        let same_name = name_key(&contact).and_then(|key| by_name.first(&key));
        let same_phone = || {
            phones(&contact)
                .into_iter()
                .find_map(|phone| by_phone.first(phone))
        };
        let found = same_name
            .map(|position| (position, "name"))
            .or_else(|| same_phone().map(|position| (position, "phone")));
        match found {
            Some((position, kind)) => duplicates.push(json!({
                "imported": contact,
                "existing": existing[position],
                "matchType": kind,
            })),
            None => new.push(contact),
        }
    }
    json!({ "newEntries": new, "duplicates": duplicates, "totalParsed": total })
}

/// Find duplicates in the phonebook.
pub fn find(contacts: &[Contact]) -> Value {
    let (by_name, by_phone) = index(contacts);
    let group = |kind: &str, (key, positions): &(String, Vec<usize>)| {
        let entries: Vec<_> = positions
            .iter()
            .map(|position| &contacts[*position])
            .collect();
        json!({ "type": kind, "key": key, "entries": entries })
    };
    let same_name = by_name.duplicates().map(|found| group("name", found));
    // The same contacts are listed only once
    let is_new =
        |found: &&(String, Vec<usize>)| !by_name.duplicates().any(|name| name.1 == found.1);
    let same_phone = by_phone
        .duplicates()
        .filter(is_new)
        .map(|found| group("phone", found));
    let duplicates: Vec<_> = same_name.chain(same_phone).collect();
    json!({ "duplicates": duplicates, "totalChecked": contacts.len() })
}
