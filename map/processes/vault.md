---
type: process
status: verified
checked: 2026-12-06
branch: main @ 96e6d92
consumes: [../objects/media/photo.md, ../objects/vault/locked-vault.md, ../objects/vault/vault-key.md, ../objects/settings/secret.md, ../objects/auth/user.md]
produces: [../objects/vault/locked-vault.md, ../objects/media/photo.md, ../objects/vault/vault-key.md, ../objects/settings/secret.md]
---

# vault

Movement: locked folder setup/unlock/lock/encrypt/decrypt; `is_locked`. **Argon2id + AES-256-GCM.** **not `auth`,not `services/secrets` only,not `is_trash`.** `routes/vault`,`vault_crypto`. 

## Input → Movement → Output

**Input** password, `Photo.is_locked`,`vault_key`,`.prism-vault.key`,`locked photo`,`vault thumbnail`. **Movement** `setup_vault`,`unlock_vault`,`recover_vault`,`unlock_vault_escrow`,`lock_vault`,`get_vault_status`,`VaultManager.derive_key`,`encrypt_bytes`,`decrypt_bytes`,`encrypt_file`,`decrypt_file`,`generate_emergency_kit`,`generate_os_escrow`. **Output** `is_locked`, encrypted files, `vault_key`, `.prism-vault.key`, `sealed`. 

## Why this shape

Private media; key in RAM; auto-lock; recovery; `vault_thumb`. `services/secrets` uses `vault_crypto` but separate. not claim `is_locked` file encryption always? **`Photo.is_locked` + `routes/vault`.** 

## Steps

1. `routes/vault.rs`,`services/vault_crypto`. 
2. `Photo.is_locked`,`services/thumbnail::generate_vault_thumbnail`,`vault_thumb`. 
3. `services/secrets`,`settings`. `frontend LockedViewAuth`. 
4. **not `processes/auth`.** Citations `routes/vault`,`services/vault_crypto`,`services/secrets`,`db`,`models`. 

## If you change this

- **Hits:** `routes/vault`,`vault_crypto`,`Photo.is_locked`,`vault_key`,`.prism-vault.key`,`thumbnail`,`secrets`,`frontend`,`CURRENT_SCHEMA_VERSION`. 
- **Does not hit:** `auth`,`Person`,`background_jobs`,`photos_fts`,`map/`. 

## Surfaces

| Surface | Role |
|---|---|
| `backend_rust` | `routes/vault`,`vault_crypto`,`secrets`,`Photo`,`AppState`,`thumbnail` |
| `frontend` | `LockedViewAuth`, locked UI |

## See

- Objects `../objects/vault/`. Source `backend_rust/src/routes/vault.rs`,`backend_rust/src/services/vault_crypto.rs`.
