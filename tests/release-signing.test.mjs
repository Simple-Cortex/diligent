/** The release workflow helpers (.github/scripts/release-sign.mjs): archive check and signing guards. */
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { execFile, execFileSync } from 'node:child_process';
import { generateKeyPairSync } from 'node:crypto';
import { mkdir, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { ROOT, withTemp } from './helpers.mjs';

const SCRIPT = join(ROOT, '.github', 'scripts', 'release-sign.mjs');
const sh = (args, env = {}) => new Promise(resolve => execFile(process.execPath, [SCRIPT, ...args], { env: { ...process.env, DILIGENT_RELEASE_SIGNING_KEY: '', ...env } }, (error, stdout, stderr) => resolve({ code: error ? error.code : 0, stdout, stderr })));

test('release workflow tar flags produce an archive the installer parser accepts', async () => {
  await withTemp(async tmp => {
    const name = 'diligent-rs-9.9.9-x86_64-unknown-linux-gnu';
    await mkdir(join(tmp, 'dist', name, 'licenses', 'axe-core'), { recursive: true });
    await writeFile(join(tmp, 'dist', name, 'diligent-rs'), '#!/bin/sh\necho 9.9.9\n');
    await writeFile(join(tmp, 'dist', name, 'licenses', 'axe-core', 'LICENSE'), 'MPL\n');
    execFileSync('tar', ['--no-xattrs', '--format=ustar', '-C', join(tmp, 'dist'), '-czf', join(tmp, 'dist', `${name}.tar.gz`), name], { env: { ...process.env, COPYFILE_DISABLE: '1' } });
    const ok = await sh(['check-archives', join(tmp, 'dist')]);
    assert.equal(ok.code, 0, ok.stderr);
  });
});

test('check-archives fails on a directory with no archives, and sign refuses without or with the wrong key', async () => {
  await withTemp(async tmp => {
    assert.notEqual((await sh(['check-archives', tmp])).code, 0);
    await writeFile(join(tmp, 'SHA256SUMS'), 'abc  file\n');
    const missing = await sh(['sign', tmp]);
    assert.notEqual(missing.code, 0);
    assert.match(missing.stderr, /DILIGENT_RELEASE_SIGNING_KEY is not set/);
    const wrong = generateKeyPairSync('ed25519').privateKey.export({ type: 'pkcs8', format: 'pem' });
    const mismatch = await sh(['sign', tmp], { DILIGENT_RELEASE_SIGNING_KEY: wrong });
    assert.notEqual(mismatch.code, 0);
    assert.match(mismatch.stderr, /does not match the shipped public key/);
    const rsa = generateKeyPairSync('rsa', { modulusLength: 2048 }).privateKey.export({ type: 'pkcs8', format: 'pem' });
    assert.match((await sh(['sign', tmp], { DILIGENT_RELEASE_SIGNING_KEY: rsa })).stderr, /not an Ed25519 key/);
  });
});
