const { AppError } = require('./errors');

const PHONE_FIELDS = ['office1', 'office2', 'mobile1', 'mobile2', 'home1', 'home2'];
const FIELDS = ['surname', 'name', ...PHONE_FIELDS];

function isObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

/**
 * Check contact data from a request. Returns only the known fields that are
 * present, all as text. Numbers are accepted because hand-written JSON files
 * often contain phone numbers without quotes.
 */
function parseUpdates(data) {
  if (!isObject(data)) {
    throw new AppError(400, 'A contact must be a JSON object');
  }
  const result = {};
  for (const field of FIELDS) {
    const value = data[field];
    if (value === undefined) continue;
    if (value === null) {
      result[field] = '';
    } else if (typeof value === 'string' || typeof value === 'number') {
      result[field] = String(value);
    } else {
      throw new AppError(400, `The field ${field} must be text`);
    }
  }
  return result;
}

function complete(fields) {
  const contact = {};
  for (const field of FIELDS) contact[field] = fields[field] ?? '';
  return contact;
}

function parseContact(data) {
  return complete(parseUpdates(data));
}

/**
 * Repair a stored contact. Older versions saved values of any type, and one
 * of them was enough to break the XML for all phones.
 */
function repairStored(entry) {
  const repaired = { ...entry };
  for (const field of FIELDS) {
    const value = entry[field];
    repaired[field] = typeof value === 'string' || typeof value === 'number' ? String(value) : '';
  }
  return repaired;
}

module.exports = { PHONE_FIELDS, FIELDS, isObject, parseUpdates, parseContact, repairStored };
