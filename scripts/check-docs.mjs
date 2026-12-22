#!/usr/bin/env node
// Guards against documentation drift: the schema version and every named
// migration in `backend_rust/src/db.rs` must be reflected in docs/DATABASE.md.
// Run from the repo root: `node scripts/check-docs.mjs`
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { dirname, join } from 'node:path';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const dbRs = readFileSync(join(root, 'backend_rust/src/db.rs'), 'utf8');
const databaseMd = readFileSync(join(root, 'docs/DATABASE.md'), 'utf8');

const failures = [];

const versionMatch = dbRs.match(/const CURRENT_SCHEMA_VERSION: i32 = (\d+);/);
if (!versionMatch) {
  failures.push('Could not find CURRENT_SCHEMA_VERSION in backend_rust/src/db.rs');
} else {
  const version = versionMatch[1];
  const docVersions = [
    ...databaseMd.matchAll(/(?:PRAGMA user_version = |CURRENT_SCHEMA_VERSION = )(\d+)/g),
  ].map((m) => m[1]);
  if (docVersions.length === 0) {
    failures.push('docs/DATABASE.md does not state a schema version');
  }
  for (const docVersion of docVersions) {
    if (docVersion !== version) {
      failures.push(
        `docs/DATABASE.md states schema version ${docVersion}, code is ${version}`,
      );
    }
  }
}

// Every migration name after the baseline must appear in DATABASE.md so a new
// migration without a doc row fails CI.
const migrationNames = [...dbRs.matchAll(/name: "([a-z0-9_]+)",/g)]
  .map((m) => m[1])
  .filter((name) => name !== 'name');
for (const name of new Set(migrationNames)) {
  if (!databaseMd.includes(name)) {
    failures.push(`Migration "${name}" is not documented in docs/DATABASE.md`);
  }
}

if (failures.length > 0) {
  console.error('Documentation drift detected:');
  for (const failure of failures) console.error(`  - ${failure}`);
  process.exit(1);
}
console.log('Docs are in sync with the schema.');
