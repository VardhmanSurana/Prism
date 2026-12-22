#!/usr/bin/env node
/**
 * Builds the Rust backend and places the sidecar binary where Tauri expects it.
 *
 * Tauri resolves `externalBin: ["../../backend_rust/target/release/prism-backend-rust"]`
 * by appending `-<target-triple>` to the declared path, so the file must be
 * named `prism-backend-rust-<triple>` next to the plain binary. This script is
 * the cross-platform replacement for the old `build.sh` (which was bash-only
 * and therefore broke the Windows release job).
 *
 * Target triple resolution, in order:
 *   1. `--target <triple>` on the command line (what the release matrix passes)
 *   2. `TAURI_ENV_TARGET_TRIPLE` / `CARGO_BUILD_TARGET` from the environment
 *   3. `rustc -vV` host triple (a plain local build)
 */
import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdirSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');
const backendDir = join(root, 'backend_rust');
const releaseDir = join(backendDir, 'target', 'release');

function targetTriple() {
  const flagIndex = process.argv.indexOf('--target');
  if (flagIndex !== -1 && process.argv[flagIndex + 1]) {
    return process.argv[flagIndex + 1];
  }
  const fromEnv = process.env.TAURI_ENV_TARGET_TRIPLE || process.env.CARGO_BUILD_TARGET;
  if (fromEnv) return fromEnv;
  const version = execFileSync('rustc', ['-vV'], { encoding: 'utf8' });
  const match = version.match(/^host:\s*(.+)$/m);
  if (!match) throw new Error('Could not determine the Rust host triple from `rustc -vV`.');
  return match[1].trim();
}

const triple = targetTriple();

// The Tauri Android/iOS shells have no bundled sidecar (mobile builds talk to
// a Prism server over the network), so skip the Rust sidecar build there.
if (/(android|ios)/i.test(triple)) {
  console.log(`[build-sidecar] ${triple} is a mobile target; skipping desktop sidecar`);
  process.exit(0);
}

const isCross = triple !== execFileSync('rustc', ['-vV'], { encoding: 'utf8' }).match(/^host:\s*(.+)$/m)[1].trim();

const suffix = process.platform === 'win32' ? '.exe' : '';
const sidecar = join(releaseDir, `prism-backend-rust-${triple}${suffix}`);

// `--if-missing` lets the release job build the sidecar explicitly (with the
// exact --target) and then have Tauri's beforeBuildCommand skip the rebuild.
if (process.argv.includes('--if-missing') && existsSync(sidecar)) {
  console.log(`[build-sidecar] ${sidecar} already present; skipping`);
  process.exit(0);
}

console.log(`[build-sidecar] target triple: ${triple}${isCross ? ' (cross-compiling)' : ''}`);

const cargoArgs = ['build', '--release'];
if (isCross) cargoArgs.push('--target', triple);

execFileSync('cargo', cargoArgs, { cwd: backendDir, stdio: 'inherit' });

// Where cargo put the binary: cross builds land in target/<triple>/release.
const builtDir = isCross ? join(backendDir, 'target', triple, 'release') : releaseDir;
const binaryName = process.platform === 'win32' ? 'prism-backend-rust.exe' : 'prism-backend-rust';
const built = join(builtDir, binaryName);

if (!existsSync(built)) {
  throw new Error(`Expected the backend binary at ${built}, but it is not there.`);
}

if (!existsSync(releaseDir)) mkdirSync(releaseDir, { recursive: true });

// Tauri appends the triple to the declared externalBin path, so the copy must
// carry it. The extension stays `.exe` on Windows: Tauri looks for
// `prism-backend-rust-<triple>.exe` there.
copyFileSync(built, sidecar);
console.log(`[build-sidecar] wrote ${sidecar}`);
