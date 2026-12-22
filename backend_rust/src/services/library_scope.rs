//! Opt-in per-user libraries.
//!
//! The default is `library_mode = "shared"`: one library, every signed-in
//! account sees every photo, exactly like earlier builds. Turning the mode to
//! `"per_user"` scopes the library to whoever imported a photo:
//!
//! - `photos.owner_id IS NULL` is a *shared* photo (imported before the switch,
//!   or by the machine itself) and stays visible to everyone.
//! - `photos.owner_id = <user>` belongs to that account. Other accounts cannot
//!   list it, search it, or fetch it by id.
//! - Admins and the loopback machine owner always see everything, so a
//!   library cannot lock its own administrator out.
//!
//! Enforcement lives in three places: the photo listing, the fused search, and
//! the credential gate (which owns every `/api/v1/photos/:id` request, so
//! thumbnails, files and mutations are covered by one check).

use crate::db::DbPool;
use crate::routes::RequestPrincipal;

/// `settings` key holding the mode.
pub const SETTING_KEY: &str = "library_mode";
/// One library for everyone (default).
pub const MODE_SHARED: &str = "shared";
/// Each account sees only what it imported, plus shared photos.
pub const MODE_PER_USER: &str = "per_user";

/// The stored mode, or `shared` when unset (older databases).
pub async fn mode(db: &DbPool) -> String {
    let stored: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
        .bind(SETTING_KEY)
        .fetch_optional(db)
        .await
        .ok()
        .flatten();
    match stored.as_deref() {
        Some(MODE_PER_USER) => MODE_PER_USER.to_string(),
        _ => MODE_SHARED.to_string(),
    }
}

pub async fn is_per_user(db: &DbPool) -> bool {
    mode(db).await == MODE_PER_USER
}

/// Stores the mode. Rejects anything but the two known values.
pub async fn set_mode(db: &DbPool, requested: &str) -> Result<String, String> {
    let value = match requested.trim() {
        MODE_SHARED => MODE_SHARED,
        MODE_PER_USER => MODE_PER_USER,
        other => {
            return Err(format!(
                "unknown library mode {other:?}; expected {MODE_SHARED:?} or {MODE_PER_USER:?}"
            ))
        }
    };
    sqlx::query(&crate::db::insert_ignore(
        "INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)",
    ))
    .bind(SETTING_KEY)
    .bind(value)
    .execute(db)
    .await
    .map_err(|e| e.to_string())?;
    Ok(value.to_string())
}

/// Which photos one request may see.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PhotoScope {
    /// True when the library is in per-user mode.
    pub per_user: bool,
    /// The account the filter applies to; `None` means "no filter".
    pub owner_filter: Option<i64>,
}

impl PhotoScope {
    /// Resolves the scope for a request. Shared mode, admins, the loopback
    /// owner and credentials without a user row (the API key, which is an
    /// admin credential) always see the whole library.
    pub async fn for_principal(db: &DbPool, principal: Option<&RequestPrincipal>) -> Self {
        if !is_per_user(db).await {
            return Self {
                per_user: false,
                owner_filter: None,
            };
        }
        let Some(principal) = principal else {
            // Unauthenticated callers never reach a gated handler; treating
            // them as unfiltered matches the shared default for tests.
            return Self {
                per_user: true,
                owner_filter: None,
            };
        };
        if principal.is_admin() || principal.kind == crate::routes::PrincipalKind::Loopback {
            return Self {
                per_user: true,
                owner_filter: None,
            };
        }
        Self {
            per_user: true,
            owner_filter: principal.user_id,
        }
    }

    /// SQL predicate to append to a `WHERE` clause; bind `owner_filter` first.
    pub fn sql_filter(&self) -> Option<&'static str> {
        self.owner_filter
            .map(|_| " AND (owner_id IS NULL OR owner_id = ?)")
    }

    /// Alias-aware variant for joined queries, e.g. `sql_filter_for("p")` →
    /// `" AND (p.owner_id IS NULL OR p.owner_id = ?)"`. Bind `owner_filter` first.
    pub fn sql_filter_for(&self, alias: &str) -> Option<String> {
        self.owner_filter
            .map(|_| format!(" AND ({alias}.owner_id IS NULL OR {alias}.owner_id = ?)"))
    }

    /// Whether this scope actually hides any photos.
    pub fn is_filtered(&self) -> bool {
        self.owner_filter.is_some()
    }

    /// Whether a photo with this owner is visible.
    pub fn allows(&self, owner_id: Option<i64>) -> bool {
        match (self.owner_filter, owner_id) {
            (None, _) => true,
            (Some(_), None) => true,
            (Some(user), Some(owner)) => user == owner,
        }
    }
}

/// Owner of the photo named by an id or UUID, or `None` when no such row
/// exists. `Some(None)` is a shared photo.
pub async fn owner_of(db: &DbPool, identifier: &str) -> Result<Option<Option<i64>>, sqlx::Error> {
    if let Ok(id) = identifier.parse::<i64>() {
        sqlx::query_scalar("SELECT owner_id FROM photos WHERE id = ?")
            .bind(id)
            .fetch_optional(db)
            .await
    } else {
        sqlx::query_scalar("SELECT owner_id FROM photos WHERE uuid = ?")
            .bind(identifier)
            .fetch_optional(db)
            .await
    }
}

/// Stamps a freshly imported photo with its owner. Shared mode leaves the row
/// alone so switching the mode later does not retroactively hide imports.
pub async fn assign_owner(
    db: &DbPool,
    photo_id: i64,
    principal: Option<&RequestPrincipal>,
) -> Result<(), sqlx::Error> {
    if !is_per_user(db).await {
        return Ok(());
    }
    let Some(user_id) = principal.and_then(|p| p.user_id) else {
        return Ok(());
    };
    sqlx::query("UPDATE photos SET owner_id = ? WHERE id = ?")
        .bind(user_id)
        .bind(photo_id)
        .execute(db)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routes::{PrincipalKind, RequestPrincipal};

    fn principal(kind: PrincipalKind, user_id: Option<i64>, role: &str) -> RequestPrincipal {
        RequestPrincipal {
            kind,
            user_id,
            username: String::new(),
            role: role.to_string(),
            session_id: None,
        }
    }

    /// A file-backed database per test: `sqlite::memory:` is shared across the
    /// process's pool connections, which would let parallel tests see each
    /// other's `library_mode` and serialize on one write lock.
    async fn test_db(name: &str) -> (DbPool, std::path::PathBuf) {
        let path = std::env::temp_dir().join(format!(
            "prism-library-scope-{}-{name}.db",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let url = format!("sqlite://{}", path.to_string_lossy());
        (crate::db::init_db(&url).await.unwrap(), path)
    }

    /// Creates a user row so an owned photo passes the foreign key.
    async fn user(db: &DbPool, id: i64) -> i64 {
        sqlx::query(
            "INSERT INTO users (id, uuid, username, email, password_hash, role) \
             VALUES (?, ?, ?, ?, 'x', 'user')",
        )
        .bind(id)
        .bind(format!("user-{id}"))
        .bind(format!("user{id}"))
        .bind(format!("user{id}@example.test"))
        .execute(db)
        .await
        .unwrap();
        id
    }

    async fn photo(db: &DbPool, uuid: &str, owner: Option<i64>) -> i64 {
        let res = sqlx::query(
            "INSERT INTO photos (uuid, filename, path, width, height, aspect_ratio, owner_id) \
             VALUES (?, ?, ?, 4, 3, 1.333, ?)",
        )
        .bind(uuid)
        .bind(format!("{uuid}.jpg"))
        .bind(format!("/tmp/{uuid}.jpg"))
        .bind(owner)
        .execute(db)
        .await
        .unwrap();
        crate::db::last_insert_id(&res)
    }

    #[tokio::test]
    async fn shared_mode_never_filters() {
        let (db, path) = test_db("shared").await;
        let scope = PhotoScope::for_principal(
            &db,
            Some(&principal(PrincipalKind::Session, Some(2), "user")),
        )
        .await;
        assert!(!scope.per_user);
        assert_eq!(scope.owner_filter, None);
        assert_eq!(scope.sql_filter(), None);
        assert!(scope.allows(Some(1)));
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn per_user_mode_scopes_regular_accounts_but_not_admins() {
        let (db, path) = test_db("per-user").await;
        set_mode(&db, MODE_PER_USER).await.unwrap();

        let user = PhotoScope::for_principal(
            &db,
            Some(&principal(PrincipalKind::Session, Some(2), "user")),
        )
        .await;
        assert_eq!(user.owner_filter, Some(2));
        assert!(user.allows(None));
        assert!(user.allows(Some(2)));
        assert!(!user.allows(Some(1)));
        assert_eq!(
            user.sql_filter(),
            Some(" AND (owner_id IS NULL OR owner_id = ?)")
        );

        let admin = PhotoScope::for_principal(
            &db,
            Some(&principal(PrincipalKind::Session, Some(9), "admin")),
        )
        .await;
        assert_eq!(admin.owner_filter, None);
        assert!(admin.allows(Some(1)));

        let machine = PhotoScope::for_principal(
            &db,
            Some(&principal(PrincipalKind::Loopback, None, "admin")),
        )
        .await;
        assert_eq!(machine.owner_filter, None);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn owner_lookup_distinguishes_shared_owned_and_missing() {
        let (db, path) = test_db("owner-lookup").await;
        let owner = user(&db, 7).await;
        let shared = photo(&db, "shared-1", None).await;
        let owned = photo(&db, "owned-1", Some(owner)).await;

        assert_eq!(
            owner_of(&db, &shared.to_string()).await.unwrap(),
            Some(None)
        );
        assert_eq!(owner_of(&db, "owned-1").await.unwrap(), Some(Some(7)));
        assert_eq!(
            owner_of(&db, &owned.to_string()).await.unwrap(),
            Some(Some(7))
        );
        assert_eq!(owner_of(&db, "does-not-exist").await.unwrap(), None);
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn assign_owner_only_stamps_in_per_user_mode() {
        let (db, path) = test_db("assign-owner").await;
        let owner = user(&db, 3).await;
        let id = photo(&db, "p1", None).await;
        let caller = principal(PrincipalKind::Session, Some(owner), "user");

        assign_owner(&db, id, Some(&caller)).await.unwrap();
        assert_eq!(owner_of(&db, "p1").await.unwrap(), Some(None));

        set_mode(&db, MODE_PER_USER).await.unwrap();
        assign_owner(&db, id, Some(&caller)).await.unwrap();
        assert_eq!(owner_of(&db, "p1").await.unwrap(), Some(Some(3)));
        drop(db);
        let _ = std::fs::remove_file(path);
    }

    #[tokio::test]
    async fn set_mode_rejects_unknown_values() {
        let (db, path) = test_db("set-mode").await;
        assert!(set_mode(&db, "everyone").await.is_err());
        assert_eq!(mode(&db).await, MODE_SHARED);
        assert_eq!(set_mode(&db, MODE_PER_USER).await.unwrap(), MODE_PER_USER);
        assert_eq!(mode(&db).await, MODE_PER_USER);
        drop(db);
        let _ = std::fs::remove_file(path);
    }
}
