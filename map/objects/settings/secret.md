---
type: object
cluster: settings
universe: live
status: verified
entity: backend_rust/src/services/secrets.rs; `settings` sealed `sealed:`; `vault_crypto` AES-256-GCM; `.prism-vault.key`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/services/secrets.rs, backend_rust/src/services/vault_crypto.rs, backend_rust/src/db.rs:264, backend_rust/src/main.rs, .gitignore]
---

# Secret

Product secret; no `Secret` struct. `services/secrets`,**AES-256-GCM `sealed:` in `settings`**,`.prism-vault.key`,`vault-key`. API keys/provider creds. **not `setting` plaintext,not `api-key` env,not `vault` `is_locked`.** never commit. 

## Why this shape

Encrypted secrets in `settings`; `load_or_create_master_key` `.prism-vault.key` `0600`; `seal`/`unseal` `sealed:<base64(nonce+ciphertext)>`; `vault_crypto`. `*.key`,`.env` ignored. 

## Shape

- `services/secrets`,`vault_crypto`,`settings`,`sealed:`,`MASTER_KEY_FILE`,`load_or_create_master_key`,`seal`,`unseal`,`.prism-vault.key`,`*.key`. `API key` provider. 

## Connected to

- **owns:** nothing.
- **owned-by:** `services/secrets`,`vault_crypto`,`settings`.
- **joins:** `vault-key`,`locked-vault`,`setting`,`api-key`,`feature`,`provider`,`prism-server`.
- **looks-like-but-is-not:** `setting`,`api-key`,`vault-key`,`TAURI_SIGNING_PRIVATE_KEY`,`*.env`,`password`,`vault` `is_locked`.

## If you change this

- **Hits:** `secrets`,`vault_crypto`,`settings`,`.prism-vault.key`,`providers`,`frontend`,`prism-server`. **never commit secret; `.env`,`*.key` ignored.** 
- **Does not hit:** `photos`,`background_jobs`,`photos_fts`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `services/secrets`,`vault_crypto`,`settings` |
| `prism-server` | encrypted at rest, no `.env` required |

## See

- Source: `backend_rust/src/services/secrets.rs`, `backend_rust/src/services/vault_crypto.rs`, `.gitignore`.
