#!/usr/bin/env node
/** diligent engine: install the diligent-rs companion binary on demand, or show which one resolves. */
import { existsSync } from 'node:fs';
import { UsageError } from './lib/artifacts.mjs';
import { DILIGENT_VERSION, parseArgs, runMain } from './lib/cli.mjs';
import { SUPPORTED_TARGETS, installEngine, managedBinary, releaseTarget } from './lib/engine-install.mjs';
import { INSTALL_POINTER, autoInstallDisabled, probeBinary } from './lib/orchestrate/engine.mjs';

const HELP = `Usage: diligent engine install [--force] [--json]
       diligent engine status [--json]

install  download diligent-rs ${DILIGENT_VERSION} for this platform from the public GitHub Release over HTTPS, verify it
         against SHA256SUMS, and install it for this user under
         \${XDG_DATA_HOME:-$HOME/.local/share}/diligent/engine/${DILIGENT_VERSION}/. --force reinstalls. It runs even when
         DILIGENT_AUTO_INSTALL=0, because you asked for it. Supported platforms: ${SUPPORTED_TARGETS.join(', ')}.
status   show which diligent-rs resolves (DILIGENT_RS_BIN, then PATH, then the managed install), its version and
         protocol, and whether Chrome is found. Exit 0 when an engine is usable, 1 when not.

Exit codes: install 0 on success and 3 on failure; status 0 or 1; 2 for a usage error.`;

// Same lookup order the binary documents: DILIGENT_CHROME, then common install paths.
const CHROME_PATHS = [
  '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', '/Applications/Chromium.app/Contents/MacOS/Chromium',
  '/usr/bin/google-chrome', '/usr/bin/google-chrome-stable', '/usr/bin/chromium', '/usr/bin/chromium-browser', '/snap/bin/chromium'
];

function chromeStatus(env = process.env) {
  const path = env.DILIGENT_CHROME ? (existsSync(env.DILIGENT_CHROME) ? env.DILIGENT_CHROME : null) : (CHROME_PATHS.find(candidate => existsSync(candidate)) ?? null);
  return { found: Boolean(path), path };
}

function status(json) {
  const probe = probeBinary();
  const result = {
    usable: probe.ok,
    binary: probe.ok ? probe.binary : null,
    source: probe.ok ? probe.source : null,
    binary_version: probe.ok ? probe.binary_version : null,
    protocol_version: probe.ok ? probe.protocol_version : null,
    reason: probe.ok ? null : probe.reason,
    expected_version: DILIGENT_VERSION,
    target: releaseTarget(),
    managed_path: managedBinary(),
    auto_install: { enabled: !autoInstallDisabled() && !process.env.DILIGENT_RS_BIN },
    chrome: chromeStatus()
  };
  if (json) { console.log(JSON.stringify(result, null, 2)); return probe.ok ? 0 : 1; }
  if (probe.ok) {
    console.log(`engine: ${result.binary} (from ${result.source})`);
    console.log(`version: ${result.binary_version ?? 'unknown'} (this skill expects ${DILIGENT_VERSION}), protocol ${result.protocol_version}`);
  } else {
    console.log(`engine: none usable (${result.reason}). 0 automated checks will run.`);
    console.log(`fix: run "diligent engine install" (${result.target ? `target ${result.target}` : `no prebuilt binary for this platform; supported: ${SUPPORTED_TARGETS.join(', ')}`}) or see ${INSTALL_POINTER}.`);
  }
  console.log(`automatic install: ${result.auto_install.enabled ? 'on' : 'off'}`);
  console.log(`chrome: ${result.chrome.found ? result.chrome.path : 'not found (set DILIGENT_CHROME)'}`);
  return probe.ok ? 0 : 1;
}

async function main() {
  const { positional, options } = parseArgs(process.argv.slice(2), { force: 'boolean', json: 'boolean' });
  if (options.help) { console.log(HELP); return 0; }
  const [sub, ...extra] = positional;
  if (!sub || extra.length) throw new UsageError('usage: diligent engine install [--force] | diligent engine status [--json]');
  if (sub === 'status') {
    if (options.force) throw new UsageError('--force applies to "engine install" only.');
    return status(options.json);
  }
  if (sub !== 'install') throw new UsageError(`unknown engine command "${sub}". Use "install" or "status".`);
  const result = await installEngine({ force: options.force, log: line => console.error(line) });
  if (options.json) console.log(JSON.stringify(result.ok ? { installed: true, path: result.path, version: result.version, already_installed: Boolean(result.already) } : { installed: false, reason: result.reason }, null, 2));
  if (!result.ok) { console.error(`diligent: could not install the engine: ${result.reason}. Install it by hand (${INSTALL_POINTER}).`); return 3; }
  if (result.already) console.error(`diligent: engine already installed at ${result.path}`);
  return 0;
}

runMain(main);
