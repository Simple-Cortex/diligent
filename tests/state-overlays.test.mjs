import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { ROOT } from './helpers.mjs';

const REGISTRY = join(ROOT, 'authorities', 'registry.json');
const SCHEMA_FILE = join(ROOT, 'schemas', 'authority-registry.schema.json');
const STATE_IDS = ['A70', 'A71', 'A72', 'A73', 'A74', 'A75', 'A76', 'A77'];

async function loadRegistry() {
  return JSON.parse(await readFile(REGISTRY, 'utf8'));
}

async function loadSchema() {
  return JSON.parse(await readFile(SCHEMA_FILE, 'utf8'));
}

test('A70 through A77 exist, appear exactly once, and no id is duplicated globally', async () => {
  const reg = await loadRegistry();
  for (const id of STATE_IDS) {
    const matches = reg.authorities.filter(a => a.authority_id === id);
    assert.equal(matches.length, 1, `${id} must appear exactly once, found ${matches.length}`);
  }
  // Global uniqueness: every authority_id in the entire registry is unique.
  const allIds = reg.authorities.map(a => a.authority_id);
  const seen = new Map();
  for (const id of allIds) {
    if (seen.has(id)) {
      assert.fail(`duplicate authority_id "${id}" appears at positions ${seen.get(id)} and ${allIds.indexOf(id)}`);
    }
    seen.set(id, allIds.indexOf(id));
  }
});

test('state overlay authorities have source_review_status "research"', async () => {
  const reg = await loadRegistry();
  for (const id of STATE_IDS) {
    const rec = reg.authorities.find(a => a.authority_id === id);
    assert.equal(rec.source_review_status, 'research',
      `${id}: source_review_status must be research`);
  }
});

test('state overlay authorities have source_verified_at "2026-11-01"', async () => {
  const reg = await loadRegistry();
  for (const id of STATE_IDS) {
    const rec = reg.authorities.find(a => a.authority_id === id);
    assert.equal(rec.source_verified_at, '2026-11-01',
      `${id}: source_verified_at must be 2026-11-01`);
  }
});

test('state overlay authorities have kind in schema enum', async () => {
  const reg = await loadRegistry();
  const schema = await loadSchema();
  const allowedKinds = schema.$defs.authority.properties.kind.enum;
  for (const id of STATE_IDS) {
    const rec = reg.authorities.find(a => a.authority_id === id);
    assert.ok(allowedKinds.includes(rec.kind),
      `${id}: kind "${rec.kind}" must be in schema enum [${allowedKinds.join(', ')}]`);
  }
});

test('state overlay authorities have status "active"', async () => {
  const reg = await loadRegistry();
  for (const id of STATE_IDS) {
    const rec = reg.authorities.find(a => a.authority_id === id);
    assert.equal(rec.status, 'active',
      `${id}: status must be active`);
  }
});

test('state overlay authority official_url is https URI or null', async () => {
  const reg = await loadRegistry();
  for (const id of STATE_IDS) {
    const rec = reg.authorities.find(a => a.authority_id === id);
    const url = rec.official_url;
    if (url === null) continue;
    assert.ok(typeof url === 'string' && url.startsWith('https://'),
      `${id}: official_url must be https URI or null, got "${url}"`);
  }
});

test('state overlay authority version_url is https URI or null', async () => {
  const reg = await loadRegistry();
  for (const id of STATE_IDS) {
    const rec = reg.authorities.find(a => a.authority_id === id);
    const url = rec.version_url;
    if (url === null) continue;
    assert.ok(typeof url === 'string' && url.startsWith('https://'),
      `${id}: version_url must be https URI or null, got "${url}"`);
  }
});

test('A70 transition_dates includes 2024-07-01', async () => {
  const reg = await loadRegistry();
  const a70 = reg.authorities.find(a => a.authority_id === 'A70');
  assert.ok(a70, 'A70 must exist');
  assert.ok(Array.isArray(a70.transition_dates), 'A70.transition_dates must be an array');
  const dates = a70.transition_dates.map(t => t.date).filter(Boolean);
  assert.ok(dates.includes('2024-07-01'),
    'A70 must include transition date 2024-07-01');
});

test('A75 has kind agency_policy and transition date 2013-01-01', async () => {
  const reg = await loadRegistry();
  const a75 = reg.authorities.find(a => a.authority_id === 'A75');
  assert.ok(a75, 'A75 must exist');
  assert.equal(a75.kind, 'agency_policy', 'A75 kind must be agency_policy');
  const dates = a75.transition_dates.map(t => t.date).filter(Boolean);
  assert.ok(dates.includes('2013-01-01'),
    'A75 must include transition date 2013-01-01');
});

test('A76 official_url is null with explanatory note', async () => {
  const reg = await loadRegistry();
  const a76 = reg.authorities.find(a => a.authority_id === 'A76');
  assert.ok(a76, 'A76 must exist');
  assert.strictEqual(a76.official_url, null, 'A76 official_url must be null');
  assert.ok(typeof a76.notes === 'string' && a76.notes.length > 0,
    'A76 must have an explanatory note about missing URL');
  assert.ok(a76.notes.toLowerCase().includes('not source-verified'),
    'A76 note should say not source-verified');
});
