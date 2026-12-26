#!/usr/bin/env node
/**
 * Release helpers run by .github/workflows/release.yml (never shipped in the npm package).
 *   node release-sign.mjs check-archives <dir>   every *.tar.gz in <dir> passes the installer's strict tar parser
 *   node release-sign.mjs sign <dir>             sign <dir>/SHA256SUMS with $DILIGENT_RELEASE_SIGNING_KEY (Ed25519, PKCS8 PEM),
 *                                                write <dir>/SHA256SUMS.sig (base64 of the raw 64-byte signature), and
 *                                                refuse unless it verifies under keys/release-signing-ed25519.pub.pem
 */
import { createPrivateKey, sign } from 'node:crypto';
import { readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { inspectArchive, releasePublicKeys, verifySignature } from '../../scripts/lib/engine-install.mjs';

const fail = message => { console.error(`release-sign: ${message}`); process.exit(1); };
const [command, dir] = process.argv.slice(2);
if (!dir) fail('usage: release-sign.mjs check-archives|sign <dir>');

if (command === 'check-archives') {
  const archives = readdirSync(dir).filter(name => name.endsWith('.tar.gz'));
  if (archives.length === 0) fail(`no .tar.gz archives in ${dir}`);
  for (const name of archives) {
    const result = inspectArchive(readFileSync(join(dir, name)));
    if (!result.ok) fail(`${name}: ${result.reason}`);
    console.log(`ok ${name}`);
  }
} else if (command === 'sign') {
  const pem = process.env.DILIGENT_RELEASE_SIGNING_KEY;
  if (!pem) fail('DILIGENT_RELEASE_SIGNING_KEY is not set; refusing to publish an unsigned release');
  let key;
  try { key = createPrivateKey(pem); } catch { fail('DILIGENT_RELEASE_SIGNING_KEY is not a readable PEM private key'); }
  if (key.asymmetricKeyType !== 'ed25519') fail('DILIGENT_RELEASE_SIGNING_KEY is not an Ed25519 key');
  const sums = readFileSync(join(dir, 'SHA256SUMS'));
  const signature = sign(null, sums, key).toString('base64');
  if (!verifySignature(sums, signature, releasePublicKeys({}).keys)) fail('the signature does not verify under keys/release-signing-ed25519.pub.pem; the secret does not match the shipped public key');
  writeFileSync(join(dir, 'SHA256SUMS.sig'), `${signature}\n`);
  console.log('signed SHA256SUMS; verified against the shipped public key');
} else fail(`unknown command "${command}"`);
