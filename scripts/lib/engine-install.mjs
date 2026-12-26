/**
 * Locating and installing the diligent-rs companion binary.
 *
 * Install is the only code in the package that downloads anything. It fetches one archive, SHA256SUMS
 * and SHA256SUMS.sig from the public GitHub Release that matches this package's version, over HTTPS, and:
 *   1. verifies the Ed25519 signature on SHA256SUMS against the public keys in keys/, then checks the archive size cap
 *      and its SHA-256 against SHA256SUMS, before reading a single entry,
 *   2. validates every tar entry in memory before anything touches the disk,
 *   3. writes only the `diligent-rs` entry, into a temporary directory next to the destination,
 *   4. runs it with --version and requires the package version,
 *   5. renames it into place atomically.
 * Nothing is written to disk until step 3, and every failure path removes the temporary directory.
 * Node built-ins only; no dependencies.
 */
import { spawnSync } from 'node:child_process';
import { createHash, createPublicKey, verify as cryptoVerify } from 'node:crypto';
import { accessSync, constants, readFileSync, statSync } from 'node:fs';
import { chmod, mkdir, mkdtemp, readdir, rename, rm, rmdir, stat, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { delimiter, dirname, join, posix } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gunzipSync } from 'node:zlib';
import { DILIGENT_VERSION } from './cli.mjs';

export const RELEASE_ORIGIN = 'https://github.com/Simple-Cortex/diligent';
export const SUPPORTED_TARGETS = ['aarch64-apple-darwin', 'x86_64-apple-darwin', 'x86_64-unknown-linux-gnu'];
export const MAX_ARCHIVE_BYTES = 100 * 1024 * 1024;
const MAX_SUMS_BYTES = 1024 * 1024;
const MAX_UNPACKED_BYTES = 512 * 1024 * 1024;
export const EXPLICIT_TIMEOUT_MS = 120_000;
export const AUTO_TIMEOUT_MS = 30_000;
export const FAILURE_BACKOFF_MS = 60 * 60 * 1000;
const STAGING_MAX_AGE_MS = 60 * 60 * 1000;
const MAX_SIG_BYTES = 4096;
export const PACKAGE_KEY_FILE = fileURLToPath(new URL('../../keys/release-signing-ed25519.pub.pem', import.meta.url));
const MAX_REDIRECTS = 5;
const BINARY_NAME = 'diligent-rs';

/** The release target for a platform, or null when no prebuilt binary exists. */
export function releaseTarget({ platform = process.platform, arch = process.arch } = {}) {
  if (platform === 'darwin' && arch === 'arm64') return 'aarch64-apple-darwin';
  if (platform === 'darwin' && arch === 'x64') return 'x86_64-apple-darwin';
  if (platform === 'linux' && arch === 'x64') return 'x86_64-unknown-linux-gnu';
  return null;
}

/** ${XDG_DATA_HOME:-$HOME/.local/share}/diligent/engine/<version>/diligent-rs */
export function managedBinary(version = DILIGENT_VERSION, env = process.env) {
  const data = env.XDG_DATA_HOME || join(env.HOME || homedir(), '.local', 'share');
  return join(data, 'diligent', 'engine', version, BINARY_NAME);
}

/** Probe one binary path. Returns { ok, binary, protocol_version, binary_version } or { ok: false, reason }. */
export function probeAt(binary, env = process.env) {
  const protocol = spawnSync(binary, ['protocol-version'], { encoding: 'utf8', timeout: 5000, env });
  if (protocol.error) return { ok: false, reason: protocol.error.code === 'ENOENT' ? 'not found' : protocol.error.message };
  if (protocol.status !== 0) return { ok: false, reason: `protocol-version exited ${protocol.status}` };
  const version = protocol.stdout.trim();
  if (!/^1(\.\d+)*$/.test(version)) return { ok: false, reason: `protocol ${JSON.stringify(version.slice(0, 20))} is not 1.x` };
  return { ok: true, binary, protocol_version: version, binary_version: versionOf(binary, env) };
}

function versionOf(binary, env) {
  const release = spawnSync(binary, ['--version'], { encoding: 'utf8', timeout: 5000, env });
  return release.status === 0 ? (release.stdout.trim().split(/\s+/).at(-1) || null) : null;
}

function findOnPath(env) {
  for (const dir of (env.PATH || '').split(delimiter)) {
    if (!dir) continue;
    const candidate = join(dir, BINARY_NAME);
    try { if (statSync(candidate).isFile()) { accessSync(candidate, constants.X_OK); return candidate; } } catch { /* keep looking */ }
  }
  return null;
}

/**
 * Resolution order: DILIGENT_RS_BIN, then diligent-rs on PATH, then the managed install.
 * An explicit DILIGENT_RS_BIN is final: if it does not work, nothing else is tried and nothing is downloaded.
 * Returns the probe result plus `source` ("env", "path", "managed"; null when nothing was found).
 */
export function resolveEngine(env = process.env, { version = DILIGENT_VERSION } = {}) {
  if (env.DILIGENT_RS_BIN) return { ...probeAt(env.DILIGENT_RS_BIN, env), source: 'env' };
  let reason = 'not found';
  const onPath = findOnPath(env);
  if (onPath) {
    const probe = probeAt(onPath, env);
    if (probe.ok) return { ...probe, source: 'path' };
    reason = `${onPath}: ${probe.reason}`;
  }
  const managed = managedBinary(version, env);
  try {
    if (statSync(managed).isFile()) {
      const probe = probeAt(managed, env);
      if (probe.ok) return { ...probe, source: 'managed' };
      reason = `${managed}: ${probe.reason}`;
    }
  } catch { /* no managed install */ }
  return { ok: false, reason, source: null };
}

function isLoopback(hostname) {
  return hostname === 'localhost' || hostname === '[::1]' || /^127(\.\d{1,3}){3}$/.test(hostname);
}

/** The release directory URL. HTTPS only; plain http is accepted solely for a loopback DILIGENT_RELEASE_BASE. */
function releaseBase(env, version) {
  const override = env.DILIGENT_RELEASE_BASE;
  const raw = (override || `${RELEASE_ORIGIN}/releases/download/v${version}`).replace(/\/+$/, '');
  let url;
  try { url = new URL(raw); } catch { return { error: `DILIGENT_RELEASE_BASE is not a URL: ${raw.slice(0, 80)}` }; }
  if (url.protocol === 'https:' || (override && url.protocol === 'http:' && isLoopback(url.hostname))) return { base: raw };
  return { error: `refusing ${url.protocol}//${url.host}: downloads use https only (plain http is allowed only for a loopback DILIGENT_RELEASE_BASE)` };
}

/** Request timeout: DILIGENT_DOWNLOAD_TIMEOUT_MS wins, then the caller's value, then the explicit-install default. */
export function resolveTimeoutMs(env = process.env, requested = EXPLICIT_TIMEOUT_MS) {
  const fromEnv = Number(env.DILIGENT_DOWNLOAD_TIMEOUT_MS);
  return fromEnv > 0 ? fromEnv : (requested > 0 ? requested : EXPLICIT_TIMEOUT_MS);
}

/** True for a plain-http DILIGENT_RELEASE_BASE on a loopback host: the only case where test overrides are honored. */
function loopbackOverride(env) {
  try { const url = new URL(env.DILIGENT_RELEASE_BASE || ''); return url.protocol === 'http:' && isLoopback(url.hostname); } catch { return false; }
}

/**
 * The public keys that may sign SHA256SUMS: every PEM block in keys/release-signing-ed25519.pub.pem (several keys
 * allow rotation). DILIGENT_RELEASE_PUBKEY_FILE replaces them only when DILIGENT_RELEASE_BASE is a loopback http URL.
 * Returns { keys, source } where source is "package" or "override"; keys is empty when nothing parses (fail closed).
 */
export function releasePublicKeys(env = process.env) {
  const override = Boolean(env.DILIGENT_RELEASE_PUBKEY_FILE) && loopbackOverride(env);
  const file = override ? env.DILIGENT_RELEASE_PUBKEY_FILE : PACKAGE_KEY_FILE;
  const keys = [];
  try {
    for (const block of readFileSync(file, 'utf8').match(/-----BEGIN PUBLIC KEY-----[\s\S]*?-----END PUBLIC KEY-----/g) || []) {
      try { const key = createPublicKey(block); if (key.asymmetricKeyType === 'ed25519') keys.push(key); } catch { /* skip an unreadable block */ }
    }
  } catch { /* unreadable key file: no keys */ }
  return { keys, source: override ? 'override' : 'package' };
}

/** True when `signatureText` (base64 of the raw 64-byte Ed25519 signature) verifies `data` under any of `keys`. */
export function verifySignature(data, signatureText, keys) {
  const signature = Buffer.from(String(signatureText).trim(), 'base64');
  if (signature.length !== 64) return false;
  return keys.some(key => { try { return cryptoVerify(null, data, key, signature); } catch { return false; } });
}

/** The failure marker that pauses automatic attempts after an automatic install fails. */
const failureMarker = env => join(dirname(dirname(managedBinary(DILIGENT_VERSION, env))), '.auto-install-failed');

export async function recordInstallFailure(env, reason) {
  try { await mkdir(dirname(failureMarker(env)), { recursive: true }); await writeFile(failureMarker(env), JSON.stringify({ at: new Date().toISOString(), version: DILIGENT_VERSION, reason: String(reason).slice(0, 300) })); } catch { /* best effort */ }
}

/** { reason, ageMs } when an automatic attempt by this version failed within the last hour, else null. */
export async function recentInstallFailure(env, now = Date.now()) {
  try {
    const marker = failureMarker(env);
    const age = now - (await stat(marker)).mtimeMs;
    if (age >= FAILURE_BACKOFF_MS) return null;
    // A malformed marker throws into the catch below: it cannot be tied to this version, so it pauses nothing.
    const recorded = JSON.parse(readFileSync(marker, 'utf8'));
    if (recorded?.version !== DILIGENT_VERSION) return null;
    return { reason: recorded.reason || 'an earlier attempt failed', ageMs: Math.max(0, age) };
  } catch { return null; }
}

export async function clearInstallFailure(env) { await rm(failureMarker(env), { force: true }).catch(() => {}); }

/** Remove staging directories left by a killed install more than an hour ago. */
async function sweepStaging(parent, now = Date.now()) {
  try {
    for (const entry of await readdir(parent, { withFileTypes: true })) {
      if (!entry.isDirectory() || !entry.name.startsWith('.install-')) continue;
      const path = join(parent, entry.name);
      try { if (now - (await stat(path)).mtimeMs > STAGING_MAX_AGE_MS) await rm(path, { recursive: true, force: true }); } catch { /* raced with another install */ }
    }
  } catch { /* parent does not exist yet */ }
}

/** GET a URL into memory with a size cap, a timeout, and https-only redirects. */
async function download(start, { maxBytes, timeoutMs }) {
  const signal = AbortSignal.timeout(timeoutMs);
  let url = new URL(start);
  for (let hops = 0; ; hops++) {
    const response = await fetch(url, { redirect: 'manual', signal, headers: { 'user-agent': 'diligent-engine-install' } });
    if (response.status >= 300 && response.status < 400 && response.headers.get('location')) {
      await response.body?.cancel();
      if (hops >= MAX_REDIRECTS) throw new Error(`too many redirects from ${start}`);
      const next = new URL(response.headers.get('location'), url);
      if (next.protocol !== 'https:') throw new Error(`refusing a redirect to ${next.protocol}//${next.host}: redirects must stay on https`);
      url = next;
      continue;
    }
    if (!response.ok) { await response.body?.cancel(); throw new Error(`${url.origin}${url.pathname} answered HTTP ${response.status}`); }
    const declared = Number(response.headers.get('content-length'));
    if (declared > maxBytes) { await response.body?.cancel(); throw new Error(`${url.pathname} is larger than the ${Math.round(maxBytes / 1048576)} MB cap`); }
    const chunks = [];
    let total = 0;
    for await (const chunk of response.body) {
      total += chunk.length;
      if (total > maxBytes) throw new Error(`${url.pathname} is larger than the ${Math.round(maxBytes / 1048576)} MB cap`);
      chunks.push(chunk);
    }
    return Buffer.concat(chunks);
  }
}

/** The hex digest recorded for `name` in a SHA256SUMS file, or null. Accepts "<hex>  name" and "<hex> *name". */
export function checksumFor(sumsText, name) {
  for (const line of sumsText.split(/\r?\n/)) {
    const match = /^([0-9a-fA-F]{64}) [ *](.+)$/.exec(line);
    if (match && match[2] === name) return match[1].toLowerCase();
  }
  return null;
}

const cstring = bytes => { const end = bytes.indexOf(0); return bytes.subarray(0, end === -1 ? bytes.length : end).toString('utf8'); };

function entryPath(raw) {
  if (!raw || raw.includes('\\') || raw.startsWith('/')) return null;
  const clean = posix.normalize(raw.replace(/\/+$/, ''));
  if (clean === '.' || clean === '..' || clean.startsWith('../') || clean.startsWith('/')) return null;
  // normalize resolves "a/../b"; a raw ".." segment is refused outright instead.
  if (raw.split('/').includes('..')) return null;
  return clean;
}

/**
 * Validate a .tar.gz fully in memory. Accepts regular files and directories whose paths stay inside the
 * archive root, and requires exactly one regular file whose basename is diligent-rs. Links, devices, extended
 * headers, absolute paths and ".." segments are refused. Returns { ok: true, binary: Buffer } or { ok: false, reason }.
 */
export function inspectArchive(archive) {
  const refuse = reason => ({ ok: false, reason: `archive refused: ${reason}` });
  let tar;
  try { tar = gunzipSync(archive, { maxOutputLength: MAX_UNPACKED_BYTES }); } catch (error) { return refuse(`not a readable gzip stream (${error.code || error.message})`); }
  const binaries = [];
  let offset = 0;
  let sawEnd = false;
  while (offset + 512 <= tar.length) {
    const header = tar.subarray(offset, offset + 512);
    if (header.every(byte => byte === 0)) { sawEnd = true; break; }
    const stored = parseInt(cstring(header.subarray(148, 156)).trim(), 8);
    const sum = header.reduce((total, byte, index) => total + (index >= 148 && index < 156 ? 32 : byte), 0);
    if (!Number.isInteger(stored) || stored !== sum) return refuse('a tar header checksum is wrong');
    const type = header[156] === 0 ? '0' : String.fromCharCode(header[156]);
    if (type === 'x' || type === 'g') return refuse(`a pax extended header (type "${type}") is not accepted. Release archives must be built with tar --format=ustar --no-xattrs (and COPYFILE_DISABLE=1 on macOS)`);
    if (type !== '0' && type !== '5') return refuse(`entry type "${type}" is not a regular file or directory (links and special entries are not accepted)`);
    if (header[124] & 0x80) return refuse('an entry size uses an unsupported encoding');
    const size = parseInt(cstring(header.subarray(124, 136)).trim() || '0', 8);
    if (!Number.isInteger(size) || size < 0) return refuse('an entry size is not a number');
    const prefix = cstring(header.subarray(257, 262)) === 'ustar' ? cstring(header.subarray(345, 500)) : '';
    const rawName = cstring(header.subarray(0, 100));
    const path = entryPath(prefix ? `${prefix}/${rawName}` : rawName);
    if (path === null) return refuse(`entry path ${JSON.stringify((prefix ? `${prefix}/${rawName}` : rawName).slice(0, 80))} is absolute, empty or leaves the archive root`);
    if (type === '5' && size !== 0) return refuse('a directory entry has data');
    const start = offset + 512;
    if (start + size > tar.length) return refuse('an entry runs past the end of the archive');
    if (posix.basename(path) === BINARY_NAME) {
      if (type !== '0') return refuse(`${BINARY_NAME} is not a regular file`);
      binaries.push(tar.subarray(start, start + size));
    }
    offset = start + Math.ceil(size / 512) * 512;
  }
  if (!sawEnd) return refuse('no end-of-archive marker');
  if (binaries.length !== 1) return refuse(`expected exactly one ${BINARY_NAME} entry, found ${binaries.length}`);
  if (binaries[0].length === 0) return refuse(`${BINARY_NAME} is empty`);
  return { ok: true, binary: Buffer.from(binaries[0]) };
}

/**
 * Download, verify and install the engine for this package version. Never throws.
 * Returns { ok: true, path, version, already? } or { ok: false, reason }.
 */
export async function installEngine({ env = process.env, force = false, log = line => console.error(line), platform = process.platform, arch = process.arch, version = DILIGENT_VERSION, timeoutMs: requestedTimeout, maxArchiveBytes = MAX_ARCHIVE_BYTES } = {}) {
  const target = releaseTarget({ platform, arch });
  if (!target) {
    return { ok: false, unsupported: true, reason: `no prebuilt engine for ${platform}-${arch}. Supported targets: ${SUPPORTED_TARGETS.join(', ')}. Build from source with: cargo build --release -p diligent-cli --locked` };
  }
  const destination = managedBinary(version, env);
  if (!force) {
    const existing = probeAt(destination, env);
    if (existing.ok && existing.binary_version === version) return { ok: true, path: destination, version, already: true };
  }
  const { base, error } = releaseBase(env, version);
  if (error) return { ok: false, reason: error };
  const name = `diligent-rs-${version}-${target}.tar.gz`;
  const archiveUrl = `${base}/${name}`;
  const timeoutMs = resolveTimeoutMs(env, requestedTimeout);
  log(`diligent: installing the engine diligent-rs ${version} for ${target} (one time) from ${archiveUrl}`);

  let temp = null;
  const parent = dirname(destination);
  try {
    await sweepStaging(parent);
    const archive = await download(archiveUrl, { maxBytes: maxArchiveBytes, timeoutMs });
    const sumsBytes = await download(`${base}/SHA256SUMS`, { maxBytes: MAX_SUMS_BYTES, timeoutMs });
    // The signature is checked before any line of SHA256SUMS is trusted.
    const { keys } = releasePublicKeys(env);
    if (keys.length === 0) return { ok: false, reason: 'no release signing key is available (keys/release-signing-ed25519.pub.pem is missing or unreadable); nothing was installed' };
    let signatureText;
    try { signatureText = (await download(`${base}/SHA256SUMS.sig`, { maxBytes: MAX_SIG_BYTES, timeoutMs })).toString('utf8'); } catch (error) {
      return { ok: false, reason: `SHA256SUMS.sig could not be fetched (${error.message}); an unsigned release is never installed` };
    }
    if (!verifySignature(sumsBytes, signatureText, keys)) return { ok: false, reason: 'the SHA256SUMS signature does not verify against the release signing key; nothing was installed' };
    const sums = sumsBytes.toString('utf8');
    const expected = checksumFor(sums, name);
    if (!expected) return { ok: false, reason: `SHA256SUMS has no line for ${name}; nothing was installed` };
    const actual = createHash('sha256').update(archive).digest('hex');
    if (actual !== expected) return { ok: false, reason: `checksum mismatch for ${name} (SHA256SUMS ${expected.slice(0, 12)}..., downloaded ${actual.slice(0, 12)}...); nothing was installed` };
    const inspected = inspectArchive(archive);
    if (!inspected.ok) return inspected;

    await mkdir(parent, { recursive: true });
    temp = await mkdtemp(join(parent, '.install-'));
    const staged = join(temp, BINARY_NAME);
    await writeFile(staged, inspected.binary, { flag: 'wx', mode: 0o755 });
    await chmod(staged, 0o755);
    const reported = spawnSync(staged, ['--version'], { encoding: 'utf8', timeout: 5000, env });
    const reportedVersion = reported.status === 0 ? (reported.stdout.trim().split(/\s+/).at(-1) || '') : '';
    if (reportedVersion !== version) {
      const shown = reported.error ? reported.error.message : JSON.stringify(reported.stdout.trim().slice(0, 40));
      return { ok: false, reason: `the downloaded binary reported ${shown} for --version, expected ${version}; nothing was installed` };
    }
    if (!force) {
      // A concurrent first run may have finished already; a valid binary in place wins.
      const existing = probeAt(destination, env);
      if (existing.ok && existing.binary_version === version) return { ok: true, path: destination, version, already: true };
    }
    await rename(staged, destination);
    await clearInstallFailure(env);
    log(`diligent: engine installed at ${destination}`);
    return { ok: true, path: destination, version };
  } catch (caught) {
    const cause = caught.name === 'TimeoutError' || caught.name === 'AbortError' ? `timed out after ${timeoutMs} ms` : (caught.cause?.code ? `${caught.message} (${caught.cause.code})` : caught.message);
    return { ok: false, reason: cause };
  } finally {
    if (temp) await rm(temp, { recursive: true, force: true }).catch(() => {});
    await rmdir(parent).catch(() => {});
  }
}
