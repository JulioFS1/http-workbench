//! # workbench-storage
//!
//! Persistência do HTTP Workbench em SQLite:
//! - [`collections`]: coleções, pastas e modelos de requisição;
//! - [`environments`]: variáveis globais e ambientes;
//! - [`cookies`]: pote de cookies persistente por ambiente;
//! - [`history`]: histórico de execuções, com retenção configurável;
//! - [`vault`]: cofre de segredos cifrados (chave no armazenamento seguro do SO);
//! - [`seal`]: retirada/devolução das credenciais de uma requisição.
//!
//! Nenhuma credencial é gravada em texto puro: se o cofre não estiver disponível,
//! os valores sensíveis são descartados e a operação informa quais foram.

pub mod collections;
pub mod cookies;
pub mod db;
pub mod environments;
pub mod history;
pub mod seal;
pub mod preferences;
pub mod vault;

use rusqlite::Connection;
use serde::Serialize;
use std::sync::Mutex;
use vault::{KeyProvider, Vault, VaultStatus};

pub use collections::{Collection, CollectionTree, Folder, ModelSummary, NewModel, SavedModel};
pub use cookies::{JarUpdate, StoredCookie};
pub use environments::{Environment, ResolvedVariables, Variable, VariableInput, VariableSet};
pub use preferences::GlobalProxy;
pub use history::{HistoryDetail, HistoryEntry, HistoryRecord, HistorySettings};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("Erro no banco de dados: {0}")]
    Database(String),
    #[error("Não encontrado: {0}.")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("Erro no cofre de segredos: {0}")]
    Vault(String),
    #[error("{0}")]
    VaultUnavailable(String),
}

impl From<rusqlite::Error> for StorageError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Database(e.to_string())
    }
}

/// Erro no formato entregue à interface.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct StorageErrorView {
    pub kind: String,
    pub message: String,
}

impl From<StorageError> for StorageErrorView {
    fn from(e: StorageError) -> Self {
        let kind = match &e {
            StorageError::Database(_) => "database",
            StorageError::NotFound(_) => "not_found",
            StorageError::Invalid(_) => "invalid",
            StorageError::Vault(_) => "vault",
            StorageError::VaultUnavailable(_) => "vault_unavailable",
        };
        Self { kind: kind.into(), message: e.to_string() }
    }
}

/// Resultado de uma gravação que envolve credenciais.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SaveResult {
    pub id: String,
    /// Credenciais que não foram gravadas porque o cofre está indisponível.
    pub dropped_secrets: Vec<String>,
}

/// Acesso ao banco. Seguro para uso entre threads (uma conexão protegida por mutex).
pub struct Store {
    conn: Mutex<Connection>,
    vault: Vault,
}

impl Store {
    pub fn open(path: &std::path::Path, keys: &dyn KeyProvider) -> Result<Self, StorageError> {
        let conn = db::open(path)?;
        let vault = Vault::open(&conn, keys)?;
        Ok(Self { conn: Mutex::new(conn), vault })
    }

    pub fn open_in_memory(keys: &dyn KeyProvider) -> Result<Self, StorageError> {
        let conn = db::open_in_memory()?;
        let vault = Vault::open(&conn, keys)?;
        Ok(Self { conn: Mutex::new(conn), vault })
    }

    pub fn vault_status(&self) -> VaultStatus {
        self.vault.status().clone()
    }

    pub fn vault_description(&self) -> String {
        self.vault.describe()
    }

    pub(crate) fn with<T>(&self, f: impl FnOnce(&Connection, &Vault) -> Result<T, StorageError>) -> Result<T, StorageError> {
        let conn = self.conn.lock().map_err(|_| StorageError::Database("conexão indisponível".into()))?;
        f(&conn, &self.vault)
    }

    /// Executa `f` numa transação (desfeita se `f` falhar).
    pub(crate) fn tx<T>(&self, f: impl FnOnce(&Connection, &Vault) -> Result<T, StorageError>) -> Result<T, StorageError> {
        self.with(|c, v| {
            let tx = c.unchecked_transaction()?;
            let out = f(&tx, v)?;
            tx.commit()?;
            Ok(out)
        })
    }

    /// Lê uma configuração (JSON) da tabela `settings`.
    pub fn setting<T: serde::de::DeserializeOwned>(&self, key: &str) -> Result<Option<T>, StorageError> {
        use rusqlite::OptionalExtension;
        self.with(|c, _| {
            let raw: Option<String> = c.query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| r.get(0)).optional()?;
            Ok(raw.and_then(|s| serde_json::from_str(&s).ok()))
        })
    }

    pub fn set_setting<T: Serialize>(&self, key: &str, value: &T) -> Result<(), StorageError> {
        let json = serde_json::to_string(value).map_err(|e| StorageError::Invalid(e.to_string()))?;
        self.with(|c, _| {
            c.execute("INSERT INTO settings(key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", [key, &json])?;
            Ok(())
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn store() -> Store {
        Store::open_in_memory(&vault::StaticKey([5; 32])).unwrap()
    }

    #[test]
    fn settings_roundtrip() {
        let s = store();
        assert_eq!(s.setting::<String>("x").unwrap(), None);
        s.set_setting("x", &"valor").unwrap();
        s.set_setting("x", &"outro").unwrap();
        assert_eq!(s.setting::<String>("x").unwrap().as_deref(), Some("outro"));
    }

    #[test]
    fn transaction_rolls_back_on_error() {
        let s = store();
        let r: Result<(), _> = s.tx(|c, _| {
            c.execute("INSERT INTO settings(key, value) VALUES ('t', '1')", [])?;
            Err(StorageError::Invalid("falha".into()))
        });
        assert!(r.is_err());
        assert_eq!(s.setting::<i32>("t").unwrap(), None);
    }
}
