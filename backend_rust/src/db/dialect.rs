//! SQL dialect helpers.
//!
//! Prism's SQL was written for SQLite. This module names each construct that a
//! Postgres backend would have to translate, so the audit of dialect-specific
//! SQL is a closed list instead of a grep exercise. Everything here renders for
//! SQLite today; a Postgres backend would match on the same enum and render its
//! own syntax.

/// A SQL construct whose spelling differs between SQLite and Postgres.
///
/// This is the audit list for the port: not every variant is rendered by code
/// yet, so unused ones are expected until their call sites are migrated.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialectConstruct {
    /// Current UTC timestamp as `'YYYY-MM-DD HH:MM:SS'` text.
    /// SQLite: `CURRENT_TIMESTAMP` (same value as `datetime('now')`, but no
    /// parentheses, so it is safe inside `format!`); Postgres:
    /// `to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS')`.
    Now,
    /// Current UTC timestamp plus an interval in seconds, as the same text.
    /// SQLite: `datetime('now', '+N seconds')`; Postgres: `... + interval 'N seconds'`.
    NowPlusSeconds,
    /// Current UTC timestamp minus an interval in seconds.
    NowMinusSeconds,
    /// Current UTC date.
    /// SQLite: `date('now')`; Postgres: `(now() AT TIME ZONE 'UTC')::date`.
    Today,
    /// Auto-incrementing row id of the last insert on this connection.
    /// SQLite: `last_insert_rowid()`; Postgres: use `RETURNING id` instead.
    LastInsertRowId,
    /// Insert that silently skips conflicts.
    /// SQLite: `INSERT OR IGNORE`; Postgres: `INSERT ... ON CONFLICT DO NOTHING`.
    InsertOrIgnore,
    /// Upsert that overwrites on conflict.
    /// SQLite: `INSERT OR REPLACE`; Postgres: `INSERT ... ON CONFLICT (...) DO UPDATE SET ...`.
    InsertOrReplace,
    /// Case-insensitive substring match.
    /// SQLite: `x LIKE ?` (`case_sensitive_like` off); Postgres: `x ILIKE ?`.
    LikeCaseInsensitive,
}

/// The SQL dialect in use. One variant today; `Postgres` is added when that
/// backend is ported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    Sqlite,
}

impl Dialect {
    pub const fn current() -> Self {
        Dialect::Sqlite
    }

    /// Render a construct for this dialect.
    #[allow(dead_code)]
    pub fn render(&self, construct: DialectConstruct) -> String {
        match self {
            Dialect::Sqlite => match construct {
                DialectConstruct::Now => "CURRENT_TIMESTAMP".to_string(),
                DialectConstruct::NowPlusSeconds => "datetime('now', '+N seconds')".to_string(),
                DialectConstruct::NowMinusSeconds => "datetime('now', '-N seconds')".to_string(),
                DialectConstruct::Today => "date('now')".to_string(),
                DialectConstruct::LastInsertRowId => "last_insert_rowid()".to_string(),
                DialectConstruct::InsertOrIgnore => "INSERT OR IGNORE".to_string(),
                DialectConstruct::InsertOrReplace => "INSERT OR REPLACE".to_string(),
                DialectConstruct::LikeCaseInsensitive => "LIKE".to_string(),
            },
        }
    }
}

impl Dialect {
    /// Case-insensitive substring match.
    ///
    /// SQLite's `LIKE` is case-insensitive for ASCII by default, so it is used
    /// as-is; Postgres needs `ILIKE` for the same behaviour.
    pub fn like(&self) -> &'static str {
        match self {
            Dialect::Sqlite => "LIKE",
        }
    }
}

impl Dialect {
    /// Schema-version read/write and integrity checks.
    ///
    /// SQLite keeps its version in `PRAGMA user_version`; Postgres has no such
    /// pragma, so it would read `schema_migrations` instead. The integrity
    /// check has no Postgres equivalent either (SQLite's `quick_check` walks
    /// the b-tree); Postgres would rely on `pg_dump`/`amcheck`.
    pub fn user_version_stmt(&self, version: Option<i32>) -> String {
        match (self, version) {
            (Dialect::Sqlite, Some(v)) => format!("PRAGMA user_version = {v};"),
            (Dialect::Sqlite, None) => "PRAGMA user_version;".to_string(),
            // A second backend would read the migration ledger instead.
            #[allow(unreachable_patterns)]
            (_, Some(_)) => unreachable!("schema version is written through MIGRATIONS"),
            #[allow(unreachable_patterns)]
            (_, None) => "SELECT MAX(version) FROM schema_migrations".to_string(),
        }
    }

    /// Cheap statement that verifies the database file is not corrupt.
    pub fn quick_check_stmt(&self) -> &'static str {
        match self {
            Dialect::Sqlite => "PRAGMA quick_check;",
        }
    }

    /// Full statement that verifies the database file is not corrupt.
    pub fn integrity_check_stmt(&self) -> &'static str {
        match self {
            Dialect::Sqlite => "PRAGMA integrity_check;",
        }
    }
}

impl Dialect {
    /// Rewrite a statement's SQLite-specific prefix/suffix into this dialect.
    ///
    /// `INSERT OR IGNORE INTO t ...` becomes `INSERT INTO t ... ON CONFLICT DO
    /// NOTHING` on Postgres, and `INSERT OR REPLACE INTO t ...` becomes
    /// `INSERT INTO t ... ON CONFLICT DO UPDATE ...` (which needs the conflict
    /// target, so the caller must render it with [`DialectConstruct::InsertOrReplace`]).
    /// SQLite returns the SQL unchanged.
    pub fn insert_prefix(&self, sql: &str, construct: DialectConstruct) -> String {
        let rewritten = match construct {
            DialectConstruct::InsertOrIgnore => sql
                .replacen("INSERT OR IGNORE INTO", "INSERT INTO", 1)
                .replacen("INSERT OR IGNORE", "INSERT", 1),
            // `INSERT OR REPLACE` deletes the conflicting row and re-inserts;
            // the closest portable upsert overwrites every non-key column.
            // Conflicting non-key columns are overwritten with the inserted
            // values (SQLite's `excluded.` row), whatever their names.
            DialectConstruct::InsertOrReplace => {
                let sql = sql
                    .replacen("INSERT OR REPLACE INTO", "INSERT INTO", 1)
                    .replacen("INSERT OR REPLACE", "INSERT", 1);
                match (sql.find('('), sql.rfind(')')) {
                    (Some(start), Some(end)) if end > start => {
                        let columns: Vec<&str> = sql[start + 1..end]
                            .split(',')
                            .map(|column| column.trim())
                            .filter(|column| !column.is_empty())
                            .collect();
                        let assignments: Vec<String> = columns
                            .iter()
                            .map(|column| format!("{column} = excluded.{column}"))
                            .collect();
                        format!("{sql} ON CONFLICT DO UPDATE SET {}", assignments.join(", "))
                    }
                    _ => sql,
                }
            }
            _ => return sql.to_string(),
        };
        match self {
            // SQLite keeps its own syntax verbatim.
            Dialect::Sqlite => sql.to_string(),
            // `Postgres` lands here once the backend exists: it rewrites the
            // prefix and appends the matching conflict clause.
            #[allow(unreachable_patterns)]
            _ if construct == DialectConstruct::InsertOrIgnore => {
                rewritten + " ON CONFLICT DO NOTHING"
            }
            #[allow(unreachable_patterns)]
            _ => rewritten,
        }
    }
}

impl Dialect {
    /// Id of the row the last insert created.
    ///
    /// SQLite: `last_insert_rowid()`. A Postgres backend would instead append
    /// `RETURNING id` to the insert and read the row from `fetch_one`.
    pub fn last_insert_id(&self, result: &sqlx::sqlite::SqliteQueryResult) -> i64 {
        match self {
            Dialect::Sqlite => result.last_insert_rowid(),
        }
    }
}

/// Build the SQLite modifier string for [`Dialect::now_plus_param`].
pub fn seconds_modifier(seconds: i64) -> String {
    format!(
        "{}{} seconds",
        if seconds < 0 { "-" } else { "+" },
        seconds.abs()
    )
}

impl Dialect {
    /// The current UTC timestamp expression for use inside a `format!` string.
    ///
    /// Unlike [`Dialect::render`] this never yields braces, so call sites can
    /// keep writing `format!("... = {}, ...", crate::db::now())`.
    pub fn now(&self) -> &'static str {
        match self {
            Dialect::Sqlite => "CURRENT_TIMESTAMP",
        }
    }

    /// `now()` shifted by a literal number of seconds.
    #[allow(dead_code)] // Only tests of other modules use it today.
    pub fn now_plus_seconds(&self, seconds: i64) -> String {
        match self {
            Dialect::Sqlite => format!("datetime('now', '{}')", seconds_modifier(seconds)),
        }
    }

    /// `now()` shifted by a bound parameter.
    ///
    /// SQLite: `datetime('now', ?)` with [`seconds_modifier`] as the bind.
    pub fn now_plus_param(&self) -> &'static str {
        match self {
            Dialect::Sqlite => "datetime('now', ?)",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_rendering_matches_the_sql_used_in_the_codebase() {
        let dialect = Dialect::current();
        assert_eq!(dialect.render(DialectConstruct::Now), "CURRENT_TIMESTAMP");
        assert_eq!(dialect.now(), "CURRENT_TIMESTAMP");
        assert_eq!(
            dialect.now_plus_seconds(600),
            "datetime('now', '+600 seconds')"
        );
        assert_eq!(dialect.render(DialectConstruct::Today), "date('now')");
        assert_eq!(
            dialect.render(DialectConstruct::LastInsertRowId),
            "last_insert_rowid()"
        );
        assert_eq!(dialect.now_plus_param(), "datetime('now', ?)");
    }

    #[test]
    fn sqlite_keeps_insert_statements_verbatim() {
        let dialect = Dialect::current();
        let sql = "INSERT OR IGNORE INTO photo_albums (photo_id, album_id) VALUES (?, ?)";
        assert_eq!(
            dialect.insert_prefix(sql, DialectConstruct::InsertOrIgnore),
            sql
        );
        assert_eq!(
            dialect.insert_prefix(
                "INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)",
                DialectConstruct::InsertOrReplace
            ),
            "INSERT OR REPLACE INTO settings (key, value) VALUES (?, ?)"
        );
    }

    #[test]
    fn seconds_modifier_formats_signed_intervals() {
        assert_eq!(seconds_modifier(30), "+30 seconds");
        assert_eq!(seconds_modifier(-30), "-30 seconds");
        assert_eq!(seconds_modifier(0), "+0 seconds");
    }
}
