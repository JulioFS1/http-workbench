//! Pote de cookies persistente, separado por ambiente (`None` = sem ambiente).
//!
//! As regras de aceite e envio ficam em [`workbench_core::cookie_jar`]; aqui só se
//! grava e lê. O valor de cada cookie fica no cofre (nunca em texto puro): sem cofre
//! disponível, nada é guardado e a resposta informa quais cookies ficaram de fora.
//! Cookies de sessão (sem `Expires`/`Max-Age`) são descartados ao abrir o app
//! ([`Store::jar_clear_session`]).

use crate::{Store, StorageError, db, vault::Vault};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use workbench_core::ResponseCookie;
use workbench_core::cookie_jar::{self, JarCookie, JarDecision};

const ENABLED_KEY: &str = "cookie_jar_enabled";

/// Cookie como aparece na listagem: sem o valor (lido sob demanda do cofre).
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoredCookie {
    pub id: String,
    pub name: String,
    pub domain: String,
    pub host_only: bool,
    pub path: String,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub expires_at: Option<i64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<String>,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub updated_at: i64,
}

/// Resultado de guardar os `Set-Cookie` de uma resposta.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct JarUpdate {
    /// Nomes guardados ou atualizados.
    pub stored: Vec<String>,
    /// Nomes removidos (expirados ou `Max-Age<=0`).
    pub deleted: Vec<String>,
    /// Motivos de recusa, um por cookie.
    pub rejected: Vec<String>,
}

impl JarUpdate {
    pub fn is_empty(&self) -> bool {
        self.stored.is_empty() && self.deleted.is_empty() && self.rejected.is_empty()
    }
}

struct Row {
    id: String,
    secret: String,
    meta: StoredCookie,
}

const COLUMNS: &str = "id, value_secret_id, name, domain, host_only, path, expires_at, secure, http_only, same_site, updated_at";

fn read_row(r: &rusqlite::Row) -> rusqlite::Result<Row> {
    let id: String = r.get(0)?;
    Ok(Row {
        id: id.clone(),
        secret: r.get(1)?,
        meta: StoredCookie {
            id,
            name: r.get(2)?,
            domain: r.get(3)?,
            host_only: r.get(4)?,
            path: r.get(5)?,
            expires_at: r.get(6)?,
            secure: r.get(7)?,
            http_only: r.get(8)?,
            same_site: r.get(9)?,
            updated_at: r.get(10)?,
        },
    })
}

fn rows(c: &Connection, env: Option<&str>) -> Result<Vec<Row>, StorageError> {
    let mut stmt = c.prepare_cached(&format!(
        "SELECT {COLUMNS} FROM cookie_jar WHERE environment_id IS ?1 ORDER BY domain, path, name"
    ))?;
    let out = stmt.query_map([env], read_row)?.collect::<Result<Vec<_>, _>>()?;
    Ok(out)
}

/// Ids dos segredos dos cookies de um escopo (para limpar o cofre junto).
pub(crate) fn secret_ids(c: &Connection, env: Option<&str>) -> Result<Vec<String>, StorageError> {
    Ok(rows(c, env)?.into_iter().map(|r| r.secret).collect())
}

fn delete_rows(c: &Connection, victims: Vec<Row>) -> Result<(), StorageError> {
    let mut stmt = c.prepare_cached("DELETE FROM cookie_jar WHERE id = ?1")?;
    let mut secrets = Vec::with_capacity(victims.len());
    for r in victims {
        stmt.execute([&r.id])?;
        secrets.push(r.secret);
    }
    Vault::delete(c, secrets)
}

/// Remove os expirados do escopo e devolve os restantes.
fn live_rows(c: &Connection, env: Option<&str>, now_ms: i64) -> Result<Vec<Row>, StorageError> {
    let (expired, live): (Vec<Row>, Vec<Row>) = rows(c, env)?.into_iter().partition(|r| r.meta.expires_at.is_some_and(|e| e <= now_ms));
    delete_rows(c, expired)?;
    Ok(live)
}

fn find(c: &Connection, env: Option<&str>, name: &str, domain: &str, path: &str) -> Result<Option<Row>, StorageError> {
    Ok(c
        .query_row(
            &format!("SELECT {COLUMNS} FROM cookie_jar WHERE environment_id IS ?1 AND name = ?2 AND domain = ?3 AND path = ?4"),
            params![env, name, domain, path],
            read_row,
        )
        .optional()?)
}

impl Store {
    /// O pote está ligado? (desligado por padrão).
    pub fn cookie_jar_enabled(&self) -> Result<bool, StorageError> {
        Ok(self.setting::<bool>(ENABLED_KEY)?.unwrap_or(false))
    }

    pub fn set_cookie_jar_enabled(&self, enabled: bool) -> Result<(), StorageError> {
        self.set_setting(ENABLED_KEY, &enabled)
    }

    /// Guarda os `Set-Cookie` recebidos de `url`, aplicando as regras da RFC 6265.
    pub fn jar_store(&self, env: Option<&str>, url: &url::Url, cookies: &[ResponseCookie], now_ms: i64) -> Result<JarUpdate, StorageError> {
        self.tx(|c, vault| {
            let mut out = JarUpdate::default();
            for rc in cookies {
                match cookie_jar::accept(rc, url, now_ms) {
                    JarDecision::Reject(why) => out.rejected.push(why),
                    JarDecision::Delete { name, domain, path } => {
                        if let Some(old) = find(c, env, &name, &domain, &path)? {
                            delete_rows(c, vec![old])?;
                            out.deleted.push(name);
                        }
                    }
                    JarDecision::Store(jc) => {
                        if !vault.is_available() {
                            out.rejected.push(format!("{}: não guardado, o cofre de segredos está indisponível.", jc.name));
                            continue;
                        }
                        let secret = vault.put(c, &jc.value)?;
                        let now = db::now_ms();
                        match find(c, env, &jc.name, &jc.domain, &jc.path)? {
                            Some(old) => {
                                c.execute(
                                    "UPDATE cookie_jar SET host_only = ?2, expires_at = ?3, secure = ?4, http_only = ?5, same_site = ?6,
                                     value_secret_id = ?7, updated_at = ?8 WHERE id = ?1",
                                    params![old.id, jc.host_only, jc.expires_at, jc.secure, jc.http_only, jc.same_site, secret, now],
                                )?;
                                Vault::delete(c, [old.secret])?;
                            }
                            None => {
                                c.execute(
                                    "INSERT INTO cookie_jar(id, environment_id, name, domain, host_only, path, expires_at, secure,
                                     http_only, same_site, value_secret_id, created_at, updated_at)
                                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?12)",
                                    params![
                                        db::new_id(),
                                        env,
                                        jc.name,
                                        jc.domain,
                                        jc.host_only,
                                        jc.path,
                                        jc.expires_at,
                                        jc.secure,
                                        jc.http_only,
                                        jc.same_site,
                                        secret,
                                        now
                                    ],
                                )?;
                            }
                        }
                        out.stored.push(jc.name);
                    }
                }
            }
            Ok(out)
        })
    }

    /// Cookies do escopo que acompanham uma requisição para `url`, já com os valores.
    pub fn jar_cookies_for(&self, env: Option<&str>, url: &url::Url, now_ms: i64) -> Result<Vec<JarCookie>, StorageError> {
        self.tx(|c, vault| {
            let mut all = Vec::new();
            for r in live_rows(c, env, now_ms)? {
                let m = r.meta;
                let candidate = JarCookie {
                    name: m.name,
                    value: String::new(),
                    domain: m.domain,
                    host_only: m.host_only,
                    path: m.path,
                    expires_at: m.expires_at,
                    secure: m.secure,
                    http_only: m.http_only,
                    same_site: m.same_site,
                };
                if cookie_jar::matches(&candidate, url, now_ms) {
                    all.push((r.secret, candidate));
                }
            }
            let mut out = Vec::with_capacity(all.len());
            for (secret, mut jc) in all {
                jc.value = vault.get(c, &secret)?;
                out.push(jc);
            }
            out.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
            Ok(out)
        })
    }

    /// Lista o escopo, sem valores (expirados são removidos antes).
    pub fn jar_list(&self, env: Option<&str>) -> Result<Vec<StoredCookie>, StorageError> {
        self.tx(|c, _| Ok(live_rows(c, env, db::now_ms())?.into_iter().map(|r| r.meta).collect()))
    }

    /// Valor de um cookie (para exibir quando o usuário pede).
    pub fn jar_value(&self, id: &str) -> Result<String, StorageError> {
        self.with(|c, vault| {
            let secret: String = c
                .query_row("SELECT value_secret_id FROM cookie_jar WHERE id = ?1", [id], |r| r.get(0))
                .optional()?
                .ok_or_else(|| StorageError::NotFound("cookie".into()))?;
            vault.get(c, &secret)
        })
    }

    /// Troca o valor de um cookie guardado.
    pub fn jar_set_value(&self, id: &str, value: &str) -> Result<(), StorageError> {
        self.tx(|c, vault| {
            let old: String = c
                .query_row("SELECT value_secret_id FROM cookie_jar WHERE id = ?1", [id], |r| r.get(0))
                .optional()?
                .ok_or_else(|| StorageError::NotFound("cookie".into()))?;
            let secret = vault.put(c, value)?;
            c.execute("UPDATE cookie_jar SET value_secret_id = ?2, updated_at = ?3 WHERE id = ?1", params![id, secret, db::now_ms()])?;
            Vault::delete(c, [old])
        })
    }

    pub fn jar_delete(&self, id: &str) -> Result<(), StorageError> {
        self.tx(|c, _| {
            let row = c
                .query_row(&format!("SELECT {COLUMNS} FROM cookie_jar WHERE id = ?1"), [id], read_row)
                .optional()?
                .ok_or_else(|| StorageError::NotFound("cookie".into()))?;
            delete_rows(c, vec![row])
        })
    }

    /// Esvazia o pote de um escopo; devolve quantos cookies foram removidos.
    pub fn jar_clear(&self, env: Option<&str>) -> Result<usize, StorageError> {
        self.tx(|c, _| {
            let all = rows(c, env)?;
            let n = all.len();
            delete_rows(c, all)?;
            Ok(n)
        })
    }

    /// Remove os cookies de sessão de todos os escopos (chamado ao abrir o app).
    pub fn jar_clear_session(&self) -> Result<usize, StorageError> {
        self.tx(|c, _| {
            let mut stmt = c.prepare(&format!("SELECT {COLUMNS} FROM cookie_jar WHERE expires_at IS NULL"))?;
            let all = stmt.query_map([], read_row)?.collect::<Result<Vec<_>, _>>()?;
            let n = all.len();
            delete_rows(c, all)?;
            Ok(n)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::tests::store;
    use crate::vault;
    use workbench_core::ResponseCookie;

    fn rc(name: &str, value: &str, path: Option<&str>, max_age: Option<i64>) -> ResponseCookie {
        ResponseCookie {
            name: name.into(),
            value: value.into(),
            domain: None,
            path: path.map(Into::into),
            expires: None,
            expires_at_ms: None,
            max_age_secs: max_age,
            secure: false,
            http_only: true,
            same_site: None,
            raw: String::new(),
            parse_error: None,
        }
    }
    fn u(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }
    fn secrets(s: &crate::Store) -> i64 {
        s.with(|c, _| Ok(c.query_row("SELECT COUNT(*) FROM secrets", [], |r| r.get(0))?)).unwrap()
    }

    #[test]
    fn store_send_update_and_delete() {
        let s = store();
        let t = crate::db::now_ms();
        let url = u("https://api.loja.com/v1/login");
        let up = s.jar_store(None, &url, &[rc("sid", "abc", Some("/"), Some(3600)), rc("tmp", "1", None, None)], t).unwrap();
        assert_eq!(up.stored, vec!["sid", "tmp"]);
        assert_eq!(secrets(&s), 2);

        // O valor não aparece em nenhuma coluna da tabela.
        let plain: i64 = s
            .with(|c, _| Ok(c.query_row("SELECT COUNT(*) FROM cookie_jar WHERE name || domain || path LIKE '%abc%'", [], |r| r.get(0))?))
            .unwrap();
        assert_eq!(plain, 0);

        let sent = s.jar_cookies_for(None, &u("https://api.loja.com/v1/pedidos"), t + 1).unwrap();
        assert_eq!(sent.iter().map(|c| (c.name.as_str(), c.value.as_str())).collect::<Vec<_>>(), vec![("tmp", "1"), ("sid", "abc")]);
        assert_eq!(s.jar_cookies_for(None, &u("https://api.loja.com/outro"), t + 1).unwrap().len(), 1, "tmp é de /v1");
        assert!(s.jar_cookies_for(None, &u("https://outra.com/"), t + 1).unwrap().is_empty());

        // Atualizar substitui o segredo antigo.
        s.jar_store(None, &url, &[rc("sid", "novo", Some("/"), Some(3600))], t + 2).unwrap();
        assert_eq!(secrets(&s), 2);
        let id = s.jar_list(None).unwrap().into_iter().find(|c| c.name == "sid").unwrap().id;
        assert_eq!(s.jar_value(&id).unwrap(), "novo");
        s.jar_set_value(&id, "editado").unwrap();
        assert_eq!(s.jar_value(&id).unwrap(), "editado");
        assert_eq!(secrets(&s), 2);

        // Max-Age=0 remove.
        let up = s.jar_store(None, &url, &[rc("sid", "", Some("/"), Some(0))], t + 3).unwrap();
        assert_eq!(up.deleted, vec!["sid"]);
        assert_eq!(secrets(&s), 1);

        // Sessão some ao abrir o app; limpar esvazia.
        assert_eq!(s.jar_clear_session().unwrap(), 1);
        assert_eq!(secrets(&s), 0);
    }

    #[test]
    fn expiry_scopes_and_environment_deletion() {
        let s = store();
        let env = s.create_environment("Teste").unwrap().id;
        let url = u("http://h.test/");
        s.jar_store(Some(&env), &url, &[rc("a", "1", None, Some(10))], 0).unwrap();
        s.jar_store(None, &url, &[rc("b", "2", None, Some(10))], 0).unwrap();
        assert_eq!(s.jar_cookies_for(Some(&env), &url, 1).unwrap()[0].name, "a");
        assert_eq!(s.jar_cookies_for(None, &url, 1).unwrap()[0].name, "b");
        // Expirado: some no envio e é removido do banco.
        assert!(s.jar_cookies_for(None, &url, 20_000).unwrap().is_empty());
        assert_eq!(secrets(&s), 1);
        s.delete_environment(&env).unwrap();
        assert_eq!(secrets(&s), 0, "excluir o ambiente leva os cookies e os segredos");
    }

    #[test]
    fn rejected_and_vault_unavailable() {
        let s = store();
        let mut bad = rc("x", "1", None, Some(60));
        bad.domain = Some("outra.com".into());
        let up = s.jar_store(None, &u("https://h.test/"), &[bad], 0).unwrap();
        assert_eq!(up.rejected.len(), 1);

        let locked = crate::Store::open_in_memory(&vault::NoKeyStore("sem chaveiro".into())).unwrap();
        let up = locked.jar_store(None, &u("https://h.test/"), &[rc("sid", "1", None, Some(60))], 0).unwrap();
        assert!(up.stored.is_empty() && up.rejected[0].contains("cofre"));
        assert!(locked.jar_list(None).unwrap().is_empty());
        assert!(!locked.cookie_jar_enabled().unwrap());
        locked.set_cookie_jar_enabled(true).unwrap();
        assert!(locked.cookie_jar_enabled().unwrap());
    }
}
