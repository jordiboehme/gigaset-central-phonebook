/**
 * Parse vCard 3.0/4.0 files and extract contact information
 */

function parseVCard(vcardContent) {
  const contacts = [];
  const vcardBlocks = vcardContent.split(/(?=BEGIN:VCARD)/i).filter(block => block.trim());

  for (const block of vcardBlocks) {
    if (!block.toUpperCase().includes('BEGIN:VCARD')) continue;

    const contact = {
      surname: '',
      name: '',
      office1: '',
      office2: '',
      mobile1: '',
      mobile2: '',
      home1: '',
      home2: ''
    };

    // Unfold lines (vCard allows line folding with leading whitespace)
    const unfoldedBlock = block.replace(/\r?\n[ \t]/g, '');

    const workPhones = [];
    const cellPhones = [];
    const homePhones = [];
    let fullName = '';
    let org = '';
    let hasN = false;

    for (const line of unfoldedBlock.split(/\r?\n/)) {
      const property = parseLine(line);
      if (!property) continue;
      const { name, types, value } = property;

      if (name === 'N') {
        // surname;firstname;additional;prefix;suffix
        const [surname, firstName] = splitValue(value);
        contact.surname = surname || '';
        contact.name = firstName || '';
        hasN = true;
      } else if (name === 'FN') {
        fullName = unescapeValue(value);
      } else if (name === 'ORG') {
        org = splitValue(value)[0]; // company;department
      } else if (name === 'TEL') {
        const phoneNumber = parsePhone(value);
        const is = (...prefixes) => types.some(type => prefixes.some(p => type.startsWith(p)));

        if (is('CELL', 'MOBILE', 'IPHONE')) {
          // IPHONE is Apple-specific type for cell phones
          cellPhones.push(phoneNumber);
        } else if (is('WORK', 'OFFICE', 'MAIN')) {
          // MAIN is typically the primary business number
          workPhones.push(phoneNumber);
        } else {
          // HOME, OTHER, or no specific type (VOICE, PREF, or none)
          homePhones.push(phoneNumber);
        }
      }
    }

    // Fallbacks are resolved after all lines, because FN, N and ORG can come
    // in any order
    if (!contact.surname && !contact.name) {
      if (org && (hasN || !fullName)) {
        // Business contact: "Billigheimer Taxi" stays in one piece
        contact.surname = org;
      } else {
        const parts = fullName.split(' ');
        if (parts.length >= 2) {
          contact.name = parts[0];
          contact.surname = parts.slice(1).join(' ');
        } else {
          contact.surname = fullName;
        }
      }
    }

    // Assign phones to appropriate fields (max 2 each)
    if (workPhones.length > 0) contact.office1 = workPhones[0];
    if (workPhones.length > 1) contact.office2 = workPhones[1];
    if (cellPhones.length > 0) contact.mobile1 = cellPhones[0];
    if (cellPhones.length > 1) contact.mobile2 = cellPhones[1];
    if (homePhones.length > 0) contact.home1 = homePhones[0];
    if (homePhones.length > 1) contact.home2 = homePhones[1];

    // Only add if there's at least a name or phone number
    if (contact.surname || contact.name ||
        contact.office1 || contact.mobile1 || contact.home1) {
      contacts.push(contact);
    }
  }

  return contacts;
}

/**
 * Split a line like item1.TEL;TYPE="voice,cell":0176 into its parts.
 * Apple puts a group like "item1." in front. vCard 2.1 writes types without
 * "TYPE=".
 */
function parseLine(line) {
  const match = /^(?:[\w-]+\.)?([\w-]+)((?:;(?:"[^"]*"|[^":])*)?):(.*)$/s.exec(line);
  if (!match) return null;
  const [, name, params, value] = match;

  const types = [];
  for (const param of params.split(';')) {
    const [key, paramValue] = param.split('=');
    if (paramValue === undefined) {
      types.push(key);
    } else if (key.trim().toUpperCase() === 'TYPE') {
      types.push(...paramValue.replace(/"/g, '').split(','));
    }
  }
  return {
    name: name.toUpperCase(),
    types: types.map(type => type.trim().toUpperCase()),
    value
  };
}

/** Split at semicolons that are not escaped. */
function splitValue(value) {
  const parts = value.match(/(?:\\.|[^\\;]|\\$)*(?:;|$)/gs) || [];
  return parts.map(part => unescapeValue(part.replace(/;$/, '')));
}

function unescapeValue(value) {
  return value
    .replace(/\\(.)/gs, (_, char) => (char.toLowerCase() === 'n' ? '\n' : char))
    .trim();
}

/** vCard 4.0 writes numbers as URI, like tel:+49-176-1;ext=5 */
function parsePhone(value) {
  const phone = unescapeValue(value);
  return /^tel:/i.test(phone) ? phone.slice(4).split(';')[0] : phone;
}

module.exports = {
  parseVCard
};
