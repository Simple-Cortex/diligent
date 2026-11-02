import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { buildInitialFacts } from '../scripts/lib/scope-facts.mjs';
import { knownFactIds, assertKnownFacts } from '../scripts/lib/orchestrate/facts.mjs';
import { ROOT } from './helpers.mjs';

const STATE_PROFILE = 'profiles/us-state-local-ada-title-ii.json';

test('the us-state-local-ada-title-ii profile lists entity_state and entity_type in required_facts', async () => {
  const raw = await readFile(join(ROOT, STATE_PROFILE), 'utf8');
  const profile = JSON.parse(raw);
  const rf = profile.required_facts;
  assert.ok(rf.includes('entity_state'), `${STATE_PROFILE} required_facts must include entity_state`);
  assert.ok(rf.includes('entity_type'), `${STATE_PROFILE} required_facts must include entity_type`);
});

test('buildInitialFacts() carries entity_state and entity_type with non-empty questions', () => {
  const facts = buildInitialFacts();
  const byId = new Map(facts.map(f => [f.fact_id, f]));
  const es = byId.get('entity_state');
  const et = byId.get('entity_type');
  assert.ok(es, 'initial facts must contain entity_state');
  assert.ok(et, 'initial facts must contain entity_type');
  assert.ok(typeof es.question === 'string' && es.question.length > 0, 'entity_state must have a non-empty question');
  assert.ok(typeof et.question === 'string' && et.question.length > 0, 'entity_type must have a non-empty question');
  assert.equal(es.group, 'government_owner', 'entity_state must be in the government_owner group');
  assert.equal(et.group, 'government_owner', 'entity_type must be in the government_owner group');
});

test('the government_owner fact catalog entry shape includes both ids', () => {
  // Derive government_owner entries from the built facts set
  const gov = buildInitialFacts().filter(f => f.group === 'government_owner');
  const ids = gov.map(f => f.fact_id);
  assert.ok(ids.includes('entity_state'), 'government_owner must carry entity_state');
  assert.ok(ids.includes('entity_type'), 'government_owner must carry entity_type');
});

async function loadStateProfile() {
  return JSON.parse(await readFile(join(ROOT, STATE_PROFILE), 'utf8'));
}

test('knownFactIds for the state/local profile includes both new ids', async () => {
  const known = knownFactIds({ profile: await loadStateProfile(), packs: [] });
  assert.ok(known.has('entity_state'));
  assert.ok(known.has('entity_type'));
});

test('assertKnownFacts does not throw when both facts are supplied for this profile', async () => {
  const profile = await loadStateProfile();
  const known = knownFactIds({ profile, packs: [] });
  assert.doesNotThrow(() => {
    assertKnownFacts({ entity_state: 'CO', entity_type: 'local_government' }, known, 'us-state-local-ada-title-ii');
  }, 'assertKnownFacts should accept entity_state and entity_type values');
});
