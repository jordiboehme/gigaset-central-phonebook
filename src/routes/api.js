const express = require('express');
const multer = require('multer');
const storage = require('../services/storage');
const vcard = require('../services/vcard');
const phoneFormatter = require('../services/phoneFormatter');
const settings = require('../services/settings');
const { AppError, sendError } = require('../services/errors');
const { PHONE_FIELDS, isObject, parseContact, parseUpdates } = require('../services/contact');

const router = express.Router();
// Uploads are buffered in memory; cap them well above any realistic
// phonebook (2000 entries) but low enough that junk can't exhaust RAM
const upload = multer({
  storage: multer.memoryStorage(),
  limits: { fileSize: 20 * 1024 * 1024, files: 1 }
});

// GET /api/entries - List all entries (with optional search)
router.get('/entries', (req, res) => {
  try {
    let entries = storage.getAllEntries();

    // Search/filter
    const search = [req.query.search].flat()[0];
    if (search) {
      const searchLower = search.toLowerCase();
      entries = entries.filter(e =>
        (e.surname && e.surname.toLowerCase().includes(searchLower)) ||
        (e.name && e.name.toLowerCase().includes(searchLower)) ||
        (e.office1 && e.office1.includes(search)) ||
        (e.office2 && e.office2.includes(search)) ||
        (e.mobile1 && e.mobile1.includes(search)) ||
        (e.mobile2 && e.mobile2.includes(search)) ||
        (e.home1 && e.home1.includes(search)) ||
        (e.home2 && e.home2.includes(search))
      );
    }

    res.json(entries);
  } catch (error) {
    sendError(res, error, 'Failed to load entries');
  }
});

// POST /api/entries - Create single entry
router.post('/entries', (req, res) => {
  try {
    const formattedData = phoneFormatter.formatEntryIfEnabled(parseContact(req.body));
    const entry = storage.createEntry(formattedData);
    res.status(201).json(entry);
  } catch (error) {
    sendError(res, error, 'Failed to create entry');
  }
});

// PUT /api/entries/:id - Update entry
router.put('/entries/:id', (req, res) => {
  try {
    const formattedData = phoneFormatter.formatEntryIfEnabled(parseUpdates(req.body));
    const entry = storage.updateEntry(req.params.id, formattedData);
    if (!entry) {
      return res.status(404).json({ error: 'Entry not found' });
    }
    res.json(entry);
  } catch (error) {
    sendError(res, error, 'Failed to update entry');
  }
});

// DELETE /api/entries/:id - Delete single entry
router.delete('/entries/:id', (req, res) => {
  try {
    const deleted = storage.deleteEntry(req.params.id);
    if (!deleted) {
      return res.status(404).json({ error: 'Entry not found' });
    }
    res.status(204).send();
  } catch (error) {
    sendError(res, error, 'Failed to delete entry');
  }
});

// DELETE /api/entries - Batch delete
router.delete('/entries', (req, res) => {
  try {
    const ids = req.body?.ids;
    if (!Array.isArray(ids)) {
      return res.status(400).json({ error: 'ids must be an array' });
    }
    const deletedCount = storage.deleteEntries(ids);
    res.json({ deleted: deletedCount });
  } catch (error) {
    sendError(res, error, 'Failed to delete entries');
  }
});

// POST /api/import - Upload vCard file
router.post('/import', upload.single('file'), (req, res) => {
  try {
    if (!req.file) {
      return res.status(400).json({ error: 'No file uploaded' });
    }

    const content = req.file.buffer.toString('utf8');
    let contacts = vcard.parseVCard(content);

    if (contacts.length === 0) {
      return res.status(400).json({ error: 'No valid contacts found in file' });
    }

    // Apply phone format conversion if enabled
    contacts = phoneFormatter.formatEntriesIfEnabled(contacts);

    const importedCount = storage.importEntries(contacts);
    res.json({ imported: importedCount });
  } catch (error) {
    sendError(res, error, 'Failed to import vCard file');
  }
});

// GET /api/export - Download phonebook.json
router.get('/export', (req, res) => {
  try {
    const phonebook = storage.getPhonebookJson();
    res.setHeader('Content-Type', 'application/json');
    res.setHeader('Content-Disposition', 'attachment; filename="phonebook.json"');
    res.json(phonebook);
  } catch (error) {
    sendError(res, error, 'Failed to export phonebook');
  }
});

// POST /api/import-json - Import JSON phonebook file
router.post('/import-json', upload.single('file'), (req, res) => {
  try {
    if (!req.file) {
      return res.status(400).json({ error: 'No file uploaded' });
    }

    const parsed = parseJsonFile(req.file);

    // Apply phone format conversion if enabled
    const entries = phoneFormatter.formatEntriesIfEnabled(parsed);

    const mode = req.query.mode || 'merge';
    let importedCount;

    if (mode === 'replace') {
      importedCount = storage.replaceAllEntries(entries);
    } else {
      importedCount = storage.importEntries(entries);
    }

    res.json({ imported: importedCount, replaced: mode === 'replace' });
  } catch (error) {
    sendError(res, error, 'Failed to import JSON file');
  }
});

// Duplicate detection helper
function findDuplicates(importedEntries, existingEntries) {
  // Build maps for name-based and phone-based lookups
  const nameMap = new Map();
  const phoneMap = new Map();

  existingEntries.forEach(e => {
    // Index by name
    const nameKey = `${(e.surname || '').toLowerCase()}|${(e.name || '').toLowerCase()}`;
    if (nameKey !== '|') {
      if (!nameMap.has(nameKey)) nameMap.set(nameKey, []);
      nameMap.get(nameKey).push(e);
    }

    // Index by phone numbers
    PHONE_FIELDS.forEach(field => {
      const phone = (e[field] || '').trim();
      if (phone) {
        if (!phoneMap.has(phone)) phoneMap.set(phone, []);
        phoneMap.get(phone).push(e);
      }
    });
  });

  const newEntries = [];
  const duplicates = [];

  importedEntries.forEach(imported => {
    let matchFound = false;
    let matchType = '';
    let matchedEntry = null;

    // Check for name match first
    const nameKey = `${(imported.surname || '').toLowerCase()}|${(imported.name || '').toLowerCase()}`;
    if (nameKey !== '|') {
      const nameMatches = nameMap.get(nameKey);
      if (nameMatches && nameMatches.length > 0) {
        matchFound = true;
        matchType = 'name';
        matchedEntry = nameMatches[0];
      }
    }

    // Check for phone number match if no name match
    if (!matchFound) {
      for (const field of PHONE_FIELDS) {
        const phone = (imported[field] || '').trim();
        if (phone) {
          const phoneMatches = phoneMap.get(phone);
          if (phoneMatches && phoneMatches.length > 0) {
            matchFound = true;
            matchType = 'phone';
            matchedEntry = phoneMatches[0];
            break;
          }
        }
      }
    }

    if (matchFound) {
      duplicates.push({
        imported,
        existing: matchedEntry,
        matchType
      });
    } else {
      newEntries.push(imported);
    }
  });

  return { newEntries, duplicates };
}

// Parse an exported phonebook. One broken entry refuses the whole file.
function parseJsonFile(file) {
  let data;
  try {
    data = JSON.parse(file.buffer.toString('utf8').replace(/^\uFEFF/, ''));
  } catch (e) {
    throw new AppError(400, 'Invalid JSON file');
  }
  if (!Array.isArray(data?.entries)) {
    throw new AppError(400, 'Invalid phonebook format: missing entries array');
  }
  return data.entries.map(parseContact);
}

// Parse uploaded file (vCard or JSON) into entries array
function parseImportFile(file) {
  if (file.originalname.toLowerCase().endsWith('.json')) {
    return parseJsonFile(file);
  }
  const contacts = vcard.parseVCard(file.buffer.toString('utf8'));
  if (contacts.length === 0) {
    throw new AppError(400, 'No valid contacts found in file');
  }
  return contacts;
}

// POST /api/import-preview - Preview import with duplicate detection
router.post('/import-preview', upload.single('file'), (req, res) => {
  try {
    if (!req.file) {
      return res.status(400).json({ error: 'No file uploaded' });
    }

    const parsed = parseImportFile(req.file);

    // Apply phone format conversion if enabled
    const formattedEntries = phoneFormatter.formatEntriesIfEnabled(parsed);

    const existingEntries = storage.getAllEntries();
    const { newEntries, duplicates } = findDuplicates(formattedEntries, existingEntries);

    res.json({
      newEntries,
      duplicates,
      totalParsed: formattedEntries.length
    });
  } catch (error) {
    sendError(res, error, 'Failed to preview import');
  }
});

// What each strategy changes in the stored contact
const STRATEGIES = {
  ignore: () => ({}),
  replace: (stored, imported) => imported,
  // Fill empty phone fields, never overwrite
  merge: (stored, imported) => Object.fromEntries(
    PHONE_FIELDS.filter(field => !stored[field] && imported[field]).map(field => [field, imported[field]])
  )
};

// POST /api/import-confirm - Confirm import with duplicate strategy
router.post('/import-confirm', (req, res) => {
  try {
    const { newEntries, duplicates, strategy, perDuplicate } = req.body || {};

    if (!Array.isArray(newEntries)) {
      return res.status(400).json({ error: 'newEntries must be an array' });
    }
    if (duplicates && !Array.isArray(duplicates)) {
      return res.status(400).json({ error: 'duplicates must be an array' });
    }

    // Check everything first, then save once
    const contacts = newEntries.map(parseContact);
    const changes = (duplicates || []).map(duplicate => {
      if (!isObject(duplicate) || !isObject(duplicate.existing)) {
        throw new AppError(400, 'Each duplicate needs an existing contact');
      }
      const imported = parseContact(duplicate.imported);
      const chosen = perDuplicate ? duplicate.strategy : strategy;
      const change = Object.hasOwn(STRATEGIES, chosen) ? STRATEGIES[chosen] : STRATEGIES.ignore;
      return { id: duplicate.existing.id, change: stored => change(stored, imported) };
    });

    res.json({ imported: storage.applyChanges(contacts, changes) });
  } catch (error) {
    sendError(res, error, 'Failed to confirm import');
  }
});

// GET /api/entries/conversion-status - Get count of entries needing transformation
router.get('/entries/conversion-status', (req, res) => {
  try {
    const currentSettings = settings.getSettings();
    const entries = storage.getAllEntries();
    const unconvertedCount = phoneFormatter.countUnconvertedEntries(entries, currentSettings);
    res.json({
      unconvertedCount,
      totalCount: entries.length,
      isConfigured: settings.isConfigured()
    });
  } catch (error) {
    sendError(res, error, 'Failed to get conversion status');
  }
});

// POST /api/entries/convert-all - Bulk convert existing entries
router.post('/entries/convert-all', (req, res) => {
  try {
    const currentSettings = settings.getSettings();
    const entries = storage.getAllEntries();

    const changes = entries
      .filter(entry => phoneFormatter.hasUnconvertedPhones(entry, currentSettings))
      .map(({ id }) => ({ id, change: entry => phoneFormatter.formatEntryPhones(entry, currentSettings) }));
    const convertedCount = storage.applyChanges([], changes);

    res.json({ convertedCount, totalCount: entries.length });
  } catch (error) {
    sendError(res, error, 'Failed to convert entries');
  }
});

// GET /api/entries/find-duplicates - Find duplicates in existing phonebook
router.get('/entries/find-duplicates', (req, res) => {
  try {
    const entries = storage.getAllEntries();
    const duplicates = [];

    // Build maps for detection
    const nameMap = new Map();
    const phoneMap = new Map();

    entries.forEach(entry => {
      // Index by name
      const nameKey = `${(entry.surname || '').toLowerCase()}|${(entry.name || '').toLowerCase()}`;
      if (nameKey !== '|') {
        if (!nameMap.has(nameKey)) nameMap.set(nameKey, []);
        nameMap.get(nameKey).push(entry);
      }

      // Index by phone numbers
      const phones = new Set(PHONE_FIELDS.map(field => entry[field].trim()).filter(Boolean));
      phones.forEach(phone => {
        if (!phoneMap.has(phone)) phoneMap.set(phone, []);
        phoneMap.get(phone).push(entry);
      });
    });

    // Find name duplicates
    nameMap.forEach((entries, nameKey) => {
      if (entries.length > 1) {
        duplicates.push({
          type: 'name',
          key: nameKey,
          entries: entries
        });
      }
    });

    // Find phone duplicates
    phoneMap.forEach((entries, phone) => {
      if (entries.length > 1) {
        // Check if not already in name duplicates
        const entryIds = entries.map(e => e.id).sort().join(',');
        const alreadyFound = duplicates.some(d => {
          if (d.type === 'name') {
            const dupIds = d.entries.map(e => e.id).sort().join(',');
            return dupIds === entryIds;
          }
          return false;
        });

        if (!alreadyFound) {
          duplicates.push({
            type: 'phone',
            key: phone,
            entries: entries
          });
        }
      }
    });

    res.json({
      duplicates,
      totalChecked: entries.length
    });
  } catch (error) {
    sendError(res, error, 'Failed to find duplicates');
  }
});

// Turn multer errors into JSON responses instead of HTML error pages
router.use((err, req, res, next) => {
  if (err instanceof multer.MulterError) {
    const status = err.code === 'LIMIT_FILE_SIZE' ? 413 : 400;
    return res.status(status).json({ error: `Upload rejected: ${err.message}` });
  }
  next(err);
});

module.exports = router;
