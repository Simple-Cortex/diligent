/**
 * Engine auto-install. No test reaches the network:
 * every download goes to a loopback server started here.
 */
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { createHash, generateKeyPairSync, sign } from 'node:crypto';
import { existsSync, mkdtempSync, writeFileSync } from 'node:fs';
import { chmod, mkdir, readdir, stat, utimes, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { createServer } from 'node:http';
import { dirname, join } from 'node:path';
import { gzipSync } from 'node:zlib';
import { VERSION, ROOT, run, withTemp } from './helpers.mjs';
import { AUTO_TIMEOUT_MS, EXPLICIT_TIMEOUT_MS, installEngine, inspectArchive, managedBinary, releasePublicKeys, releaseTarget, resolveEngine, resolveTimeoutMs, verifySignature } from '../scripts/lib/engine-install.mjs';
import { ensureEngine } from '../scripts/lib/orchestrate/engine.mjs';
import { renderReport } from '../scripts/report.mjs';

// An ephemeral signing key. The packaged public key is never used by these tests.
const KEYS = generateKeyPairSync('ed25519');
const OTHER_KEYS = generateKeyPairSync('ed25519');
const KEY_DIR = mkdtempSync(join(tmpdir(), 'diligent-keys-'));
const PUBKEY_FILE = join(KEY_DIR, 'pub.pem');
writeFileSync(PUBKEY_FILE, KEYS.publicKey.export({ type: 'spki', format: 'pem' }));
const signSums = (text, key = KEYS.privateKey) => sign(null, Buffer.from(text), key).toString('base64');

const TARGET = 'x86_64-unknown-linux-gnu';
const HOST_TARGET = releaseTarget();
const hostTest = HOST_TARGET ? test : test.skip;
const ARCHIVE = `diligent-rs-${VERSION}-${TARGET}.tar.gz`;
const STAND_IN = version => `#!/bin/sh
case "$1" in
  protocol-version) echo 1 ;;
  --version) echo "${version}" ;;
  *) echo "stand-in ran: $*" ;;
esac
`;

/** A minimal ustar writer so tests can build hostile archives that system tar refuses to create. */
function tar(entries) {
  const blocks = [];
  for (const { name, type = '0', data = '', link = '' } of entries) {
    const body = Buffer.from(data);
    const header = Buffer.alloc(512);
    header.write(name, 0, 100);
    header.write('0000755\0', 100);
    header.write('0000000\0', 108);
    header.write('0000000\0', 116);
    header.write(`${body.length.toString(8).padStart(11, '0')}\0`, 124);
    header.write('00000000000\0', 136);
    header.write('        ', 148);
    header.write(type, 156);
    header.write(link, 157, 100);
    header.write('ustar\0', 257);
    header.write('00', 263);
    header.write(`${[...header].reduce((sum, byte) => sum + byte, 0).toString(8).padStart(6, '0')}\0 `, 148);
    blocks.push(header);
    if (body.length) { blocks.push(body, Buffer.alloc((512 - (body.length % 512)) % 512)); }
  }
  blocks.push(Buffer.alloc(1024));
  return gzipSync(Buffer.concat(blocks));
}

const goodArchive = (version = VERSION, name = `diligent-rs-${VERSION}-${TARGET}`) => tar([
  { name: `${name}/`, type: '5' },
  { name: `${name}/diligent-rs`, data: STAND_IN(version) },
  { name: `${name}/LICENSE`, data: 'MIT\n' }
]);
const sums = (archive, name = ARCHIVE) => `${createHash('sha256').update(archive).digest('hex')}  ${name}\n`;

/** A loopback "release" server. `routes` maps a path to { status, body } or a function (req, res). */
async function releaseServer(routes) {
  const hits = [];
  const sockets = new Set();
  const server = createServer((req, res) => {
    hits.push(req.url);
    const route = routes[req.url];
    if (typeof route === 'function') return route(req, res);
    if (!route) { res.statusCode = 404; return res.end('missing'); }
    res.statusCode = route.status ?? 200;
    res.end(route.body);
  });
  server.on('connection', socket => { sockets.add(socket); socket.on('close', () => sockets.delete(socket)); });
  await new Promise(resolve => server.listen(0, '127.0.0.1', resolve));
  return {
    base: `http://127.0.0.1:${server.address().port}`,
    hits,
    close: () => new Promise(resolve => { for (const socket of sockets) socket.destroy(); server.close(resolve); })
  };
}

const releaseRoutes = (archive, sumsText = sums(archive), signature = signSums(sumsText)) => ({ [`/${ARCHIVE}`]: { body: archive }, '/SHA256SUMS': { body: sumsText }, '/SHA256SUMS.sig': { body: signature } });
const noEngineEnv = (tmp, base, extra = {}) => ({
  DILIGENT_RS_BIN: '', XDG_DATA_HOME: join(tmp, 'xdg'), HOME: tmp, PATH: `${dirname(process.execPath)}:/usr/bin:/bin`, DILIGENT_RELEASE_BASE: base, DILIGENT_RELEASE_PUBKEY_FILE: PUBKEY_FILE, ...extra
});
const installOpts = (tmp, base, extra = {}) => ({ env: { XDG_DATA_HOME: join(tmp, 'xdg'), HOME: tmp, DILIGENT_RELEASE_BASE: base, DILIGENT_RELEASE_PUBKEY_FILE: PUBKEY_FILE }, platform: 'linux', arch: 'x64', log: () => {}, ...extra });
const managedFiles = async tmp => {
  const root = join(tmp, 'xdg', 'diligent');
  if (!existsSync(root)) return [];
  const out = [];
  const walk = async dir => { for (const entry of await readdir(dir, { withFileTypes: true })) { const path = join(dir, entry.name); if (entry.isDirectory()) await walk(path); else if (entry.name !== '.auto-install-failed') out.push(path); } };
  await walk(root);
  return out;
};
async function standIn(path, version = VERSION) {
  await mkdir(dirname(path), { recursive: true });
  await writeFile(path, STAND_IN(version));
  await chmod(path, 0o755);
  return path;
}

hostTest('first run with no engine installs from the release server, prints both lines and uses the new binary', async () => {
  const archive = goodArchive(VERSION, `diligent-rs-${VERSION}-${HOST_TARGET}`);
  const name = `diligent-rs-${VERSION}-${HOST_TARGET}.tar.gz`;
  const sumsText = sums(archive, name);
  const server = await releaseServer({ [`/${name}`]: { body: archive }, '/SHA256SUMS': { body: sumsText }, '/SHA256SUMS.sig': { body: signSums(sumsText) } });
  try {
    await withTemp(async tmp => {
      const result = await run('bin/diligent.mjs', ['rules', 'validate'], { env: noEngineEnv(tmp, server.base) });
      assert.equal(result.code, 0, result.stderr);
      const installed = join(tmp, 'xdg', 'diligent', 'engine', VERSION, 'diligent-rs');
      assert.ok(result.stderr.includes(`diligent: installing the engine diligent-rs ${VERSION} for ${HOST_TARGET} (one time) from ${server.base}/${name}`), result.stderr);
      assert.ok(result.stderr.includes(`diligent: engine installed at ${installed}`), result.stderr);
      assert.match(result.stdout, /stand-in ran: rules validate/);
      assert.ok(((await stat(installed)).mode & 0o777) === 0o755);
      assert.deepEqual(await managedFiles(tmp), [installed]);
      assert.equal(server.hits.length, 3);
      // The second run finds it and downloads nothing.
      const again = await run('bin/diligent.mjs', ['rules', 'validate'], { env: noEngineEnv(tmp, server.base) });
      assert.equal(again.code, 0);
      assert.doesNotMatch(again.stderr, /installing the engine/);
      assert.equal(server.hits.length, 3);
    });
  } finally { await server.close(); }
});

test('a checksum mismatch, a missing SHA256SUMS line and a wrong --version each refuse and leave no file', async () => {
  const archive = goodArchive();
  const cases = {
    'checksum mismatch': { routes: releaseRoutes(archive, `${'0'.repeat(64)}  ${ARCHIVE}\n`), reason: /checksum/i },
    'missing line': { routes: releaseRoutes(archive, `${createHash('sha256').update(archive).digest('hex')}  other.tar.gz\n`), reason: /SHA256SUMS/ },
    'missing SHA256SUMS': { routes: { [`/${ARCHIVE}`]: { body: archive } }, reason: /SHA256SUMS/ },
    'wrong version': { routes: releaseRoutes(goodArchive('9.9.9')), reason: /9\.9\.9/ }
  };
  for (const [label, { routes, reason }] of Object.entries(cases)) {
    const server = await releaseServer(routes);
    try {
      await withTemp(async tmp => {
        const lines = [];
        const result = await installEngine({ ...installOpts(tmp, server.base), log: line => lines.push(line) });
        assert.equal(result.ok, false, label);
        assert.match(result.reason, reason, label);
        assert.deepEqual(await managedFiles(tmp), [], label);
        assert.equal(existsSync(managedBinary(VERSION, { XDG_DATA_HOME: join(tmp, 'xdg') })), false, label);
      });
    } finally { await server.close(); }
  }
});

test('hostile archives are refused before anything is written: .. path, absolute path, symlink, hardlink, two binaries, no binary', async () => {
  const dir = `diligent-rs-${VERSION}-${TARGET}`;
  const bin = { name: `${dir}/diligent-rs`, data: STAND_IN(VERSION) };
  const cases = {
    'dotdot': tar([bin, { name: '../evil', data: 'x' }]),
    'dotdot inside': tar([bin, { name: `${dir}/../../evil`, data: 'x' }]),
    'absolute': tar([bin, { name: '/tmp/evil', data: 'x' }]),
    'symlink': tar([bin, { name: `${dir}/link`, type: '2', link: '/etc/passwd' }]),
    'hardlink': tar([bin, { name: `${dir}/hard`, type: '1', link: `${dir}/diligent-rs` }]),
    'two binaries': tar([bin, { name: `${dir}/bin/diligent-rs`, data: STAND_IN(VERSION) }]),
    'binary is a symlink': tar([{ name: `${dir}/diligent-rs`, type: '2', link: '/bin/sh' }]),
    'no binary': tar([{ name: `${dir}/LICENSE`, data: 'MIT' }])
  };
  for (const [label, archive] of Object.entries(cases)) {
    const server = await releaseServer(releaseRoutes(archive));
    try {
      await withTemp(async tmp => {
        const result = await installEngine(installOpts(tmp, server.base));
        assert.equal(result.ok, false, label);
        assert.match(result.reason, /archive/i, label);
        assert.deepEqual(await managedFiles(tmp), [], label);
        assert.equal(existsSync(join(tmp, 'evil')), false, label);
      });
    } finally { await server.close(); }
  }
});

test('DILIGENT_AUTO_INSTALL=0 and DILIGENT_ENGINE=node make no request', async () => {
  const server = await releaseServer(releaseRoutes(goodArchive()));
  try {
    await withTemp(async tmp => {
      const result = await run('bin/diligent.mjs', ['rules', 'validate'], { env: noEngineEnv(tmp, server.base, { DILIGENT_AUTO_INSTALL: '0' }) });
      assert.equal(result.code, 0, result.stderr);
      assert.match(result.stderr, /diligent: no engine installed, so 0 automated checks will run\. Run "diligent engine install" or see docs\/install\.md\./);
      assert.doesNotMatch(result.stderr, /installing the engine/);
      assert.deepEqual(await managedFiles(tmp), []);
    });
    assert.equal(server.hits.length, 0);
  } finally { await server.close(); }
});

test('an explicit DILIGENT_RS_BIN that does not work never triggers a download', async () => {
  const server = await releaseServer(releaseRoutes(goodArchive()));
  try {
    await withTemp(async tmp => {
      const result = await run('bin/diligent.mjs', ['rules', 'validate'], { env: noEngineEnv(tmp, server.base, { DILIGENT_RS_BIN: '/nonexistent/diligent-rs' }) });
      assert.equal(result.code, 0, result.stderr);
      assert.match(result.stderr, /no engine installed/);
    });
    assert.equal(server.hits.length, 0);
  } finally { await server.close(); }
});

test('an unsupported platform gets a message naming the supported ones and makes no request', async () => {
  const server = await releaseServer(releaseRoutes(goodArchive()));
  try {
    for (const [platform, arch] of [['win32', 'x64'], ['linux', 'arm64'], ['freebsd', 'x64']]) {
      await withTemp(async tmp => {
        const result = await installEngine({ ...installOpts(tmp, server.base), platform, arch });
        assert.equal(result.ok, false);
        assert.match(result.reason, /aarch64-apple-darwin/);
        assert.match(result.reason, /x86_64-unknown-linux-gnu/);
        assert.match(result.reason, /cargo build --release -p diligent-cli --locked/);
        assert.deepEqual(await managedFiles(tmp), []);
      });
    }
    assert.equal(server.hits.length, 0);
  } finally { await server.close(); }
  assert.equal(releaseTarget({ platform: 'darwin', arch: 'arm64' }), 'aarch64-apple-darwin');
  assert.equal(releaseTarget({ platform: 'darwin', arch: 'x64' }), 'x86_64-apple-darwin');
  assert.equal(releaseTarget({ platform: 'linux', arch: 'x64' }), 'x86_64-unknown-linux-gnu');
  assert.equal(releaseTarget({ platform: 'win32', arch: 'x64' }), null);
});

test('plain http is refused unless the override is a loopback host; non-https redirects are refused', async () => {
  await withTemp(async tmp => {
    const remote = await installEngine(installOpts(tmp, 'http://example.com/release'));
    assert.equal(remote.ok, false);
    assert.match(remote.reason, /https/);
    const ftp = await installEngine(installOpts(tmp, 'ftp://127.0.0.1/release'));
    assert.equal(ftp.ok, false);
  });
  const redirect = await releaseServer({ [`/${ARCHIVE}`]: (req, res) => { res.statusCode = 302; res.setHeader('location', 'http://example.com/evil.tar.gz'); res.end(); } });
  try {
    await withTemp(async tmp => {
      const result = await installEngine(installOpts(tmp, redirect.base));
      assert.equal(result.ok, false);
      assert.match(result.reason, /redirect/i);
      assert.deepEqual(await managedFiles(tmp), []);
    });
  } finally { await redirect.close(); }
});

test('an oversized archive is refused before it is stored', async () => {
  const server = await releaseServer({ [`/${ARCHIVE}`]: (req, res) => { res.setHeader('content-length', String(200 * 1024 * 1024)); res.write('x'); setTimeout(() => res.destroy(), 200); } });
  try {
    await withTemp(async tmp => {
      const result = await installEngine(installOpts(tmp, server.base));
      assert.equal(result.ok, false);
      assert.match(result.reason, /larger than|too large|100 MB/i);
      assert.deepEqual(await managedFiles(tmp), []);
    });
  } finally { await server.close(); }
});

test('a server error or a timeout falls back like today: banner, failure pointer, and the command still works', async () => {
  const broken = await releaseServer({ [`/${ARCHIVE}`]: { status: 500, body: 'boom' }, '/SHA256SUMS': { status: 500, body: 'boom' } });
  const hung = await releaseServer({ [`/${ARCHIVE}`]: () => {}, '/SHA256SUMS': () => {} });
  try {
    for (const [server, extra] of [[broken, {}], [hung, { DILIGENT_DOWNLOAD_TIMEOUT_MS: '300' }]]) {
      await withTemp(async tmp => {
        const withEngine = await run('bin/diligent.mjs', ['rules', 'validate', '--data-root', ROOT], { env: { DILIGENT_RS_BIN: '/nonexistent/diligent-rs' } });
        const result = await run('bin/diligent.mjs', ['rules', 'validate', '--data-root', ROOT], { env: noEngineEnv(tmp, server.base, extra) });
        if (HOST_TARGET) {
          assert.equal(result.code, withEngine.code, result.stderr);
          assert.equal(result.stdout, withEngine.stdout);
          assert.match(result.stderr, /diligent: could not install the engine: /);
          assert.match(result.stderr, /docs\/install\.md/);
          assert.match(result.stderr, /DILIGENT_AUTO_INSTALL=0/);
        }
        assert.match(result.stderr, /no engine installed, so 0 automated checks will run/);
        assert.deepEqual(await managedFiles(tmp), []);
      });
    }
  } finally { await broken.close(); await hung.close(); }
});

test('resolution order is DILIGENT_RS_BIN, then PATH, then the managed install', async () => {
  await withTemp(async tmp => {
    const xdg = join(tmp, 'xdg');
    const base = { XDG_DATA_HOME: xdg, HOME: tmp };
    const managed = await standIn(managedBinary(VERSION, base));
    const onPath = await standIn(join(tmp, 'pathdir', 'diligent-rs'));
    const explicit = await standIn(join(tmp, 'explicit', 'diligent-rs'));
    const all = resolveEngine({ ...base, PATH: dirname(onPath), DILIGENT_RS_BIN: explicit });
    assert.deepEqual([all.ok, all.source, all.binary], [true, 'env', explicit]);
    const viaPath = resolveEngine({ ...base, PATH: dirname(onPath) });
    assert.deepEqual([viaPath.ok, viaPath.source, viaPath.binary], [true, 'path', onPath]);
    const viaManaged = resolveEngine({ ...base, PATH: '/nonexistent' });
    assert.deepEqual([viaManaged.ok, viaManaged.source, viaManaged.binary], [true, 'managed', managed]);
    const none = resolveEngine({ XDG_DATA_HOME: join(tmp, 'empty'), HOME: tmp, PATH: '/nonexistent' });
    assert.equal(none.ok, false);
    const bad = resolveEngine({ ...base, PATH: dirname(onPath), DILIGENT_RS_BIN: '/nonexistent/diligent-rs' });
    assert.equal(bad.ok, false, 'an explicit but broken DILIGENT_RS_BIN does not fall through');
    assert.equal(bad.source, 'env');
    await writeFile(managed, '#!/bin/sh\necho 2\n');
    assert.equal(resolveEngine({ ...base, PATH: '/nonexistent' }).ok, false, 'protocol 2 is not usable');
  });
});

test('engine install is idempotent, --force reinstalls, and a valid existing binary is kept by a concurrent loser', async () => {
  const server = await releaseServer(releaseRoutes(goodArchive()));
  try {
    await withTemp(async tmp => {
      const first = await installEngine(installOpts(tmp, server.base));
      assert.equal(first.ok, true, first.reason);
      assert.equal(server.hits.length, 3);
      const again = await installEngine(installOpts(tmp, server.base));
      assert.deepEqual([again.ok, again.already], [true, true]);
      assert.equal(server.hits.length, 3);
      const forced = await installEngine({ ...installOpts(tmp, server.base), force: true });
      assert.equal(forced.ok, true);
      assert.equal(server.hits.length, 6);
      // Two simultaneous first runs: both succeed, one binary, no stray temp files.
      await withTemp(async other => {
        const [a, b] = await Promise.all([installEngine(installOpts(other, server.base)), installEngine(installOpts(other, server.base))]);
        assert.deepEqual([a.ok, b.ok], [true, true]);
        assert.equal((await managedFiles(other)).length, 1);
      });
    });
  } finally { await server.close(); }
});

test('engine status --json reports the resolved engine and exits 0 or 1', async () => {
  await withTemp(async tmp => {
    const fake = await standIn(join(tmp, 'bin', 'diligent-rs'));
    const ok = await run('bin/diligent.mjs', ['engine', 'status', '--json'], { env: { DILIGENT_RS_BIN: fake, DILIGENT_CHROME: '/nonexistent/chrome', XDG_DATA_HOME: join(tmp, 'xdg') } });
    assert.equal(ok.code, 0, ok.stderr);
    const json = JSON.parse(ok.stdout);
    assert.equal(json.usable, true);
    assert.equal(json.binary, fake);
    assert.equal(json.source, 'env');
    assert.equal(json.binary_version, VERSION);
    assert.equal(json.protocol_version, '1');
    assert.equal(json.expected_version, VERSION);
    assert.equal(json.chrome.found, false);
    assert.ok('target' in json && 'managed_path' in json && 'auto_install' in json);
    const none = await run('bin/diligent.mjs', ['engine', 'status', '--json'], { env: { DILIGENT_RS_BIN: '/nonexistent/diligent-rs', XDG_DATA_HOME: join(tmp, 'xdg') } });
    assert.equal(none.code, 1);
    const missing = JSON.parse(none.stdout);
    assert.equal(missing.usable, false);
    assert.equal(missing.binary, null);
    const human = await run('bin/diligent.mjs', ['engine', 'status'], { env: { DILIGENT_RS_BIN: fake, XDG_DATA_HOME: join(tmp, 'xdg') } });
    assert.equal(human.code, 0);
    assert.match(human.stdout, /env/);
    const bad = await run('bin/diligent.mjs', ['engine', 'nope']);
    assert.equal(bad.code, 2);
  });
});

hostTest('diligent engine install runs the same procedure on demand', async () => {
  const archive = goodArchive(VERSION, `diligent-rs-${VERSION}-${HOST_TARGET}`);
  const name = `diligent-rs-${VERSION}-${HOST_TARGET}.tar.gz`;
  const sumsText = sums(archive, name);
  const server = await releaseServer({ [`/${name}`]: { body: archive }, '/SHA256SUMS': { body: sumsText }, '/SHA256SUMS.sig': { body: signSums(sumsText) } });
  try {
    await withTemp(async tmp => {
      const result = await run('bin/diligent.mjs', ['engine', 'install'], { env: noEngineEnv(tmp, server.base, { DILIGENT_AUTO_INSTALL: '0' }) });
      assert.equal(result.code, 0, result.stderr);
      assert.match(result.stderr, /engine installed at /);
      assert.equal((await managedFiles(tmp)).length, 1);
    });
  } finally { await server.close(); }
});

test('the REPORT.md warning appears only when no engine ran', () => {
  const assessment = {
    schema_version: '1.0.0', run_id: 'run-2026-10-17-abc123', computed_at: '2026-10-17T00:00:00.000Z', overall: 'incomplete', has_incomplete_work: true,
    counts: { selected: 1, applicable: 1, not_applicable: 0, unresolved_applicability: 0, pending: 0, required_instances: 1, executed: 0, reviewed: 0, unsupported: 0 },
    denominators: { applicable: 1, not_applicable: 1, unresolved_applicability: 1, pending: 1, executed: 1, reviewed: 0, unsupported: 1 },
    unresolved: [], failures: [], exceptions: [], ux_findings_ref: null, release_disposition: null, limitations: [], claim_boundary: 'Boundary text.'
  };
  const warning = '0 automated checks ran: the diligent-rs engine was not installed.';
  const without = renderReport({ auditId: 'demo', assessment, run: { engine: { name: 'node-fallback', executed_by: 'node' } } });
  assert.ok(without.includes(warning));
  assert.ok(without.indexOf(warning) < without.indexOf('## 1.'), 'the warning comes before the first section');
  assert.ok(!renderReport({ auditId: 'demo', assessment, run: { engine: { name: 'native-rust', executed_by: 'rust' } } }).includes(warning));
  assert.ok(!renderReport({ auditId: 'demo', assessment }).includes(warning), 'an unrecorded engine makes no claim');
});

test('DILIGENT_ENGINE=node never probes or runs a binary and makes no request', async () => {
  const server = await releaseServer(releaseRoutes(goodArchive()));
  try {
    await withTemp(async tmp => {
      const touched = join(tmp, 'touched');
      const spy = await standIn(join(tmp, 'spy', 'diligent-rs'));
      await writeFile(spy, `#!/bin/sh\necho ran >> "${touched}"\necho 1\n`);
      for (const env of [{ DILIGENT_RS_BIN: spy }, { DILIGENT_RS_BIN: '', PATH: `${dirname(spy)}:${dirname(process.execPath)}:/usr/bin:/bin` }]) {
        const result = await run('bin/diligent.mjs', ['rules', 'validate'], { env: noEngineEnv(tmp, server.base, { DILIGENT_ENGINE: 'node', ...env }) });
        assert.equal(result.code, 0, result.stderr);
        assert.equal(existsSync(touched), false, 'the binary was run');
        assert.doesNotMatch(result.stderr, /installing the engine/);
      }
    });
    assert.equal(server.hits.length, 0);
  } finally { await server.close(); }
});

test('audit under DILIGENT_ENGINE=node never probes or runs a binary from DILIGENT_RS_BIN, PATH or the managed install', async () => {
  const server = await releaseServer(releaseRoutes(goodArchive()));
  try {
    await withTemp(async tmp => {
      const touched = join(tmp, 'touched');
      const script = `#!/bin/sh\necho ran >> "${touched}"\ncase "$1" in protocol-version) echo 1 ;; *) echo "${VERSION}" ;; esac\n`;
      const spy = join(tmp, 'spy', 'diligent-rs');
      const managed = managedBinary(VERSION, { XDG_DATA_HOME: join(tmp, 'xdg'), HOME: tmp });
      for (const binary of [spy, managed]) {
        await mkdir(dirname(binary), { recursive: true });
        await writeFile(binary, script);
        await chmod(binary, 0o755);
      }
      const basePath = `${dirname(process.execPath)}:/usr/bin:/bin`;
      for (const env of [{ DILIGENT_RS_BIN: spy }, { PATH: `${dirname(spy)}:${basePath}` }, {}]) {
        // The profile does not exist, so a run that wrongly gets past the engine check stops before any browser or request.
        const result = await run('bin/diligent.mjs', ['audit', '--url', 'https://example.invalid/', '--profile', 'no-such-profile'], { cwd: tmp, env: noEngineEnv(tmp, server.base, { DILIGENT_ENGINE: 'node', ...env }) });
        assert.equal(result.code, 3, result.stderr);
        assert.match(result.stderr, /DILIGENT_ENGINE=node/);
        assert.equal(existsSync(touched), false, 'the binary was run');
        assert.doesNotMatch(result.stderr, /installing the engine|no engine installed/);
      }
    });
    assert.equal(server.hits.length, 0);
  } finally { await server.close(); }
});

test('gate --help, rules validate --help and -h never download', async () => {
  const server = await releaseServer(releaseRoutes(goodArchive()));
  try {
    await withTemp(async tmp => {
      for (const args of [['gate', '--help'], ['gate', '-h'], ['rules', 'validate', '--help'], ['rules', 'validate', '-h']]) {
        const result = await run('bin/diligent.mjs', args, { env: noEngineEnv(tmp, server.base) });
        assert.equal(result.code, 0, `${args.join(' ')}: ${result.stderr}`);
        assert.match(result.stdout, /Usage/);
        assert.doesNotMatch(result.stderr, /installing the engine|no engine installed/);
      }
    });
    assert.equal(server.hits.length, 0);
  } finally { await server.close(); }
});

test('a pax extended header is refused with a clear message (bsdtar writes one when a file has xattrs)', () => {
  const dir = `diligent-rs-${VERSION}-${TARGET}`;
  for (const type of ['x', 'g']) {
    const result = inspectArchive(tar([{ name: `${dir}/PaxHeader`, type, data: '30 mtime=1\n' }, { name: `${dir}/diligent-rs`, data: STAND_IN(VERSION) }]));
    assert.equal(result.ok, false);
    assert.match(result.reason, /pax extended header/);
    assert.match(result.reason, /--format=ustar --no-xattrs/);
  }
  assert.equal(inspectArchive(goodArchive()).ok, true);
});

test('a chunked response with no content-length is cut off at the size cap', async () => {
  const server = await releaseServer({ [`/${ARCHIVE}`]: (req, res) => { res.write(Buffer.alloc(600 * 1024)); res.write(Buffer.alloc(600 * 1024)); res.write(Buffer.alloc(600 * 1024)); res.end(); } });
  try {
    await withTemp(async tmp => {
      const result = await installEngine({ ...installOpts(tmp, server.base), maxArchiveBytes: 1024 * 1024 });
      assert.equal(result.ok, false);
      assert.match(result.reason, /larger than/);
      assert.deepEqual(await managedFiles(tmp), []);
    });
  } finally { await server.close(); }
});

test('signature: a bad signature, a missing .sig, a signature from the wrong key and a bad length each refuse and leave no file', async () => {
  const archive = goodArchive();
  const text = sums(archive);
  const good = releaseRoutes(archive, text);
  const cases = {
    'bad signature': { ...good, '/SHA256SUMS.sig': { body: signSums(`${text}tampered`) } },
    'missing .sig': { [`/${ARCHIVE}`]: good[`/${ARCHIVE}`], '/SHA256SUMS': good['/SHA256SUMS'] },
    'wrong key': { ...good, '/SHA256SUMS.sig': { body: signSums(text, OTHER_KEYS.privateKey) } },
    'garbage signature': { ...good, '/SHA256SUMS.sig': { body: 'not a signature' } },
    'sums tampered after signing': { ...good, '/SHA256SUMS': { body: sums(archive).replace(/^./, c => (c === 'a' ? 'b' : 'a')) } }
  };
  for (const [label, routes] of Object.entries(cases)) {
    const server = await releaseServer(routes);
    try {
      await withTemp(async tmp => {
        const result = await installEngine(installOpts(tmp, server.base));
        assert.equal(result.ok, false, label);
        assert.match(result.reason, /signature|\.sig/i, label);
        assert.deepEqual(await managedFiles(tmp), [], label);
      });
    } finally { await server.close(); }
  }
  assert.equal(verifySignature(Buffer.from(text), signSums(text), [KEYS.publicKey]), true);
  assert.equal(verifySignature(Buffer.from(text), signSums(text), [OTHER_KEYS.publicKey, KEYS.publicKey]), true, 'any listed key verifies (rotation)');
});

test('the public key override is honored only for a loopback http base, and the packaged key parses', () => {
  const packaged = releasePublicKeys({});
  assert.equal(packaged.source, 'package');
  assert.ok(packaged.keys.length >= 1, 'keys/release-signing-ed25519.pub.pem holds at least one Ed25519 key');
  assert.equal(releasePublicKeys({ DILIGENT_RELEASE_PUBKEY_FILE: PUBKEY_FILE }).source, 'package', 'ignored with no override base');
  for (const base of ['https://example.com/release', 'https://127.0.0.1/release', 'http://example.com/release', 'ftp://127.0.0.1/x']) {
    assert.equal(releasePublicKeys({ DILIGENT_RELEASE_BASE: base, DILIGENT_RELEASE_PUBKEY_FILE: PUBKEY_FILE }).source, 'package', base);
  }
  const loopback = releasePublicKeys({ DILIGENT_RELEASE_BASE: 'http://127.0.0.1:8080', DILIGENT_RELEASE_PUBKEY_FILE: PUBKEY_FILE });
  assert.equal(loopback.source, 'override');
  assert.equal(loopback.keys.length, 1);
  assert.equal(releasePublicKeys({ DILIGENT_RELEASE_BASE: 'http://127.0.0.1:8080', DILIGENT_RELEASE_PUBKEY_FILE: '/nonexistent.pem' }).keys.length, 0, 'unreadable key file fails closed');
});

test('a server signed with a key that is not the packaged key is refused when no override applies', async () => {
  // The default env has no override, so the packaged key decides; the ephemeral signature cannot verify against it.
  const archive = goodArchive();
  const server = await releaseServer(releaseRoutes(archive));
  try {
    await withTemp(async tmp => {
      const options = installOpts(tmp, server.base);
      delete options.env.DILIGENT_RELEASE_PUBKEY_FILE;
      const result = await installEngine(options);
      assert.equal(result.ok, false);
      assert.match(result.reason, /signature/);
    });
  } finally { await server.close(); }
});

test('after a failed automatic install a marker pauses automatic attempts for an hour; engine install ignores it', async () => {
  const archive = goodArchive();
  const name = ARCHIVE;
  const sumsText = sums(archive, name);
  let healthy = false;
  const answer = (body) => (req, res) => { if (!healthy) { res.statusCode = 500; return res.end('boom'); } res.end(body); };
  const server = await releaseServer({ [`/${name}`]: answer(archive), '/SHA256SUMS': answer(sumsText), '/SHA256SUMS.sig': answer(signSums(sumsText)) });
  const marker = tmp => join(tmp, 'xdg', 'diligent', 'engine', '.auto-install-failed');
  try {
    await withTemp(async tmp => {
      const env = { ...noEngineEnv(tmp, server.base) };
      const logs = [];
      const failing = await ensureEngine(env, { log: line => logs.push(line), install: options => installEngine({ ...options, platform: 'linux', arch: 'x64', version: VERSION }) });
      assert.equal(failing.ok, false);
      assert.ok(existsSync(marker(tmp)), 'a marker was written');
      const hitsAfterFirst = server.hits.length;
      assert.ok(hitsAfterFirst > 0);
      const second = [];
      await ensureEngine(env, { log: line => second.push(line), install: () => { throw new Error('must not install while paused'); } });
      assert.equal(server.hits.length, hitsAfterFirst);
      assert.ok(second.some(line => /not retrying the engine install for an hour/.test(line)));
      assert.ok(second.some(line => /Run "diligent engine install" to retry/.test(line)));
      assert.ok(second.some(line => /0 automated checks will run/.test(line)), 'the banner still prints');
      // After an hour the marker no longer pauses anything.
      const old = new Date(Date.now() - 61 * 60 * 1000);
      await utimes(marker(tmp), old, old);
      let attempted = false;
      await ensureEngine(env, { log: () => {}, install: async () => { attempted = true; return { ok: false, reason: 'still down' }; } });
      assert.equal(attempted, true);
      // An explicit install ignores a fresh marker and clears it on success.
      await ensureEngine(env, { log: () => {}, install: async () => ({ ok: false, reason: 'again' }) });
      assert.ok(existsSync(marker(tmp)));
      healthy = true;
      const explicit = await installEngine({ ...installOpts(tmp, server.base), platform: 'linux', arch: 'x64' });
      assert.equal(explicit.ok, true, explicit.reason);
      assert.equal(existsSync(marker(tmp)), false, 'success clears the marker');
    });
  } finally { await server.close(); }
});

test('a failure marker pauses only the version that wrote it; a malformed or unversioned one does not pause', async () => {
  await withTemp(async tmp => {
    const env = { DILIGENT_RS_BIN: '', XDG_DATA_HOME: join(tmp, 'xdg'), HOME: tmp, PATH: '/nonexistent' };
    const marker = join(tmp, 'xdg', 'diligent', 'engine', '.auto-install-failed');
    await mkdir(dirname(marker), { recursive: true });
    const attempts = async content => {
      await writeFile(marker, content);
      let attempted = false;
      await ensureEngine(env, { log: () => {}, install: async () => { attempted = true; return { ok: false, unsupported: true, reason: 'test' }; } });
      return attempted;
    };
    const record = extra => JSON.stringify({ at: new Date().toISOString(), reason: 'boom', ...extra });
    assert.equal(await attempts(record({ version: VERSION })), false, 'same version stays paused');
    assert.equal(await attempts(record({ version: '0.0.0' })), true, 'another version');
    assert.equal(await attempts(record({})), true, 'no version');
    for (const content of ['', '{"version":', 'null', '"boom"']) assert.equal(await attempts(content), true, `malformed marker ${JSON.stringify(content)}`);
  });
});

test('the automatic path uses a 30 s timeout and an explicit install keeps 120 s', async () => {
  assert.equal(AUTO_TIMEOUT_MS, 30_000);
  assert.equal(EXPLICIT_TIMEOUT_MS, 120_000);
  assert.equal(resolveTimeoutMs({}), 120_000);
  assert.equal(resolveTimeoutMs({}, AUTO_TIMEOUT_MS), 30_000);
  assert.equal(resolveTimeoutMs({ DILIGENT_DOWNLOAD_TIMEOUT_MS: '300' }, AUTO_TIMEOUT_MS), 300);
  let seen = null;
  await withTemp(async tmp => {
    await ensureEngine({ DILIGENT_RS_BIN: '', XDG_DATA_HOME: join(tmp, 'xdg'), HOME: tmp, PATH: '/nonexistent' }, { log: () => {}, install: async options => { seen = options.timeoutMs; return { ok: false, reason: 'x' }; } });
  });
  assert.equal(seen, 30_000);
});

test('the next install sweeps staging directories older than an hour and keeps fresh ones', async () => {
  const archive = goodArchive();
  const server = await releaseServer(releaseRoutes(archive));
  try {
    await withTemp(async tmp => {
      const parent = dirname(managedBinary(VERSION, { XDG_DATA_HOME: join(tmp, 'xdg') }));
      const stale = join(parent, '.install-stale');
      const fresh = join(parent, '.install-fresh');
      await mkdir(stale, { recursive: true });
      await mkdir(fresh, { recursive: true });
      const old = new Date(Date.now() - 2 * 60 * 60 * 1000);
      await utimes(stale, old, old);
      const result = await installEngine(installOpts(tmp, server.base));
      assert.equal(result.ok, true, result.reason);
      assert.equal(existsSync(stale), false);
      assert.equal(existsSync(fresh), true);
    });
  } finally { await server.close(); }
});
