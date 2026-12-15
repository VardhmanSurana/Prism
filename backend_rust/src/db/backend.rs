//! Backend abstraction seam for the database.
//!
//! Step 1 of the Postgres migration path: [`Db`] wraps the SQLite pool behind a
//! newtype that derefs to it, so existing call sites (`sqlx::query(..).fetch_all(&state.db)`)
//! keep working unchanged while the type becomes the single place where a second
//! backend can be introduced later. [`Stmt`]/[`Row`] are the portable statement
//! and row adapters for queries that also have to run on Postgres.

use std::ops::Deref;

use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
use sqlx::{Error, Sqlite, SqlitePool, Transaction};

/// The application database handle.
///
/// Today it always wraps a SQLite pool; the enum seam for Postgres is added
/// when a second backend is actually ported.
#[derive(Clone)]
pub struct Db {
    pool: SqlitePool,
}

impl Db {
    /// Wrap an existing SQLite pool.
    pub fn sqlite(pool: SqlitePool) -> Self {
        Self { pool }
    }

    /// The underlying SQLite pool.
    pub fn as_sqlite(&self) -> &SqlitePool {
        &self.pool
    }

    /// Begin a write transaction with `BEGIN IMMEDIATE`.
    ///
    /// sqlx's default `begin()` issues a deferred `BEGIN`: the transaction takes
    /// no lock until its first read or write. A transaction that reads and then
    /// writes must *upgrade* its lock, and if another connection committed in
    /// between, SQLite fails immediately with `SQLITE_BUSY` (a snapshot
    /// conflict) instead of waiting on the busy timeout. Taking the writer slot
    /// up front makes concurrent writers queue on `busy_timeout` instead of
    /// failing mid-transaction.
    pub async fn begin_write(&self) -> Result<Transaction<'static, Sqlite>, Error> {
        self.pool.begin_with("BEGIN IMMEDIATE").await
    }

    /// Execute a portable statement and return every row.
    pub async fn fetch_all(&self, stmt: Stmt) -> Result<Vec<Row>, Error> {
        let mut query = sqlx::query(&stmt.sql);
        for value in stmt.binds {
            query = value.bind_into(query);
        }
        let rows = query.fetch_all(&self.pool).await?;
        Ok(rows.into_iter().map(Row::Sqlite).collect())
    }

    /// Execute a portable statement and return the affected-row count.
    pub async fn execute(&self, stmt: Stmt) -> Result<u64, Error> {
        let mut query = sqlx::query(&stmt.sql);
        for value in stmt.binds {
            query = value.bind_into(query);
        }
        Ok(query.execute(&self.pool).await?.rows_affected())
    }

    /// Execute a portable statement and return the first column of the first row.
    pub async fn fetch_one_scalar<T>(&self, stmt: Stmt) -> Result<T, Error>
    where
        T: for<'r> sqlx::Decode<'r, Sqlite> + sqlx::Type<Sqlite> + Send + Unpin,
    {
        let mut query = sqlx::query_scalar::<_, T>(&stmt.sql);
        for value in stmt.binds {
            query = value.bind_scalar(query);
        }
        query.fetch_one(&self.pool).await
    }
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Db").field(&self.pool).finish()
    }
}

impl Deref for Db {
    type Target = SqlitePool;

    fn deref(&self) -> &Self::Target {
        &self.pool
    }
}

/// Lets every existing `sqlx::query(..).fetch_all(&state.db)` call site keep
/// working: sqlx requires the executor type itself to implement `Executor`, and
/// that is not inherited through `Deref`. Each method forwards to the pool.
impl<'c> sqlx::Executor<'c> for &'c Db {
    type Database = Sqlite;

    fn fetch_many<'e, 'q: 'e, E>(
        self,
        query: E,
    ) -> futures::stream::BoxStream<
        'e,
        Result<sqlx::Either<sqlx::sqlite::SqliteQueryResult, sqlx::sqlite::SqliteRow>, Error>,
    >
    where
        'c: 'e,
        E: 'q + sqlx::Execute<'q, Self::Database>,
    {
        self.pool.fetch_many(query)
    }

    fn fetch_optional<'e, 'q: 'e, E>(
        self,
        query: E,
    ) -> futures::future::BoxFuture<'e, Result<Option<sqlx::sqlite::SqliteRow>, Error>>
    where
        'c: 'e,
        E: 'q + sqlx::Execute<'q, Self::Database>,
    {
        self.pool.fetch_optional(query)
    }

    fn prepare_with<'e, 'q: 'e>(
        self,
        sql: &'q str,
        parameters: &'e [<Sqlite as sqlx::Database>::TypeInfo],
    ) -> futures::future::BoxFuture<'e, Result<<Sqlite as sqlx::Database>::Statement<'q>, Error>>
    {
        self.pool.prepare_with(sql, parameters)
    }

    fn describe<'e, 'q: 'e>(
        self,
        sql: &'q str,
    ) -> futures::future::BoxFuture<'e, Result<sqlx::Describe<Self::Database>, Error>> {
        self.pool.describe(sql)
    }
}

impl From<SqlitePool> for Db {
    fn from(pool: SqlitePool) -> Self {
        Self::sqlite(pool)
    }
}

/// A portable SQL statement: SQL text plus bound values.
///
/// The SQL uses `?` placeholders (SQLite's syntax). A Postgres backend would
/// rewrite them to `$1..$n` before execution, so call sites never change.
pub struct Stmt {
    sql: String,
    binds: Vec<Bind>,
}

impl Stmt {
    pub fn new(sql: impl Into<String>) -> Self {
        Self {
            sql: sql.into(),
            binds: Vec::new(),
        }
    }

    pub fn bind(mut self, value: impl Into<Bind>) -> Self {
        self.binds.push(value.into());
        self
    }
}

/// Values a [`Stmt`] can bind, independent of the backend's native types.
pub enum Bind {
    Int(i64),
    Real(f64),
    Text(String),
    Bytes(Vec<u8>),
    Null,
}

impl Bind {
    fn bind_into<'q>(
        self,
        query: sqlx::query::Query<'q, Sqlite, sqlx::sqlite::SqliteArguments<'q>>,
    ) -> sqlx::query::Query<'q, Sqlite, sqlx::sqlite::SqliteArguments<'q>> {
        match self {
            Bind::Int(v) => query.bind(v),
            Bind::Real(v) => query.bind(v),
            Bind::Text(v) => query.bind(v),
            Bind::Bytes(v) => query.bind(v),
            Bind::Null => query.bind(Option::<String>::None),
        }
    }

    fn bind_scalar<'q, T>(
        self,
        query: sqlx::query::QueryScalar<'q, Sqlite, T, sqlx::sqlite::SqliteArguments<'q>>,
    ) -> sqlx::query::QueryScalar<'q, Sqlite, T, sqlx::sqlite::SqliteArguments<'q>>
    where
        T: for<'r> sqlx::Decode<'r, Sqlite> + sqlx::Type<Sqlite>,
    {
        match self {
            Bind::Int(v) => query.bind(v),
            Bind::Real(v) => query.bind(v),
            Bind::Text(v) => query.bind(v),
            Bind::Bytes(v) => query.bind(v),
            Bind::Null => query.bind(Option::<String>::None),
        }
    }
}

impl From<i64> for Bind {
    fn from(v: i64) -> Self {
        Bind::Int(v)
    }
}
impl From<f64> for Bind {
    fn from(v: f64) -> Self {
        Bind::Real(v)
    }
}
impl From<&str> for Bind {
    fn from(v: &str) -> Self {
        Bind::Text(v.to_string())
    }
}
impl From<String> for Bind {
    fn from(v: String) -> Self {
        Bind::Text(v)
    }
}
impl From<Vec<u8>> for Bind {
    fn from(v: Vec<u8>) -> Self {
        Bind::Bytes(v)
    }
}

/// A row returned by [`Db::fetch_all`].
pub enum Row {
    Sqlite(sqlx::sqlite::SqliteRow),
}

impl Row {
    pub fn get_i64(&self, index: usize) -> i64 {
        use sqlx::Row as _;
        match self {
            Row::Sqlite(row) => row.get::<i64, _>(index),
        }
    }

    pub fn get_opt_i64(&self, index: usize) -> Option<i64> {
        use sqlx::Row as _;
        match self {
            Row::Sqlite(row) => row.get::<Option<i64>, _>(index),
        }
    }

    pub fn get_string(&self, index: usize) -> String {
        use sqlx::Row as _;
        match self {
            Row::Sqlite(row) => row.get::<String, _>(index),
        }
    }

    pub fn get_opt_string(&self, index: usize) -> Option<String> {
        use sqlx::Row as _;
        match self {
            Row::Sqlite(row) => row.get::<Option<String>, _>(index),
        }
    }

    pub fn get_opt_blob(&self, index: usize) -> Option<Vec<u8>> {
        use sqlx::Row as _;
        match self {
            Row::Sqlite(row) => row.get::<Option<Vec<u8>>, _>(index),
        }
    }
}

/// Connection options shared by every SQLite pool, wherever it is created.
pub fn sqlite_connect_options(database_url: &str) -> Result<SqliteConnectOptions, Error> {
    use std::str::FromStr;
    SqliteConnectOptions::from_str(database_url).map(|options| {
        options
            .create_if_missing(true)
            .synchronous(sqlx::sqlite::SqliteSynchronous::Normal)
            .busy_timeout(std::time::Duration::from_secs(10))
            .pragma("cache_size", "-131072")
            .pragma("mmap_size", "268435456")
            .pragma("temp_store", "MEMORY")
    })
}

/// Build a configured SQLite pool (used by tests and tooling).
#[cfg_attr(not(test), allow(dead_code))]
pub async fn connect_sqlite(database_url: &str) -> Result<Db, Error> {
    let options = sqlite_connect_options(database_url)?;
    let pool = SqlitePoolOptions::new()
        .max_connections(10)
        .connect_with(options)
        .await?;
    Ok(Db::sqlite(pool))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn portable_statements_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("backend.db").display());
        let db = connect_sqlite(&url).await.unwrap();

        db.execute(Stmt::new(
            "CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT, score REAL, data BLOB)",
        ))
        .await
        .unwrap();

        db.execute(
            Stmt::new("INSERT INTO items (name, score, data) VALUES (?, ?, ?)")
                .bind("first")
                .bind(1.5f64)
                .bind(vec![1u8, 2, 3]),
        )
        .await
        .unwrap();
        db.execute(Stmt::new("INSERT INTO items (name) VALUES (?)").bind("second"))
            .await
            .unwrap();

        let rows = db
            .fetch_all(Stmt::new(
                "SELECT id, name, score, data FROM items ORDER BY id",
            ))
            .await
            .unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].get_string(1), "first");
        assert_eq!(rows[0].get_opt_blob(3), Some(vec![1, 2, 3]));
        assert_eq!(rows[1].get_opt_i64(2), None);

        let count: i64 = db
            .fetch_one_scalar(Stmt::new("SELECT COUNT(*) FROM items"))
            .await
            .unwrap();
        assert_eq!(count, 2);
    }

    #[tokio::test]
    async fn begin_write_on_db_serializes_concurrent_writers() {
        use sqlx::Connection as _;

        let dir = tempfile::tempdir().unwrap();
        let url = format!("sqlite://{}", dir.path().join("begin.db").display());
        let db = connect_sqlite(&url).await.unwrap();

        let mut first = db.begin_write().await.unwrap();
        sqlx::query("CREATE TABLE t (id INTEGER PRIMARY KEY, v INTEGER)")
            .execute(&mut *first)
            .await
            .unwrap();

        let second_db = db.clone();
        let second = tokio::spawn(async move {
            let mut tx = second_db.begin_write().await.map_err(|e| e.to_string())?;
            sqlx::query("INSERT INTO t (v) VALUES (2)")
                .execute(&mut *tx)
                .await
                .map_err(|e| e.to_string())?;
            tx.commit().await.map_err(|e| e.to_string())?;
            Ok::<(), String>(())
        });

        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        sqlx::query("INSERT INTO t (v) VALUES (1)")
            .execute(&mut *first)
            .await
            .unwrap();
        first.commit().await.unwrap();

        second
            .await
            .unwrap()
            .expect("second writer waits, then succeeds");
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM t")
            .fetch_one(&*db)
            .await
            .unwrap();
        assert_eq!(count, 2);
    }
}
