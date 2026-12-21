const { AppError } = require('./errors');
const { isObject } = require('./contact');
const { dataFile, readJson, writeJson } = require('./files');

const SETTINGS_FILE = dataFile('settings.json');

const DEFAULT_SETTINGS = {
  localCountryCode: '',
  phoneFormatConversion: false,
  removeSeparators: false,
  removeSpaces: false,
  gigaset: {
    deviceUrl: '',
    username: '',
    password: '',
    showRefreshReminder: true
  }
};

/**
 * Copy the known keys of source over the defaults, ignoring values of the
 * wrong type.
 */
function withDefaults(defaults, source) {
  const result = { ...source };
  for (const [key, value] of Object.entries(defaults)) {
    if (typeof result[key] !== typeof value) result[key] = value;
  }
  return result;
}

function readSettings() {
  const stored = readJson(SETTINGS_FILE) || {};
  return {
    ...withDefaults({ ...DEFAULT_SETTINGS, gigaset: undefined }, stored),
    gigaset: withDefaults(DEFAULT_SETTINGS.gigaset, isObject(stored.gigaset) ? stored.gigaset : {})
  };
}

/**
 * Get the settings. With a damaged file the defaults are used, so contacts
 * can still be edited. Saving is refused in that case, see updateSettings.
 */
function getSettings() {
  try {
    return readSettings();
  } catch (error) {
    console.error('Using default settings:', error.message);
    return { ...DEFAULT_SETTINGS, gigaset: { ...DEFAULT_SETTINGS.gigaset } };
  }
}

function checkTypes(defaults, updates, prefix = '') {
  for (const [key, value] of Object.entries(defaults)) {
    if (key === 'gigaset' || updates[key] === undefined) continue;
    if (typeof updates[key] !== typeof value) {
      throw new AppError(400, `${prefix}${key} must be a ${typeof value}`);
    }
  }
}

function validateUpdates(updates) {
  if (!isObject(updates)) {
    throw new AppError(400, 'Settings must be a JSON object');
  }
  checkTypes(DEFAULT_SETTINGS, updates);
  if (updates.localCountryCode && !/^\+\d{1,4}$/.test(updates.localCountryCode)) {
    throw new AppError(400, 'localCountryCode must look like +49');
  }
  if (updates.gigaset !== undefined) {
    if (!isObject(updates.gigaset)) {
      throw new AppError(400, 'gigaset must be an object');
    }
    checkTypes(DEFAULT_SETTINGS.gigaset, updates.gigaset, 'gigaset.');
  }
}

function applyKnown(defaults, current, updates) {
  const result = { ...current };
  for (const key of Object.keys(defaults)) {
    if (key !== 'gigaset' && updates[key] !== undefined) result[key] = updates[key];
  }
  return result;
}

function updateSettings(updates) {
  validateUpdates(updates);
  const current = readSettings();
  const updated = applyKnown(DEFAULT_SETTINGS, current, updates);
  if (updates.gigaset) {
    updated.gigaset = applyKnown(DEFAULT_SETTINGS.gigaset, current.gigaset, updates.gigaset);
  }
  writeJson(SETTINGS_FILE, updated);
  return updated;
}

function isConfigured() {
  return getSettings().localCountryCode.length > 0;
}

module.exports = {
  getSettings,
  updateSettings,
  validateUpdates,
  isConfigured,
  DEFAULT_SETTINGS
};
