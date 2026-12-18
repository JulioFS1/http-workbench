//! Cofre de segredos.
//!
//! Cada segredo é cifrado com XChaCha20-Poly1305 (nonce aleatório de 24 bytes, o
//! id do segredo como dado associado) e gravado na tabela `secrets`. A chave mestra
//! (256 bits) não fica no banco: é guardada pelo [`KeyProvider`], que no app é o
//! armazenamento seguro do sistema operacional ([`OsKeyring`]: Gerenciador de
//! Credenciais do Windows, Keychain do macOS, Secret Service no Linux).
//!
//! Um "canário" cifrado em `meta` detecta chave trocada ou perdida: nesse caso o
//! cofre fica indisponível e nada é gravado em texto puro.

use crate::StorageError;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

const CANARY: &[u8] = b"http-workbench-vault-v1";
const KEY_SERVICE: &str = "dev.httpworkbench.app";

/// Onde a chave mestra é guardada.
pub trait KeyProvider: Send + Sync {
    /// Lê a chave da instalação `install_id`; `Ok(None)` se ainda não existe.
    fn load(&self, install_id: &str) -> Result<Option<[u8; 32]>, String>;
    fn store(&self, install_id: &str, key: &[u8; 32]) -> Result<(), String>;
}

/// Armazenamento seguro do sistema operacional (crate `keyring`).
pub struct OsKeyring;

fn keyring_error(e: keyring::Error) -> String {
    match e {
        keyring::Error::NoDefaultStore => {
            "o armazenamento seguro do sistema não está acessível (no Linux, é preciso um serviço Secret Service ativo, como o GNOME Keyring ou o KWallet)".into()
        }
        e => e.to_string(),
    }
}

fn os_entry(install_id: &str) -> Result<keyring::Entry, String> {
    keyring::Entry::new(KEY_SERVICE, &format!("vault-{install_id}")).map_err(keyring_error)
}

impl KeyProvider for OsKeyring {
    fn load(&self, install_id: &str) -> Result<Option<[u8; 32]>, String> {
        match os_entry(install_id)?.get_secret() {
            Ok(bytes) => <[u8; 32]>::try_from(bytes.as_slice()).map(Some).map_err(|_| "chave com tamanho inválido".to_string()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(keyring_error(e)),
        }
    }

    fn store(&self, install_id: &str, key: &[u8; 32]) -> Result<(), String> {
        os_entry(install_id)?.set_secret(key).map_err(keyring_error)
    }
}

/// Chave fixa em memória (testes).
pub struct StaticKey(pub [u8; 32]);

impl KeyProvider for StaticKey {
    fn load(&self, _: &str) -> Result<Option<[u8; 32]>, String> {
        Ok(Some(self.0))
    }
    fn store(&self, _: &str, _: &[u8; 32]) -> Result<(), String> {
        Ok(())
    }
}

/// Nenhum armazenamento seguro disponível (testes e plataformas sem suporte).
pub struct NoKeyStore(pub String);

impl KeyProvider for NoKeyStore {
    fn load(&self, _: &str) -> Result<Option<[u8; 32]>, String> {
        Err(self.0.clone())
    }
    fn store(&self, _: &str, _: &[u8; 32]) -> Result<(), String> {
        Err(self.0.clone())
    }
}

/// Situação do cofre, para exibir na interface.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum VaultStatus {
    Available,
    /// O armazenamento seguro do sistema não respondeu.
    Unavailable { reason: String },
    /// Existe uma chave, mas ela não abre os segredos já gravados.
    KeyMismatch,
}

pub struct Vault {
    cipher: Option<XChaCha20Poly1305>,
    status: VaultStatus,
}

fn random<const N: usize>() -> Result<[u8; N], StorageError> {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).map_err(|e| StorageError::Vault(format!("gerador aleatório indisponível: {e}")))?;
    Ok(b)
}

impl Vault {
    /// Abre o cofre do banco `conn`, criando a chave na primeira vez.
    pub fn open(conn: &Connection, keys: &dyn KeyProvider) -> Result<Self, StorageError> {
        let install_id = match conn.query_row("SELECT value FROM meta WHERE key = 'install_id'", [], |r| r.get::<_, String>(0)).optional()? {
            Some(id) => id,
            None => {
                let id = crate::db::new_id();
                conn.execute("INSERT INTO meta(key, value) VALUES ('install_id', ?1)", [&id])?;
                id
            }
        };
        let canary: Option<String> = conn.query_row("SELECT value FROM meta WHERE key = 'vault_canary'", [], |r| r.get(0)).optional()?;
        let key = match keys.load(&install_id) {
            Ok(Some(k)) => k,
            Ok(None) if canary.is_none() => {
                let k = random::<32>()?;
                if let Err(e) = keys.store(&install_id, &k) {
                    return Ok(Self::unavailable(e));
                }
                k
            }
            Ok(None) => return Ok(Self { cipher: None, status: VaultStatus::KeyMismatch }),
            Err(e) => return Ok(Self::unavailable(e)),
        };
        let cipher = XChaCha20Poly1305::new((&key).into());
        let vault = Self { cipher: Some(cipher), status: VaultStatus::Available };
        match canary {
            Some(c) => {
                let (nonce, ct) = c.split_once(':').ok_or_else(|| StorageError::Vault("canário corrompido".into()))?;
                let ok = decode_hex(nonce)
                    .zip(decode_hex(ct))
                    .and_then(|(n, ct)| vault.decrypt_raw("canary", &n, &ct).ok())
                    .is_some_and(|p| p == CANARY);
                if !ok {
                    return Ok(Self { cipher: None, status: VaultStatus::KeyMismatch });
                }
            }
            None => {
                let (n, ct) = vault.encrypt_raw("canary", CANARY)?;
                conn.execute("INSERT INTO meta(key, value) VALUES ('vault_canary', ?1)", [format!("{}:{}", hex(&n), hex(&ct))])?;
            }
        }
        Ok(vault)
    }

    fn unavailable(reason: String) -> Self {
        Self { cipher: None, status: VaultStatus::Unavailable { reason } }
    }

    pub fn status(&self) -> &VaultStatus {
        &self.status
    }

    pub fn is_available(&self) -> bool {
        self.cipher.is_some()
    }

    fn cipher(&self) -> Result<&XChaCha20Poly1305, StorageError> {
        self.cipher.as_ref().ok_or_else(|| StorageError::VaultUnavailable(self.describe()))
    }

    /// Texto explicando por que o cofre não está disponível.
    pub fn describe(&self) -> String {
        match &self.status {
            VaultStatus::Available => "Cofre disponível.".into(),
            VaultStatus::Unavailable { reason } => format!(
                "O armazenamento seguro do sistema não está disponível ({reason}). Credenciais não são gravadas em texto puro."
            ),
            VaultStatus::KeyMismatch => "A chave do cofre no sistema não corresponde aos segredos gravados (chave apagada ou trocada). Os segredos existentes não podem ser lidos.".into(),
        }
    }

    fn encrypt_raw(&self, aad: &str, plain: &[u8]) -> Result<([u8; 24], Vec<u8>), StorageError> {
        let nonce = random::<24>()?;
        let ct = self
            .cipher()?
            .encrypt(&XNonce::from(nonce), Payload { msg: plain, aad: aad.as_bytes() })
            .map_err(|_| StorageError::Vault("falha ao cifrar".into()))?;
        Ok((nonce, ct))
    }

    fn decrypt_raw(&self, aad: &str, nonce: &[u8], ct: &[u8]) -> Result<Vec<u8>, StorageError> {
        let nonce: [u8; 24] = nonce.try_into().map_err(|_| StorageError::Vault("nonce inválido".into()))?;
        self.cipher()?
            .decrypt(&XNonce::from(nonce), Payload { msg: ct, aad: aad.as_bytes() })
            .map_err(|_| StorageError::Vault("segredo corrompido ou chave incorreta".into()))
    }

    /// Cifra e grava um segredo; retorna o id.
    pub fn put(&self, conn: &Connection, value: &str) -> Result<String, StorageError> {
        let id = crate::db::new_id();
        let (nonce, ct) = self.encrypt_raw(&id, value.as_bytes())?;
        conn.execute(
            "INSERT INTO secrets(id, nonce, ciphertext, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, nonce.as_slice(), ct, crate::db::now_ms()],
        )?;
        Ok(id)
    }

    pub fn get(&self, conn: &Connection, id: &str) -> Result<String, StorageError> {
        let (nonce, ct): (Vec<u8>, Vec<u8>) = conn
            .query_row("SELECT nonce, ciphertext FROM secrets WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?
            .ok_or_else(|| StorageError::NotFound("segredo".into()))?;
        let plain = self.decrypt_raw(id, &nonce, &ct)?;
        String::from_utf8(plain).map_err(|_| StorageError::Vault("segredo não é texto".into()))
    }

    pub fn delete(conn: &Connection, ids: impl IntoIterator<Item = String>) -> Result<(), StorageError> {
        let mut stmt = conn.prepare_cached("DELETE FROM secrets WHERE id = ?1")?;
        for id in ids {
            stmt.execute([id])?;
        }
        Ok(())
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(s.get(i..i + 2)?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_ciphertext_is_not_plain() {
        let c = crate::db::open_in_memory().unwrap();
        let v = Vault::open(&c, &StaticKey([7; 32])).unwrap();
        assert_eq!(v.status(), &VaultStatus::Available);
        let id = v.put(&c, "token-super-secreto").unwrap();
        assert_eq!(v.get(&c, &id).unwrap(), "token-super-secreto");
        let raw: Vec<u8> = c.query_row("SELECT ciphertext FROM secrets", [], |r| r.get(0)).unwrap();
        assert!(!raw.windows(5).any(|w| w == b"token"), "nada em claro no banco");
        Vault::delete(&c, [id.clone()]).unwrap();
        assert!(matches!(v.get(&c, &id), Err(StorageError::NotFound(_))));
    }

    #[test]
    fn wrong_key_is_detected() {
        let c = crate::db::open_in_memory().unwrap();
        Vault::open(&c, &StaticKey([1; 32])).unwrap();
        let other = Vault::open(&c, &StaticKey([2; 32])).unwrap();
        assert_eq!(other.status(), &VaultStatus::KeyMismatch);
        assert!(matches!(other.put(&c, "x"), Err(StorageError::VaultUnavailable(_))));
    }

    #[test]
    fn missing_os_store_makes_vault_unavailable() {
        let c = crate::db::open_in_memory().unwrap();
        let v = Vault::open(&c, &NoKeyStore("sem Secret Service".into())).unwrap();
        assert!(!v.is_available());
        assert!(v.describe().contains("sem Secret Service"));
    }

    #[test]
    fn hex_roundtrip() {
        assert_eq!(decode_hex(&hex(&[0, 15, 255])).unwrap(), vec![0, 15, 255]);
        assert!(decode_hex("abc").is_none());
    }
}
