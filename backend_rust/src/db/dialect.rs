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
    /// SQLite: `datetime('now')`; Postgres: `to_char(now() AT TIME ZONE 'UTC', 'YYYY-MM-DD HH24:MI:SS')`.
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
                DialectConstruct::Now => "datetime('now')".to_string(),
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

    /// Render the current time plus an interval bound as a `?` parameter.
    ///
    /// SQLite takes the modifier as a string (`datetime('now', ?)` with
    /// `"+30 seconds"`), which is exactly how the retry backoff is written.
    pub fn now_plus_param(&self) -> &'static str {
        match self {
            Dialect::Sqlite => "datetime('now', ?)",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_rendering_matches_the_sql_used_in_the_codebase() {
        let dialect = Dialect::current();
        assert_eq!(dialect.render(DialectConstruct::Now), "datetime('now')");
        assert_eq!(dialect.render(DialectConstruct::Today), "date('now')");
        assert_eq!(
            dialect.render(DialectConstruct::LastInsertRowId),
            "last_insert_rowid()"
        );
        assert_eq!(dialect.now_plus_param(), "datetime('now', ?)");
    }

    #[test]
    fn seconds_modifier_formats_signed_intervals() {
        assert_eq!(seconds_modifier(30), "+30 seconds");
        assert_eq!(seconds_modifier(-30), "-30 seconds");
        assert_eq!(seconds_modifier(0), "+0 seconds");
    }
}
