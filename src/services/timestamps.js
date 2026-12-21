const { dataFile, readJson, writeJson } = require('./files');

const TIMESTAMPS_FILE = dataFile('timestamps.json');

// 24 hours in milliseconds
const BANNER_TIMEOUT_MS = 24 * 60 * 60 * 1000;

/**
 * Timestamps only control the refresh reminder and caching. A damaged file is
 * treated like a missing one and is replaced on the next change.
 */
function loadTimestamps() {
  let stored = null;
  try {
    stored = readJson(TIMESTAMPS_FILE);
  } catch (error) {
    console.error('Ignoring timestamps:', error.message);
  }
  const time = value => (Number.isFinite(value) ? value : null);
  return {
    phonebookModified: time(stored?.phonebookModified),
    gigasetRefreshed: time(stored?.gigasetRefreshed)
  };
}

function saveTimestamps(timestamps) {
  try {
    writeJson(TIMESTAMPS_FILE, timestamps);
  } catch (error) {
    // The phonebook itself is already saved, so don't report a failure
    console.error('Failed to save timestamps:', error);
  }
}

/**
 * Update the phonebook modification timestamp.
 * Called when phonebook entries are added, modified, or deleted.
 */
function updatePhonebookModified() {
  const timestamps = loadTimestamps();
  timestamps.phonebookModified = Date.now();
  saveTimestamps(timestamps);
}

/**
 * Update the Gigaset refresh timestamp.
 * Called after successful refresh of Gigaset device, with the time the refresh
 * started. The device may have missed changes made after that.
 */
function updateGigasetRefreshed(startedAt) {
  const timestamps = loadTimestamps();
  timestamps.gigasetRefreshed = startedAt;
  saveTimestamps(timestamps);
}

/**
 * Check if the phonebook needs to be refreshed on the Gigaset device.
 * Returns true if:
 * - phonebook has changed since last refresh AND
 * - the change happened within the last 24 hours
 */
function needsRefresh() {
  const timestamps = loadTimestamps();

  // No phonebook modification recorded
  if (!timestamps.phonebookModified) {
    return false;
  }

  // Check if change is older than 24 hours (auto-dismiss)
  const now = Date.now();
  if (now - timestamps.phonebookModified > BANNER_TIMEOUT_MS) {
    return false;
  }

  // If never refreshed, needs refresh
  if (!timestamps.gigasetRefreshed) {
    return true;
  }

  // Needs refresh if phonebook was modified since the last refresh started
  return timestamps.phonebookModified >= timestamps.gigasetRefreshed;
}

/**
 * Get the current timestamps for status display.
 */
function getTimestamps() {
  return loadTimestamps();
}

module.exports = {
  updatePhonebookModified,
  updateGigasetRefreshed,
  needsRefresh,
  getTimestamps
};
