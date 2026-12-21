const express = require('express');
const storage = require('../services/storage');
const xml = require('../services/xml');
const cache = require('../services/cache');

const router = express.Router();

/**
 * Does the client already have this version? The ETag decides if the client
 * sent one. HTTP dates only have seconds, so compare without milliseconds.
 */
function isUnchanged(req, cached) {
  const ifNoneMatch = req.get('If-None-Match');
  if (ifNoneMatch) {
    return ifNoneMatch.split(',').some(tag => {
      const value = tag.trim().replace(/^W\//, '');
      return value === '*' || value === `"${cached.eTag}"`;
    });
  }
  const since = Date.parse(req.get('If-Modified-Since') || '');
  return since >= Math.floor(cached.lastModified.getTime() / 1000) * 1000;
}

// GET /phonebook.xml - Serve XML for Gigaset devices
router.get('/phonebook.xml', (req, res) => {
  try {
    let cached = cache.get();

    // Generate and cache XML if not cached
    if (!cached) {
      const entries = storage.getAllEntries();
      const xmlContent = xml.generatePhonebookXml(entries);
      // Use the persisted modification time so Last-Modified survives
      // restarts and devices don't re-download an unchanged phonebook
      cached = cache.set(xmlContent, storage.getLastModified());
    }

    // Set caching headers
    res.setHeader('ETag', `"${cached.eTag}"`);
    res.setHeader('Last-Modified', cached.lastModified.toUTCString());
    res.setHeader('Cache-Control', 'public, max-age=60');

    if (isUnchanged(req, cached)) {
      return res.status(304).end();
    }

    res.setHeader('Content-Type', 'application/xml; charset=utf-8');
    res.send(cached.xml);
  } catch (error) {
    console.error('Failed to generate phonebook:', error);
    res.status(500).send('<?xml version="1.0" encoding="utf-8"?><error>Failed to generate phonebook</error>');
  }
});

module.exports = router;
