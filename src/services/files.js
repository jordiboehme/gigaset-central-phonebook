const fs = require('fs');
const path = require('path');
const { AppError } = require('./errors');

const DATA_DIR = process.env.DATA_DIR || path.join(process.cwd(), 'data');

const dataFile = name => path.join(DATA_DIR, name);

/**
 * Replace a file in one step. The content is flushed to the disk before the
 * rename, so a crash or power cut leaves either the old or the new file.
 */
function writeFileAtomic(file, content) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmpFile = file + '.tmp';
  const fd = fs.openSync(tmpFile, 'w');
  try {
    fs.writeFileSync(fd, content, 'utf8');
    fs.fsyncSync(fd);
  } finally {
    fs.closeSync(fd);
  }
  fs.renameSync(tmpFile, file);
}

function writeJson(file, data) {
  writeFileAtomic(file, JSON.stringify(data, null, 2));
}

/**
 * Read a JSON object from a file. Returns null if the file doesn't exist and
 * throws if it is damaged, so nobody mistakes a damaged file for an empty one.
 */
function readJson(file, isValid = () => true) {
  let content;
  try {
    content = fs.readFileSync(file, 'utf8');
  } catch (error) {
    if (error.code === 'ENOENT') return null;
    throw error;
  }
  let data;
  try {
    data = JSON.parse(content);
  } catch {
    data = null;
  }
  if (data === null || typeof data !== 'object' || Array.isArray(data) || !isValid(data)) {
    throw new AppError(500,
      `The file ${path.basename(file)} is damaged and was not changed. Repair it or restore a backup.`);
  }
  return data;
}

module.exports = { dataFile, writeFileAtomic, writeJson, readJson };
