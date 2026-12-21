const settings = require('./settings');

const { PHONE_FIELDS } = require('./contact');

// Common separator characters in phone numbers
const SEPARATOR_REGEX = /[.\-_,;/\\()[\]{}]/g;
const SPACES_REGEX = /\s+/g;
// The optional zero in numbers like +49 (0)176. Nobody dials it together with
// the country code, and without the brackets the number would be wrong.
const OPTIONAL_ZERO_REGEX = /^(\s*(?:\+|00)[\d\s.\-/]*?)\(0\)\s*/;

/**
 * Check if a phone number needs conversion (starts with +)
 */
function needsConversion(phone) {
  return phone && phone.startsWith('+');
}

/**
 * Remove separator characters from phone number
 */
function removeSeparators(phone) {
  if (!phone) return phone;
  return phone.replace(SEPARATOR_REGEX, '');
}

/**
 * Remove spaces from phone number
 */
function removeSpaces(phone) {
  if (!phone) return phone;
  return phone.replace(SPACES_REGEX, '');
}

/**
 * Format a single phone number according to conversion rules:
 * - Local country (e.g., +49): +4917622289944 → 017622289944
 * - International: +34609033953 → 0034609033953
 * - Already local: unchanged
 */
function formatPhoneNumber(phone, localCountryCode) {
  if (!phone || !needsConversion(phone)) {
    return phone;
  }

  // Check if it's a local number (starts with local country code)
  if (localCountryCode && phone.startsWith(localCountryCode)) {
    // Remove country code, add leading 0
    return '0' + phone.slice(localCountryCode.length);
  }

  // International number: replace + with 00
  return '00' + phone.slice(1);
}

/**
 * Apply all enabled transformations to a phone number
 */
function applyTransformations(phone, options) {
  if (!phone) return phone;

  let result = phone;

  if (options.removeSeparators || options.phoneFormatConversion) {
    result = result.replace(OPTIONAL_ZERO_REGEX, '$1');
  }

  // Remove separators first (before format conversion)
  if (options.removeSeparators) {
    result = removeSeparators(result);
  }

  // Remove spaces
  if (options.removeSpaces) {
    result = removeSpaces(result);
  }

  // Apply format conversion last
  if (options.phoneFormatConversion && options.localCountryCode) {
    result = formatPhoneNumber(result, options.localCountryCode);
  }

  return result;
}

/**
 * Format all phone fields in an entry with given options
 */
function formatEntryPhones(entry, options) {
  const formatted = { ...entry };
  PHONE_FIELDS.forEach(field => {
    if (formatted[field]) {
      formatted[field] = applyTransformations(formatted[field], options);
    }
  });
  return formatted;
}

/**
 * Format phones of all entries based on current settings
 */
function formatEntriesIfEnabled(entries) {
  const currentSettings = settings.getSettings();
  return entries.map(entry => formatEntryPhones(entry, currentSettings));
}

function formatEntryIfEnabled(entry) {
  return formatEntriesIfEnabled([entry])[0];
}

/**
 * Check if a phone number needs any transformation
 */
function needsTransformation(phone, options) {
  return !!phone && applyTransformations(phone, options) !== phone;
}

/**
 * Check if an entry has any phones needing transformation
 */
function hasUnconvertedPhones(entry, options) {
  return PHONE_FIELDS.some(field => needsTransformation(entry[field], options));
}

/**
 * Count entries needing transformation
 */
function countUnconvertedEntries(entries, options) {
  return entries.filter(entry => hasUnconvertedPhones(entry, options)).length;
}

module.exports = {
  needsConversion,
  needsTransformation,
  formatPhoneNumber,
  removeSeparators,
  removeSpaces,
  applyTransformations,
  formatEntryPhones,
  formatEntryIfEnabled,
  formatEntriesIfEnabled,
  hasUnconvertedPhones,
  countUnconvertedEntries,
  PHONE_FIELDS,
  SEPARATOR_REGEX,
  SPACES_REGEX
};
