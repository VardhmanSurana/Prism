#!/usr/bin/env node
/**
 * Bumps the Prism version across every manifest in this repository.
 *
 * Usage: node scripts/bump-version.mjs <version>
 *   e.g. node scripts/bump-version.mjs 0.2.0
 *
 * Updates:
 *   - package.json (root)
 *   - frontend/package.json
 *   - frontend/src-tauri/tauri.conf.json
 *   - backend_rust/Cargo.toml + backend_rust/Cargo.lock
 *   - cli/Cargo.toml + cli/Cargo.lock
 *   - relay/Cargo.toml + relay/Cargo.lock
 *
 * The mobile app lives in a separate repository (prism-mobile) and is not
 * touched here.
 */
import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, '..');

const raw = process.argv[2];
if (!raw || !/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?$/.test(raw)) {
  console.error('Usage: node scripts/bump-version.mjs <semver>   (e.g. 0.1.0)');
  process.exit(1);
}
const version = raw;
const changed = [];

function read(path) {
  return readFileSync(join(root, path), 'utf8');
}

function write(path, before, after) {
  if (before === after) return;
  writeFileSync(join(root, path), after);
  changed.push(path);
}

function bumpJson(path) {
  const before = read(path);
  const parsed = JSON.parse(before);
  parsed.version = version;
  write(path, before, `${JSON.stringify(parsed, null, 2)}\n`);
}

function bumpCargoToml(path) {
  const before = read(path);
  // Only the [package] version, not dependency versions.
  const packageStart = before.indexOf('[package]');
  if (packageStart === -1) throw new Error(`No [package] section in ${path}`);
  const head = before.slice(0, packageStart);
  const tail = before.slice(packageStart);
  const after = head + tail.replace(/^version\s*=\s*"[^"]*"/m, `version = "${version}"`);
  write(path, before, after);
}

function bumpCargoLock(path, crateName) {
  const before = read(path);
  const pattern = new RegExp(
    `(name = "${crateName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}"\\nversion = ")[^"]*(")`,
  );
  if (!pattern.test(before)) {
    console.warn(`[bump-version] ${crateName} not found in ${path}; skipping`);
    return;
  }
  write(path, before, before.replace(pattern, `$1${version}$2`));
}

bumpJson('package.json');
bumpJson('frontend/package.json');
bumpJson('frontend/src-tauri/tauri.conf.json');
bumpCargoToml('backend_rust/Cargo.toml');
bumpCargoLock('backend_rust/Cargo.lock', 'prism-backend-rust');
bumpCargoToml('cli/Cargo.toml');
bumpCargoLock('cli/Cargo.lock', 'prism-cli');
bumpCargoToml('relay/Cargo.toml');
bumpCargoLock('relay/Cargo.lock', 'prism-relay');

if (changed.length === 0) {
  console.log(`[bump-version] everything is already at ${version}`);
} else {
  console.log(`[bump-version] set ${version} in:`);
  for (const path of changed) console.log(`  - ${path}`);
}
