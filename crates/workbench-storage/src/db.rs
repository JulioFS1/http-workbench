//! Abertura do banco SQLite e migrações versionadas (`PRAGMA user_version`).

use crate::StorageError;
use rusqlite::Connection;

/// Cada item é uma migração; a posição + 1 é a versão resultante. Nunca altere uma
/// migração já publicada: acrescente outra.
const MIGRATIONS: &[&str] = &[
    // 1: estrutura inicial.
    r#"
    CREATE TABLE meta (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    CREATE TABLE secrets (
        id         TEXT PRIMARY KEY,
        nonce      BLOB NOT NULL,
        ciphertext BLOB NOT NULL,
        created_at INTEGER NOT NULL
    );
    CREATE TABLE collections (
        id          TEXT PRIMARY KEY,
        name        TEXT NOT NULL,
        description TEXT NOT NULL DEFAULT '',
        created_at  INTEGER NOT NULL,
        updated_at  INTEGER NOT NULL
    );
    CREATE TABLE folders (
        id            TEXT PRIMARY KEY,
        collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
        parent_id     TEXT REFERENCES folders(id) ON DELETE CASCADE,
        name          TEXT NOT NULL,
        created_at    INTEGER NOT NULL,
        updated_at    INTEGER NOT NULL
    );
    CREATE INDEX folders_collection ON folders(collection_id);
    CREATE TABLE models (
        id            TEXT PRIMARY KEY,
        collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
        folder_id     TEXT REFERENCES folders(id) ON DELETE CASCADE,
        name          TEXT NOT NULL,
        description   TEXT NOT NULL DEFAULT '',
        method        TEXT NOT NULL,
        url           TEXT NOT NULL,
        request_json  TEXT NOT NULL,
        secret_refs   TEXT NOT NULL DEFAULT '{}',
        created_at    INTEGER NOT NULL,
        updated_at    INTEGER NOT NULL
    );
    CREATE INDEX models_collection ON models(collection_id);
    CREATE TABLE environments (
        id         TEXT PRIMARY KEY,
        name       TEXT NOT NULL,
        position   INTEGER NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL
    );
    -- environment_id NULL = variável global.
    CREATE TABLE variables (
        id             TEXT PRIMARY KEY,
        environment_id TEXT REFERENCES environments(id) ON DELETE CASCADE,
        name           TEXT NOT NULL,
        value          TEXT NOT NULL DEFAULT '',
        secret_id      TEXT,
        is_secret      INTEGER NOT NULL DEFAULT 0,
        enabled        INTEGER NOT NULL DEFAULT 1,
        position       INTEGER NOT NULL
    );
    CREATE INDEX variables_env ON variables(environment_id);
    CREATE TABLE history (
        id                    TEXT PRIMARY KEY,
        executed_at           INTEGER NOT NULL,
        method                TEXT NOT NULL,
        url                   TEXT NOT NULL,
        status                INTEGER,
        error_kind            TEXT,
        error_title           TEXT,
        duration_ms           REAL NOT NULL,
        response_size         INTEGER,
        model_id              TEXT,
        environment_id        TEXT,
        request_json          TEXT NOT NULL,
        secret_refs           TEXT NOT NULL DEFAULT '{}',
        request_body_stored   INTEGER NOT NULL DEFAULT 0,
        response_body         BLOB,
        response_content_type TEXT
    );
    CREATE INDEX history_time ON history(executed_at);
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    "#,
    // 2: pote de cookies persistente (valores no cofre).
    r#"
    CREATE TABLE cookie_jar (
        id              TEXT PRIMARY KEY,
        environment_id  TEXT REFERENCES environments(id) ON DELETE CASCADE,
        name            TEXT NOT NULL,
        domain          TEXT NOT NULL,
        host_only       INTEGER NOT NULL,
        path            TEXT NOT NULL,
        expires_at      INTEGER,
        secure          INTEGER NOT NULL,
        http_only       INTEGER NOT NULL,
        same_site       TEXT,
        value_secret_id TEXT NOT NULL,
        created_at      INTEGER NOT NULL,
        updated_at      INTEGER NOT NULL
    );
    CREATE INDEX cookie_jar_env ON cookie_jar(environment_id, domain);
    "#,
];

pub fn open(path: &std::path::Path) -> Result<Connection, StorageError> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| StorageError::Database(format!("não foi possível criar '{}': {e}", dir.display())))?;
    }
    let conn = Connection::open(path)?;
    configure(&conn)?;
    Ok(conn)
}

pub fn open_in_memory() -> Result<Connection, StorageError> {
    let conn = Connection::open_in_memory()?;
    configure(&conn)?;
    Ok(conn)
}

fn configure(conn: &Connection) -> Result<(), StorageError> {
    conn.execute_batch("PRAGMA foreign_keys = ON; PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 5000;")?;
    migrate(conn)
}

fn migrate(conn: &Connection) -> Result<(), StorageError> {
    let current: usize = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
    if current > MIGRATIONS.len() {
        return Err(StorageError::Database(format!(
            "o banco está na versão {current}, mais nova que esta versão do app ({}). Atualize o aplicativo.",
            MIGRATIONS.len()
        )));
    }
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(current) {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
        tx.commit()?;
    }
    Ok(())
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_apply_once_and_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/w.db");
        {
            let c = open(&path).unwrap();
            let v: i64 = c.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(v as usize, MIGRATIONS.len());
            c.execute("INSERT INTO meta(key, value) VALUES ('x', '1')", []).unwrap();
        }
        let c = open(&path).unwrap();
        let x: String = c.query_row("SELECT value FROM meta WHERE key = 'x'", [], |r| r.get(0)).unwrap();
        assert_eq!(x, "1");
    }

    #[test]
    fn refuses_newer_database() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w.db");
        drop(open(&path).unwrap());
        Connection::open(&path).unwrap().execute_batch("PRAGMA user_version = 99").unwrap();
        assert!(open(&path).unwrap_err().to_string().contains("mais nova"));
    }
}
