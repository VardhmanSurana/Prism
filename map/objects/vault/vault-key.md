---
type: object
cluster: vault
universe: live
status: verified
entity: `.prism-vault.key`; `AppState.vault_key`; `services/vault_crypto.rs`; `services/secrets.rs` `load_or_create_master_key`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/main.rs, backend_rust/src/services/vault_crypto.rs, backend_rust/src/services/secrets.rs, backend_rust/src/services/vault_crypto.rs:57, backend_rust/src/services/secrets.rs:10, backend_rust/src/services/secrets.rs:16]
---

# Vault Key

Product vault key; `[u8;32]`,`.prism-vault.key`,`vault_key`,`MASTER_KEY_FILE`,`SEALED_PREFIX`. **not `api-key`,`session`,`TAURI_SIGNING_PRIVATE_KEY`.** `*.key` gitignored. 

## Why this shape

AES-256-GCM key; `vault_crypto` `derive_key` Argon2id; `AppState.vault_key` `parking_lot::RwLock`,`OS entropy`,`auto-generated`, `services/secrets` `.prism-vault.key` `0600`,`sealed:<base64(nonce+ciphertext)>`. `vault_key` `RwLock`. `services/secrets`. Not claim `.prism-vault.key` format always raw 32? `secrets` 32 bytes. 

## Shape

- `AppState.vault_key`; `.prism-vault.key`; `VaultManager`; `MASTER_KEY_FILE=".prism-vault.key"`,`SEALED_PREFIX="sealed:"`,`load_or_create_master_key`,`OsRng`,`0600`. `vault_crypto`. `secrets`. `*.key`,`*.prism-vault.key`. 

## Connected to

- **owns:** key material.
- **owned-by:** `AppState`,`vault_crypto`,`secrets`.
- **joins:** `locked-vault`,`services/secrets`,`settings`,`Photo`,`api-key` no.
- **looks-like-but-is-not:** `api-key`,`token`,`vault password`,`TAURI_SIGNING_PRIVATE_KEY`,`*.prism-vault.key` vs `.prism-vault.key`,`MASTER_KEY` env.

## If you change this

- **Hits:** `vault_crypto`,`secrets`,`AppState`,`locked-vault`,`services/secrets`,`*.key`,`frontend` no,`prism-server`. **never commit secret.** 
- **Does not hit:** `auth`,`session-token`,`api-key`,`photos`,`background_jobs`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `vault_crypto`,`secrets`,`AppState`,`.prism-vault.key` |
| `prism-server` | `/data`,`.prism-vault.key`,encrypted at rest |

## See

- Source: `backend_rust/src/services/vault_crypto.rs`, `backend_rust/src/services/secrets.rs`, `backend_rust/src/main.rs`, `.gitignore`.
