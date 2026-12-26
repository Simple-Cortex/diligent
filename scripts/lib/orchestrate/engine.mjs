/**
 * Running the diligent-rs companion binary and child Node scripts for `diligent audit`.
 * Resolution lives in engine-install.mjs; ensureEngine is the only caller that may download. Output is captured and capped.
 */
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { AUTO_TIMEOUT_MS, installEngine, recentInstallFailure, recordInstallFailure, resolveEngine } from '../engine-install.mjs';

export const ENGINE_MISSING_MESSAGE = 'diligent audit needs the diligent-rs companion binary (protocol 1.x); see docs/install.md. init, status, gate and report work without it.';
export const NODE_ONLY_MESSAGE = 'diligent audit has no Node path: it needs the diligent-rs companion binary, which DILIGENT_ENGINE=node turns off. Unset DILIGENT_ENGINE to audit.';
const OUTPUT_CAP = 8 * 1024 * 1024;

/** Printed whenever a command runs without an engine. */
export const NO_ENGINE_BANNER = 'diligent: no engine installed, so 0 automated checks will run. Run "diligent engine install" or see docs/install.md.';
export const INSTALL_POINTER = 'docs/install.md in https://github.com/Simple-Cortex/diligent';

const resolved = new Map();
const cacheKey = env => JSON.stringify([env.DILIGENT_RS_BIN || '', env.PATH || '', env.XDG_DATA_HOME || '', env.HOME || '']);

/** The binary to run: DILIGENT_RS_BIN, else whatever the last probe resolved (PATH or managed), else "diligent-rs". */
export function engineBinary(env = process.env) {
  return env.DILIGENT_RS_BIN || resolved.get(cacheKey(env)) || 'diligent-rs';
}

/** Resolve the engine (DILIGENT_RS_BIN, then PATH, then the managed install). Never downloads. */
export function probeBinary(env = process.env) {
  const result = resolveEngine(env);
  if (result.ok) resolved.set(cacheKey(env), result.binary); else resolved.delete(cacheKey(env));
  return result;
}

/** True when the environment forbids an automatic download. */
export function autoInstallDisabled(env = process.env) {
  return env.DILIGENT_AUTO_INSTALL === '0' || env.DILIGENT_ENGINE === 'node';
}

/**
 * Resolve the engine, installing it on first use. The one place a command needs an engine calls this.
 * DILIGENT_ENGINE=node probes, runs and downloads nothing, and prints no banner.
 * An explicit DILIGENT_RS_BIN and DILIGENT_AUTO_INSTALL=0 never download.
 * On failure the reason, the manual pointer and the banner go to `log`, and the failed probe is returned
 * so the caller falls back exactly as it does without an engine.
 */
export async function ensureEngine(env = process.env, { log = line => console.error(line), install = installEngine } = {}) {
  if (env.DILIGENT_ENGINE === 'node') return { ok: false, reason: 'DILIGENT_ENGINE=node' };
  const found = probeBinary(env);
  if (found.ok) return found;
  if (!env.DILIGENT_RS_BIN && !autoInstallDisabled(env)) {
    const earlier = await recentInstallFailure(env);
    if (earlier) {
      log(`diligent: not retrying the engine install for an hour after it failed (${earlier.reason}). Run "diligent engine install" to retry now.`);
    } else {
      const installed = await install({ env, log, timeoutMs: AUTO_TIMEOUT_MS });
      if (installed.ok) {
        const after = probeBinary(env);
        if (after.ok) return after;
        await recordInstallFailure(env, `installed engine unusable: ${after.reason}`);
        log(`diligent: could not use the installed engine: ${after.reason}. Install it by hand (${INSTALL_POINTER}) or set DILIGENT_AUTO_INSTALL=0 to stop trying.`);
      } else {
        // An unsupported platform makes no request, so there is nothing to back off from.
        if (!installed.unsupported) await recordInstallFailure(env, installed.reason);
        log(`diligent: could not install the engine: ${installed.reason}. Install it by hand (${INSTALL_POINTER}) or set DILIGENT_AUTO_INSTALL=0 to stop trying.`);
      }
    }
  }
  log(NO_ENGINE_BANNER);
  return found;
}

function capture(command, args, { env, cwd, killAfterMs }) {
  return new Promise(resolve => {
    let child;
    try { child = spawn(command, args, { env, cwd, stdio: ['ignore', 'pipe', 'pipe'] }); } catch (error) {
      resolve({ code: 3, stdout: '', stderr: error.message, error }); return;
    }
    let stdout = ''; let stderr = ''; let settled = false;
    const append = (current, chunk) => (current.length < OUTPUT_CAP ? current + chunk : current);
    child.stdout.on('data', chunk => { stdout = append(stdout, chunk.toString('utf8')); });
    child.stderr.on('data', chunk => { stderr = append(stderr, chunk.toString('utf8')); });
    const timer = killAfterMs ? setTimeout(() => { stderr += `\nkilled after ${killAfterMs} ms`; child.kill('SIGKILL'); }, killAfterMs) : null;
    const done = result => { if (settled) return; settled = true; if (timer) clearTimeout(timer); resolve(result); };
    child.on('error', error => done({ code: 3, stdout, stderr: `${stderr}${error.message}`, error }));
    child.on('close', (code, signal) => done({ code: signal ? 3 : code ?? 3, stdout, stderr }));
  });
}

/** Run the companion binary. Never throws; a spawn failure comes back as code 3. */
export function runEngine(args, { env = process.env, cwd, killAfterMs = 15 * 60 * 1000 } = {}) {
  return capture(engineBinary(env), args, { env, cwd, killAfterMs });
}

/** Run a Node script from this package as a child process. */
export function runNode(script, args, { env = process.env, killAfterMs = 5 * 60 * 1000 } = {}) {
  return capture(process.execPath, [script, ...args], { env, killAfterMs });
}

export function pageSlug(url) {
  return createHash('sha256').update(url).digest('hex').slice(0, 12);
}

export function tryJson(text) {
  try { return JSON.parse(text); } catch { return null; }
}
