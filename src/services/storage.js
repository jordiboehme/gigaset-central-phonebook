const fs = require('fs');
const { randomUUID } = require('crypto');
const cache = require('./cache');
const timestamps = require('./timestamps');
const { dataFile, readJson, writeJson } = require('./files');
const { FIELDS, isObject, repairStored } = require('./contact');

const PHONEBOOK_FILE = dataFile('phonebook.json');

function loadPhonebook() {
  const phonebook = readJson(PHONEBOOK_FILE, data => Array.isArray(data.entries));
  if (!phonebook) {
    return { entries: [] };
  }
  return { ...phonebook, entries: phonebook.entries.filter(isObject).map(repairStored) };
}

function savePhonebook(phonebook) {
  writeJson(PHONEBOOK_FILE, phonebook);
  cache.invalidate();
  timestamps.updatePhonebookModified();
}

function newEntry(contact) {
  const entry = { id: randomUUID() };
  for (const field of FIELDS) entry[field] = contact[field] || '';
  return entry;
}

function getAllEntries() {
  return loadPhonebook().entries;
}

function createEntry(contact) {
  const phonebook = loadPhonebook();
  const entry = newEntry(contact);
  phonebook.entries.push(entry);
  savePhonebook(phonebook);
  return entry;
}

function updateEntry(id, updates) {
  const phonebook = loadPhonebook();
  const entry = phonebook.entries.find(e => e.id === id);
  if (!entry) {
    return null;
  }
  Object.assign(entry, updates);
  savePhonebook(phonebook);
  return entry;
}

function deleteEntry(id) {
  return deleteEntries([id]) > 0;
}

function deleteEntries(ids) {
  const phonebook = loadPhonebook();
  const idsSet = new Set(ids);
  const remaining = phonebook.entries.filter(e => !idsSet.has(e.id));
  const deletedCount = phonebook.entries.length - remaining.length;
  if (deletedCount > 0) {
    savePhonebook({ ...phonebook, entries: remaining });
  }
  return deletedCount;
}

/**
 * Add contacts and change existing ones in a single save, so an import is
 * either done completely or not at all.
 *
 * changes is a list of { id, change }, where change gets the stored entry and
 * returns the fields to update. Returns how many entries were added or changed.
 */
function applyChanges(newContacts, changes) {
  const phonebook = loadPhonebook();
  const byId = new Map(phonebook.entries.map(e => [e.id, e]));
  let count = newContacts.length;

  for (const { id, change } of changes) {
    const entry = byId.get(id);
    if (!entry) continue;
    const updates = change(entry);
    if (Object.keys(updates).length > 0) {
      Object.assign(entry, updates);
      count++;
    }
  }
  phonebook.entries.push(...newContacts.map(newEntry));

  if (count > 0) {
    savePhonebook(phonebook);
  }
  return count;
}

function importEntries(contacts) {
  return applyChanges(contacts, []);
}

function replaceAllEntries(contacts) {
  savePhonebook({ entries: contacts.map(newEntry) });
  return contacts.length;
}

/**
 * When the phonebook last changed: the recorded time, or the time of the file
 * if somebody restored or edited it by hand.
 */
function getLastModified() {
  const recorded = timestamps.getTimestamps().phonebookModified || 0;
  const stat = fs.statSync(PHONEBOOK_FILE, { throwIfNoEntry: false });
  const modified = Math.max(recorded, stat ? stat.mtimeMs : 0);
  return modified ? new Date(modified) : undefined;
}

module.exports = {
  getAllEntries,
  createEntry,
  updateEntry,
  deleteEntry,
  deleteEntries,
  applyChanges,
  importEntries,
  replaceAllEntries,
  getLastModified,
  getPhonebookJson: loadPhonebook
};
