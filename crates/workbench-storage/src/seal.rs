//! Gravação de requisições sem credenciais em texto puro.
//!
//! [`seal`] tira cada valor sensível ([`workbench_core::sensitive`]) da requisição,
//! grava-o no cofre e devolve o JSON da requisição sem eles, mais o mapa
//! `caminho → id do segredo`. [`unseal`] faz o caminho inverso.
//!
//! Valores que são só referências a variáveis (`{{token}}`, `Bearer {{token}}`) não
//! contêm credencial e ficam no JSON. Se o cofre estiver indisponível, os demais
//! valores sensíveis são descartados (nunca gravados em claro) e listados em
//! [`Sealed::dropped`] para que a interface avise.

use crate::{StorageError, vault::Vault};
use rusqlite::Connection;
use std::collections::BTreeMap;
use workbench_core::HttpRequest;
use workbench_core::sensitive::{is_template_only, restore_url_password, sensitive_fields, take_url_password};

/// Caminho usado para a senha embutida na URL.
pub const URL_PASSWORD: &str = "url.password";

pub struct Sealed {
    pub json: String,
    /// Método e URL para listagens, já sem credenciais.
    pub method: String,
    pub display_url: String,
    pub refs: BTreeMap<String, String>,
    /// Caminhos cujos valores não puderam ir para o cofre e foram removidos.
    pub dropped: Vec<String>,
}

pub fn seal(conn: &Connection, vault: &Vault, req: &HttpRequest) -> Result<Sealed, StorageError> {
    let mut copy = req.clone();
    let mut refs = BTreeMap::new();
    let mut dropped = Vec::new();
    let mut store = |path: String, value: String, refs: &mut BTreeMap<String, String>| -> Result<(), StorageError> {
        if vault.is_available() {
            refs.insert(path, vault.put(conn, &value)?);
        } else {
            dropped.push(path);
        }
        Ok(())
    };
    if let Some(pw) = take_url_password(&mut copy.url) {
        if is_template_only(&pw) {
            restore_url_password(&mut copy.url, &pw);
        } else {
            store(URL_PASSWORD.into(), pw, &mut refs)?;
        }
    }
    for f in sensitive_fields(&mut copy) {
        if f.value.is_empty() || is_template_only(f.value) {
            continue;
        }
        let value = std::mem::take(f.value);
        store(f.path, value, &mut refs)?;
    }
    let json = serde_json::to_string(&copy).map_err(|e| StorageError::Invalid(format!("requisição não serializável: {e}")))?;
    let display_url = workbench_core::request::url::join_url(&copy.url, &copy.query);
    Ok(Sealed { json, method: copy.method.to_string(), display_url, refs, dropped })
}

/// Reconstrói a requisição. Segredos que não puderem ser lidos ficam vazios e são
/// listados no segundo item.
pub fn unseal(
    conn: &Connection,
    vault: &Vault,
    json: &str,
    refs: &BTreeMap<String, String>,
) -> Result<(HttpRequest, Vec<String>), StorageError> {
    let mut req: HttpRequest = serde_json::from_str(json).map_err(|e| StorageError::Invalid(format!("modelo corrompido: {e}")))?;
    let mut unreadable = Vec::new();
    let mut read = |path: &str| -> Option<String> {
        let id = refs.get(path)?;
        match vault.get(conn, id) {
            Ok(v) => Some(v),
            Err(_) => {
                unreadable.push(path.to_string());
                None
            }
        }
    };
    if let Some(pw) = read(URL_PASSWORD) {
        restore_url_password(&mut req.url, &pw);
    }
    for f in sensitive_fields(&mut req) {
        if let Some(v) = read(&f.path) {
            *f.value = v;
        }
    }
    Ok((req, unreadable))
}

pub fn refs_to_json(refs: &BTreeMap<String, String>) -> String {
    serde_json::to_string(refs).unwrap_or_else(|_| "{}".into())
}

pub fn refs_from_json(s: &str) -> BTreeMap<String, String> {
    serde_json::from_str(s).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vault::{NoKeyStore, StaticKey};
    use workbench_core::{Auth, Header, Method, RequestCookie, Secret};

    fn req() -> HttpRequest {
        let mut r = HttpRequest::new(Method::Get, "https://u:senhaUrl@h/x?api_key=K123&page=1");
        r.headers.push(Header::new("Authorization", "Bearer tokenSecreto"));
        r.headers.push(Header::new("X-Api-Key", "{{chave}}"));
        r.auth = Auth::Basic { username: "u".into(), password: Secret::new("senhaBasic") };
        r.cookies.push(RequestCookie::new("sid", "cookieSecreto"));
        r
    }

    #[test]
    fn nothing_sensitive_reaches_json_and_roundtrip_restores() {
        let c = crate::db::open_in_memory().unwrap();
        let v = Vault::open(&c, &StaticKey([3; 32])).unwrap();
        let s = seal(&c, &v, &req()).unwrap();
        for secret in ["senhaUrl", "K123", "tokenSecreto", "senhaBasic", "cookieSecreto"] {
            assert!(!s.json.contains(secret), "{secret} vazou: {}", s.json);
        }
        assert!(s.json.contains("{{chave}}"), "referência a variável fica");
        assert!(s.json.contains("https://u@h/x"));
        assert_eq!(s.refs.len(), 5);
        assert!(s.dropped.is_empty());
        let (back, unreadable) = unseal(&c, &v, &s.json, &s.refs).unwrap();
        assert!(unreadable.is_empty());
        assert_eq!(back, req());
    }

    #[test]
    fn unavailable_vault_drops_instead_of_storing_plain() {
        let c = crate::db::open_in_memory().unwrap();
        let v = Vault::open(&c, &NoKeyStore("indisponível".into())).unwrap();
        let s = seal(&c, &v, &req()).unwrap();
        assert!(!s.json.contains("tokenSecreto") && !s.json.contains("senhaUrl"));
        assert_eq!(s.dropped.len(), 5);
        assert!(s.refs.is_empty());
        let n: i64 = c.query_row("SELECT COUNT(*) FROM secrets", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0);
    }
}
