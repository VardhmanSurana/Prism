---
type: object
cluster: vault
universe: live
status: verified
entity: `Photo.is_locked`; `routes/vault.rs`; `services/vault_crypto.rs` `VaultManager`; `.prism-vault.key`; `AppState.vault_key`
checked: 2026-12-06
branch: main @ 96e6d92
cites: [backend_rust/src/routes/vault.rs, backend_rust/src/services/vault_crypto.rs, backend_rust/src/models.rs, backend_rust/src/main.rs, backend_rust/src/services/secrets.rs, frontend/components/LockedViewAuth, frontend/components/Editor, README.md]
---

# Locked Vault

Product "Locked Folder Vault"; no `Vault` struct. `Photo.is_locked`, `routes/vault.rs`, `VaultManager`, `vault_crypto`. **Argon2id-derived key + AES-256-GCM**; `.prism-vault.key`,`vault_key`; auto-lock. **not `auth` user lock,not `is_trash`,not `services/secrets`.** 

## Why this shape

Private media encrypted; password→`derive_key`; `unlock/lock`,`setup`,`recover`,`escrow`,`emergency kit`,`os escrow`; `VaultManager` key in RAM. `Photo.is_locked`. `is_locked`≠`is_trash`. `vault_thumb`. `services/secrets` uses vault_crypto for secrets but **separate `settings` secrets**. Not claim all vault route storage details. 

## Shape

- `routes/vault.rs` `get_vault_status`,`setup_vault`,`unlock_vault`,`recover_vault`,`unlock_vault_escrow`,`lock_vault`. 
- `VaultManager` `is_unlocked`,`get_key`,`unlock_with_key`,`lock`,`derive_key`,`encrypt_bytes`,`decrypt_bytes`,`encrypt_file`,`decrypt_file`,`generate_emergency_kit`,`generate_os_escrow`,`get_vault`. **AES-256-GCM** `aes_gcm`,`Argon2id` `argon2`. 
- `Photo.is_locked`,`AppState.vault_key`,`vault_key`. `.prism-vault.key`,`vault-key`. `services/vault_crypto`,`routes/vault`. `frontend LockedViewAuth`. `is_locked`. 

## Connected to

- **owns:** nothing separate; `is_locked`,`vault_key`,`.prism-vault.key`.
- **owned-by:** `routes/vault`,`services/vault_crypto`,`AppState`,`Photo`.
- **joins:** `vault-key`,`Photo`,`thumbnail` `generate_vault_thumbnail`,`services/secrets`,`frontend LockedViewAuth`,`is_locked`.
- **looks-like-but-is-not:** `auth` user,`is_locked` vs `is_trash`,`services/secrets` `sealed:`,`api-key`,`vault_key` vs `.prism-vault.key`,`prism-server` volumes.

## If you change this

- **Hits:** `routes/vault`,`vault_crypto`,`Photo.is_locked`,`vault_key`,`.prism-vault.key`,`thumbnail`,`services/secrets`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `auth`,`Person`,`User`,`background_jobs`,`photos_fts`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/vault`,`vault_crypto`,`secrets`,`AppState`,`Photo` |
| `frontend` | `LockedViewAuth`, locked UI |

## See

- Source: `backend_rust/src/routes/vault.rs`, `backend_rust/src/services/vault_crypto.rs`, `backend_rust/src/services/secrets.rs`.
