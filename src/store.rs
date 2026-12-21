//! Reads and changes the files in the data directory.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};
use tracing::error;
use uuid::Uuid;

use crate::contact::{Contact, FIELDS, field, repair_stored};
use crate::crypto;
use crate::error::Result;
use crate::files::{read_json, replace, write_json};
use crate::settings::Settings;

/// After this time nobody is reminded of a change anymore.
const REMINDER_MS: u64 = 24 * 60 * 60 * 1000;

pub struct Store {
    dir: PathBuf,
    /// Held for a whole read-change-write cycle.
    lock: Mutex<()>,
    started: SystemTime,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Timestamps {
    pub phonebook_modified: Option<u64>,
    pub gigaset_refreshed: Option<u64>,
}

impl Timestamps {
    /// Was the phonebook changed since the last refresh started?
    pub fn needs_refresh(&self) -> bool {
        self.phonebook_modified.is_some_and(|modified| {
            now_ms().saturating_sub(modified) <= REMINDER_MS
                && self
                    .gigaset_refreshed
                    .is_none_or(|refreshed| modified >= refreshed)
        })
    }
}

pub fn now_ms() -> u64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.unwrap_or_default().as_millis() as u64
}

fn new_entry(contact: &Contact) -> Value {
    let mut entry = Map::new();
    entry.insert("id".into(), Uuid::new_v4().to_string().into());
    for name in FIELDS {
        entry.insert(name.into(), field(contact, name).into());
    }
    entry.into()
}

/// A change of an existing contact: gets the stored one and returns the fields
/// that should change.
pub struct Change<'a> {
    pub id: Value,
    pub change: Box<dyn Fn(&Contact) -> Contact + 'a>,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            lock: Mutex::new(()),
            started: SystemTime::now(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, ()> {
        self.lock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn phonebook_file(&self) -> PathBuf {
        self.dir.join("phonebook.json")
    }

    /// The content of phonebook.json, also with unknown fields.
    pub fn phonebook(&self) -> Result<Map<String, Value>> {
        let has_entries =
            |data: &Map<String, Value>| data.get("entries").is_some_and(Value::is_array);
        let mut phonebook = read_json(&self.phonebook_file(), has_entries)?.unwrap_or_default();
        let entries = match phonebook.get_mut("entries").map(Value::take) {
            Some(Value::Array(entries)) => entries,
            _ => Vec::new(),
        };
        let repaired = entries.into_iter().filter_map(|entry| match entry {
            Value::Object(contact) => Some(Value::Object(repair_stored(contact))),
            _ => None,
        });
        let repaired: Vec<_> = repaired.collect();
        phonebook.insert("entries".into(), repaired.into());
        Ok(phonebook)
    }

    pub fn contacts(&self) -> Result<Vec<Contact>> {
        let entries = match self.phonebook()?.remove("entries") {
            Some(Value::Array(entries)) => entries,
            _ => Vec::new(),
        };
        let contacts = entries.into_iter().filter_map(|entry| match entry {
            Value::Object(contact) => Some(contact),
            _ => None,
        });
        Ok(contacts.collect())
    }

    /// Change the entries and save them, if `change` returns true.
    fn change<T>(&self, change: impl FnOnce(&mut Vec<Value>) -> (bool, T)) -> Result<T> {
        let _lock = self.lock();
        let mut phonebook = self.phonebook()?;
        let entries = phonebook["entries"]
            .as_array_mut()
            .expect("phonebook() adds the list");
        let (is_changed, result) = change(entries);
        if is_changed {
            self.save(&phonebook)?;
        }
        Ok(result)
    }

    /// Call with the lock held.
    fn save(&self, phonebook: &Map<String, Value>) -> Result<()> {
        write_json(&self.phonebook_file(), phonebook)?;
        let mut timestamps = self.timestamps();
        timestamps.phonebook_modified = Some(now_ms());
        self.save_timestamps(timestamps);
        Ok(())
    }

    pub fn create(&self, contact: &Contact) -> Result<Value> {
        self.change(|entries| {
            let entry = new_entry(contact);
            entries.push(entry.clone());
            (true, entry)
        })
    }

    pub fn update(&self, id: &str, updates: Contact) -> Result<Option<Value>> {
        self.change(|entries| {
            let entry = entries.iter_mut().find(|entry| entry["id"] == id);
            let updated = entry.map(|entry| {
                if let Some(entry) = entry.as_object_mut() {
                    entry.extend(updates);
                }
                entry.clone()
            });
            (updated.is_some(), updated)
        })
    }

    pub fn delete(&self, ids: &[Value]) -> Result<usize> {
        let ids: HashSet<_> = ids.iter().collect();
        self.change(|entries| {
            let before = entries.len();
            entries.retain(|entry| entry.get("id").is_none_or(|id| !ids.contains(id)));
            let deleted = before - entries.len();
            (deleted > 0, deleted)
        })
    }

    /// Add contacts and change existing ones in a single save, so an import is
    /// either done completely or not at all. Returns how many were added or
    /// changed.
    pub fn apply(&self, new: &[Contact], changes: &[Change]) -> Result<usize> {
        self.change(|entries| {
            let mut count = new.len();
            for Change { id, change } in changes {
                let entry = entries.iter_mut().find(|entry| entry.get("id") == Some(id));
                let Some(entry) = entry.and_then(Value::as_object_mut) else {
                    continue;
                };
                let updates = change(entry);
                if !updates.is_empty() {
                    entry.extend(updates);
                    count += 1;
                }
            }
            entries.extend(new.iter().map(new_entry));
            (count > 0, count)
        })
    }

    pub fn replace_all(&self, contacts: &[Contact]) -> Result<()> {
        let entries: Vec<_> = contacts.iter().map(new_entry).collect();
        let _lock = self.lock();
        let mut phonebook = Map::new();
        phonebook.insert("entries".into(), entries.into());
        self.save(&phonebook)
    }

    /// The recorded time of the last change, or the time of the file if somebody
    /// restored or edited it by hand.
    pub fn last_modified(&self) -> SystemTime {
        let recorded = self.timestamps().phonebook_modified;
        let recorded = recorded.map(|ms| UNIX_EPOCH + Duration::from_millis(ms));
        let file = fs::metadata(self.phonebook_file()).and_then(|meta| meta.modified());
        recorded.max(file.ok()).unwrap_or(self.started)
    }

    /// Timestamps only control the reminder and caching. A damaged file is
    /// treated like a missing one and is replaced on the next change.
    pub fn timestamps(&self) -> Timestamps {
        let stored = read_json(&self.dir.join("timestamps.json"), |_| true)
            .inspect_err(|e| error!("Ignoring timestamps: {e}"))
            .ok()
            .flatten()
            .unwrap_or_default();
        // Not later than the year 9999, HTTP dates can't show more
        let time = |name| {
            let ms = stored.get(name).and_then(Value::as_f64)? as u64;
            Some(ms.min(253_402_300_799_000))
        };
        Timestamps {
            phonebook_modified: time("phonebookModified"),
            gigaset_refreshed: time("gigasetRefreshed"),
        }
    }

    /// Only logs an error, because the phonebook itself is already saved.
    fn save_timestamps(&self, timestamps: Timestamps) {
        let data = json!({
            "phonebookModified": timestamps.phonebook_modified,
            "gigasetRefreshed": timestamps.gigaset_refreshed,
        });
        let data = data.as_object().expect("is an object");
        if let Err(e) = write_json(&self.dir.join("timestamps.json"), data) {
            error!("Failed to save timestamps: {e}");
        }
    }

    /// The phones have loaded the phonebook. Pass the time when this started:
    /// they may have missed changes made after that.
    pub fn set_refreshed(&self, started: u64) {
        let _lock = self.lock();
        let mut timestamps = self.timestamps();
        timestamps.gigaset_refreshed = Some(started);
        self.save_timestamps(timestamps);
    }

    fn read_settings(&self) -> Result<Settings> {
        let stored = read_json(&self.dir.join("settings.json"), |_| true)?;
        Ok(Settings::from_stored(stored.unwrap_or_default()))
    }

    /// With a damaged file the defaults are used, so contacts can still be
    /// edited. Saving settings is refused in that case.
    pub fn settings(&self) -> Settings {
        self.read_settings().unwrap_or_else(|e| {
            error!("Using default settings: {e}");
            Settings::default()
        })
    }

    pub fn update_settings(&self, updates: &Map<String, Value>) -> Result<Settings> {
        let _lock = self.lock();
        let mut settings = self.read_settings()?;
        let mut updates = updates.clone();
        if let Some(password) = updates
            .get_mut("gigaset")
            .and_then(|g| g.get_mut("password"))
            && let Some(text) = password.as_str().filter(|text| !text.is_empty())
        {
            *password = crypto::encrypt(&self.key()?, text).into();
        }
        settings.update(&updates);
        write_json(&self.dir.join("settings.json"), settings.stored())?;
        Ok(settings)
    }

    /// Read the key for the password, or create it.
    fn key(&self) -> Result<String> {
        let path = self.dir.join(".encryption-key");
        if path.exists() {
            return Ok(fs::read_to_string(path)?);
        }
        let key = crypto::new_key();
        replace(&path, &key)?;
        Ok(key)
    }

    pub fn gigaset_password(&self, settings: &Settings) -> Option<String> {
        crypto::decrypt(&self.key().ok()?, settings.gigaset("password"))
    }
}
