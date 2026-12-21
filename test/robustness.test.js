const { test, before, after, beforeEach } = require('node:test');
const assert = require('node:assert');
const fs = require('node:fs');
const http = require('node:http');
const os = require('node:os');
const path = require('node:path');

const dataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'phonebook-robustness-'));
process.env.DATA_DIR = dataDir;

const { createApp } = require('../src/app');
const cache = require('../src/services/cache');

const file = name => path.join(dataDir, name);
const write = (name, content) =>
  fs.writeFileSync(file(name), typeof content === 'string' ? content : JSON.stringify(content));
const stored = () => JSON.parse(fs.readFileSync(file('phonebook.json'), 'utf8')).entries;

let server;
let base;

before(async () => {
  await new Promise(resolve => {
    server = createApp().listen(0, '127.0.0.1', resolve);
  });
  base = `http://127.0.0.1:${server.address().port}`;
});

after(() => {
  server.close();
  fs.rmSync(dataDir, { recursive: true, force: true });
});

beforeEach(() => {
  for (const name of fs.readdirSync(dataDir)) fs.rmSync(file(name));
  cache.invalidate();
});

function send(method, url, body) {
  return fetch(base + url, {
    method,
    headers: { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : typeof body === 'string' ? body : JSON.stringify(body)
  });
}

function upload(url, name, content) {
  const form = new FormData();
  form.append('file', new Blob([content]), name);
  return fetch(base + url, { method: 'POST', body: form });
}

const contact = (surname, fields = {}) => ({
  surname, name: '', office1: '', office2: '', mobile1: '', mobile2: '', home1: '', home2: '', ...fields
});

// --- phonebook content ---

test('a phone number sent as a JSON number is stored as text', async () => {
  const res = await send('POST', '/api/entries', { surname: 'Num', home1: 123 });
  assert.strictEqual(res.status, 201);
  assert.strictEqual((await res.json()).home1, '123');
  const xml = await fetch(`${base}/phonebook.xml`);
  assert.strictEqual(xml.status, 200);
  assert.match(await xml.text(), /home1="123"/);
});

test('fields that are neither text nor number are refused', async () => {
  for (const bad of [{ surname: { a: 1 } }, { home1: ['1'] }, { name: true }]) {
    const res = await send('POST', '/api/entries', bad);
    assert.strictEqual(res.status, 400, JSON.stringify(bad));
    assert.ok((await res.json()).error);
  }
  assert.ok(!fs.existsSync(file('phonebook.json')));
});

test('a refused update leaves the contact as it was', async () => {
  write('phonebook.json', { entries: [{ id: '1', ...contact('Old') }] });
  assert.strictEqual((await send('PUT', '/api/entries/1', { surname: [] })).status, 400);
  assert.strictEqual(stored()[0].surname, 'Old');
});

test('a stored phonebook with numbers instead of text still reaches the phones', async () => {
  write('phonebook.json', { entries: [{ id: '1', surname: 'Old', home1: 55 }, null] });
  const res = await fetch(`${base}/phonebook.xml`);
  assert.strictEqual(res.status, 200);
  assert.match(await res.text(), /surname="Old".*home1="55"/);
});

// --- requests ---

test('invalid JSON gets a JSON error without a stack trace', async () => {
  const res = await send('POST', '/api/entries', '{bad');
  assert.strictEqual(res.status, 400);
  assert.match(res.headers.get('content-type'), /application\/json/);
  assert.ok(!(await res.text()).includes('node_modules'));
});

test('requests without a body get a 400', async () => {
  for (const [method, url] of [
    ['DELETE', '/api/entries'], ['POST', '/api/import-confirm'], ['POST', '/api/gigaset/test']
  ]) {
    assert.strictEqual((await send(method, url)).status, 400, `${method} ${url}`);
  }
});

test('a repeated search parameter does not fail', async () => {
  assert.strictEqual((await fetch(`${base}/api/entries?search=a&search=b`)).status, 200);
});

// --- import ---

test('imports a phonebook with 2000 contacts', async () => {
  const newEntries = Array.from({ length: 2000 }, (_, i) =>
    contact(`Name ${i}`, { mobile1: `+4917600000${i}` }));
  const res = await send('POST', '/api/import-confirm', { newEntries, duplicates: [] });
  assert.strictEqual(res.status, 200);
  assert.strictEqual((await res.json()).imported, 2000);
});

test('an import with something that is not a contact is refused as a whole', async () => {
  const res = await upload('/api/import-json', 'a.json', JSON.stringify({ entries: [contact('A'), null] }));
  assert.strictEqual(res.status, 400);
  assert.ok(!fs.existsSync(file('phonebook.json')));
  assert.strictEqual((await upload('/api/import-json', 'a.json', 'null')).status, 400);
});

test('preview keeps every contact that matches the same existing one', async () => {
  write('phonebook.json', { entries: [{ id: '1', ...contact('Old', { home1: '5' }) }] });
  const res = await upload('/api/import-preview', 'a.json', JSON.stringify({
    entries: [contact('P', { home1: '5' }), contact('Q', { home1: '5' })]
  }));
  const body = await res.json();
  assert.deepStrictEqual(body.duplicates.map(d => d.imported.surname), ['P', 'Q']);
});

test('an import that fails half way changes nothing', async () => {
  write('phonebook.json', { entries: [{ id: '1', ...contact('Old') }] });
  const res = await send('POST', '/api/import-confirm', {
    newEntries: [contact('New')],
    duplicates: [{ imported: null, existing: null, strategy: 'replace' }],
    perDuplicate: true
  });
  assert.strictEqual(res.status, 400);
  assert.deepStrictEqual(stored().map(e => e.surname), ['Old']);
});

test('merge fills empty fields of the stored contact and never overwrites', async () => {
  write('phonebook.json', { entries: [{ id: '1', ...contact('Old', { home1: '1' }) }] });
  const stale = { id: '1', ...contact('Old') }; // the browser still shows an empty home1
  const res = await send('POST', '/api/import-confirm', {
    newEntries: [],
    duplicates: [{ imported: contact('Old', { home1: '9', mobile1: '2' }), existing: stale, strategy: 'merge' }],
    perDuplicate: true
  });
  assert.strictEqual((await res.json()).imported, 1);
  assert.strictEqual(stored()[0].home1, '1');
  assert.strictEqual(stored()[0].mobile1, '2');
});

test('contacts deleted in the meantime are not counted as imported', async () => {
  write('phonebook.json', { entries: [] });
  const res = await send('POST', '/api/import-confirm', {
    newEntries: [],
    duplicates: [{ imported: contact('A'), existing: { id: 'gone' }, strategy: 'replace' }],
    perDuplicate: true
  });
  assert.strictEqual((await res.json()).imported, 0);
});

// --- data files ---

test('a damaged settings file is never overwritten', async () => {
  const damaged = '{"localCountryCode":"+49","gigaset":{"deviceUrl":"htt';
  write('settings.json', damaged);
  const res = await send('PUT', '/api/settings', { removeSpaces: true });
  assert.strictEqual(res.status, 500);
  assert.match((await res.json()).error, /settings\.json/);
  assert.strictEqual(fs.readFileSync(file('settings.json'), 'utf8'), damaged);
});

test('contacts can still be edited while the settings file is damaged', async () => {
  write('settings.json', '{');
  assert.strictEqual((await send('POST', '/api/entries', { surname: 'A' })).status, 201);
});

test('a damaged phonebook is never overwritten and the error names the file', async () => {
  for (const damaged of ['{"entries":[{"id"', '{}', 'null']) {
    write('phonebook.json', damaged);
    const res = await send('POST', '/api/entries', { surname: 'A' });
    assert.strictEqual(res.status, 500);
    assert.match((await res.json()).error, /phonebook\.json/);
    assert.strictEqual(fs.readFileSync(file('phonebook.json'), 'utf8'), damaged);
  }
});

test('a damaged timestamp file does not stop a save', async () => {
  write('timestamps.json', 'null');
  assert.strictEqual((await send('POST', '/api/entries', { surname: 'A' })).status, 201);
});

// --- settings ---

test('invalid settings are refused', async () => {
  for (const bad of [
    { localCountryCode: 49 }, { localCountryCode: 'Germany' }, { removeSpaces: 'yes' },
    { gigaset: null }, { gigaset: { deviceUrl: 5 } }
  ]) {
    assert.strictEqual((await send('PUT', '/api/settings', bad)).status, 400, JSON.stringify(bad));
  }
  assert.ok(!fs.existsSync(file('settings.json')));
});

test('without a country code nothing is reported as convertible', async () => {
  write('settings.json', { phoneFormatConversion: true });
  write('phonebook.json', { entries: [{ id: '1', ...contact('A', { home1: '+34 1' }) }] });
  const status = await (await fetch(`${base}/api/entries/conversion-status`)).json();
  assert.strictEqual(status.unconvertedCount, 0);
  assert.strictEqual(status.isConfigured, false);
});

test('converts all contacts', async () => {
  write('settings.json', { phoneFormatConversion: true, localCountryCode: '+49' });
  write('phonebook.json', { entries: [
    { id: '1', ...contact('A', { home1: '+49301' }) }, { id: '2', ...contact('B', { home1: '0302' }) }
  ] });
  const res = await (await send('POST', '/api/entries/convert-all')).json();
  assert.deepStrictEqual(res, { convertedCount: 1, totalCount: 2 });
  assert.deepStrictEqual(stored().map(e => e.home1), ['0301', '0302']);
});

test('a contact with the same number twice is not its own duplicate', async () => {
  write('phonebook.json', { entries: [{ id: '1', ...contact('A', { home1: '5', mobile1: '5' }) }] });
  const { duplicates } = await (await fetch(`${base}/api/entries/find-duplicates`)).json();
  assert.deepStrictEqual(duplicates, []);
});

// --- phonebook.xml revalidation ---

test('answers 304 to its own Last-Modified', async () => {
  await send('POST', '/api/entries', { surname: 'A' });
  const lastModified = (await fetch(`${base}/phonebook.xml`)).headers.get('last-modified');
  const res = await fetch(`${base}/phonebook.xml`, { headers: { 'If-Modified-Since': lastModified } });
  assert.strictEqual(res.status, 304);
});

test('a changed ETag wins over If-Modified-Since', async () => {
  await send('POST', '/api/entries', { surname: 'A' });
  const res = await fetch(`${base}/phonebook.xml`, { headers: {
    'If-None-Match': '"old"', 'If-Modified-Since': new Date(Date.now() + 60000).toUTCString()
  } });
  assert.strictEqual(res.status, 200);
});

test('a phonebook file replaced by hand gets a new Last-Modified', async () => {
  write('timestamps.json', { phonebookModified: Date.now() - 86400000, gigasetRefreshed: null });
  write('phonebook.json', { entries: [{ id: '1', ...contact('Restored') }] });
  const lastModified = (await fetch(`${base}/phonebook.xml`)).headers.get('last-modified');
  assert.ok(Date.now() - new Date(lastModified) < 60000);
});

// --- Gigaset refresh ---

test('a change during the refresh still asks for another refresh', async () => {
  const device = http.createServer(async (req, res) => {
    if (req.url.includes('refreshPhonebook')) {
      await send('POST', '/api/entries', { surname: 'Late' });
      await new Promise(resolve => setTimeout(resolve, 20));
    }
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify({ token: 't' }));
  });
  await new Promise(resolve => device.listen(0, '127.0.0.1', resolve));
  try {
    await send('PUT', '/api/settings', { gigaset: {
      deviceUrl: `http://127.0.0.1:${device.address().port}`, username: 'admin', password: 'x'
    } });
    assert.strictEqual((await (await send('POST', '/api/gigaset/refresh')).json()).success, true);
    assert.strictEqual((await (await fetch(`${base}/api/gigaset/status`)).json()).needsRefresh, true);
  } finally {
    device.close();
    device.closeAllConnections();
  }
});
