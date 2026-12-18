//! Histórico de execuções.
//!
//! Cada registro guarda a requisição **antes** da resolução das variáveis (sem os
//! valores dos ambientes) e sem credenciais em claro (cofre). Por padrão, os corpos
//! da requisição e da resposta não são guardados: isso só acontece quando
//! [`HistorySettings`] pede explicitamente. A retenção (quantidade e idade) é
//! aplicada a cada novo registro.

use crate::seal::{self, refs_from_json, refs_to_json};
use crate::{Store, StorageError, db, vault::Vault};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use workbench_core::{Body, HttpRequest};

const SETTINGS_KEY: &str = "history_settings";

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HistorySettings {
    pub enabled: bool,
    /// Máximo de registros mantidos (0 = sem limite).
    pub max_entries: u32,
    /// Idade máxima em dias (0 = sem limite).
    pub max_age_days: u32,
    /// Guardar o corpo da requisição. Desligado por padrão: corpos podem conter
    /// dados sensíveis que não são detectáveis automaticamente.
    pub store_request_bodies: bool,
    /// Guardar o corpo da resposta (até `max_response_body_bytes`). Desligado por padrão.
    pub store_response_bodies: bool,
    pub max_response_body_bytes: u32,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            max_entries: 500,
            max_age_days: 30,
            store_request_bodies: false,
            store_response_bodies: false,
            max_response_body_bytes: 1024 * 1024,
        }
    }
}

/// Dados de uma execução para registrar.
pub struct HistoryRecord<'a> {
    /// Requisição como estava no construtor (com `{{variáveis}}`, sem resolver).
    pub request: &'a HttpRequest,
    /// URL exibida (já resolvida e mascarada pelo chamador).
    pub display_url: String,
    pub status: Option<u16>,
    pub error_kind: Option<String>,
    pub error_title: Option<String>,
    pub duration_ms: f64,
    pub response_size: Option<u64>,
    pub model_id: Option<String>,
    pub environment_id: Option<String>,
    /// Corpo recebido e seu Content-Type (gravado só se a configuração permitir).
    pub response_body: Option<(&'a [u8], Option<String>)>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryEntry {
    pub id: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub executed_at: i64,
    pub method: String,
    pub url: String,
    pub status: Option<u16>,
    pub error_kind: Option<String>,
    pub error_title: Option<String>,
    pub duration_ms: f64,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub response_size: Option<u64>,
    pub model_id: Option<String>,
    pub environment_id: Option<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct HistoryDetail {
    pub entry: HistoryEntry,
    pub request: HttpRequest,
    /// `false` se o corpo da requisição não foi guardado (configuração).
    pub request_body_stored: bool,
    pub response_body_text: Option<String>,
    pub response_content_type: Option<String>,
    pub unreadable_secrets: Vec<String>,
}

const ENTRY_COLS: &str =
    "id, executed_at, method, url, status, error_kind, error_title, duration_ms, response_size, model_id, environment_id";

fn entry(r: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        id: r.get(0)?,
        executed_at: r.get(1)?,
        method: r.get(2)?,
        url: r.get(3)?,
        status: r.get::<_, Option<i64>>(4)?.map(|s| s as u16),
        error_kind: r.get(5)?,
        error_title: r.get(6)?,
        duration_ms: r.get(7)?,
        response_size: r.get::<_, Option<i64>>(8)?.map(|s| s as u64),
        model_id: r.get(9)?,
        environment_id: r.get(10)?,
    })
}

fn delete_where(c: &Connection, where_sql: &str, p: impl rusqlite::Params) -> Result<usize, StorageError> {
    let mut ids = Vec::new();
    {
        let mut stmt = c.prepare(&format!("SELECT secret_refs FROM history WHERE {where_sql}"))?;
        let rows = stmt.query_map(p, |r| r.get::<_, String>(0))?;
        for r in rows {
            ids.extend(refs_from_json(&r?).into_values());
        }
    }
    Vault::delete(c, ids)?;
    Ok(0)
}

impl Store {
    pub fn history_settings(&self) -> Result<HistorySettings, StorageError> {
        Ok(self.setting::<HistorySettings>(SETTINGS_KEY)?.unwrap_or_default())
    }

    pub fn set_history_settings(&self, s: &HistorySettings) -> Result<(), StorageError> {
        self.set_setting(SETTINGS_KEY, s)?;
        self.prune_history(s)
    }

    /// Registra uma execução. Retorna `None` se o histórico estiver desativado.
    pub fn add_history(&self, rec: &HistoryRecord<'_>) -> Result<Option<String>, StorageError> {
        let settings = self.history_settings()?;
        if !settings.enabled {
            return Ok(None);
        }
        let mut request = rec.request.clone();
        let body_stored = settings.store_request_bodies || matches!(request.body, Body::None);
        if !body_stored {
            request.body = Body::None;
        }
        let (resp_body, resp_ct) = match &rec.response_body {
            Some((b, ct)) if settings.store_response_bodies && b.len() as u64 <= settings.max_response_body_bytes as u64 => {
                (Some(b.to_vec()), ct.clone())
            }
            _ => (None, None),
        };
        let id = self.tx(|c, v| {
            let s = seal::seal(c, v, &request)?;
            let id = db::new_id();
            c.execute(
                "INSERT INTO history(id, executed_at, method, url, status, error_kind, error_title, duration_ms, response_size,
                                     model_id, environment_id, request_json, secret_refs, request_body_stored, response_body, response_content_type)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
                params![
                    id,
                    db::now_ms(),
                    s.method,
                    rec.display_url,
                    rec.status.map(i64::from),
                    rec.error_kind,
                    rec.error_title,
                    rec.duration_ms,
                    rec.response_size.map(|v| v as i64),
                    rec.model_id,
                    rec.environment_id,
                    s.json,
                    refs_to_json(&s.refs),
                    body_stored,
                    resp_body,
                    resp_ct,
                ],
            )?;
            Ok(id)
        })?;
        self.prune_history(&settings)?;
        Ok(Some(id))
    }

    fn prune_history(&self, s: &HistorySettings) -> Result<(), StorageError> {
        self.tx(|c, _| {
            if s.max_age_days > 0 {
                let cutoff = db::now_ms() - i64::from(s.max_age_days) * 86_400_000;
                delete_where(c, "executed_at < ?1", [cutoff])?;
                c.execute("DELETE FROM history WHERE executed_at < ?1", [cutoff])?;
            }
            if s.max_entries > 0 {
                let sql = "id IN (SELECT id FROM history ORDER BY executed_at DESC, rowid DESC LIMIT -1 OFFSET ?1)";
                delete_where(c, sql, [s.max_entries])?;
                c.execute(&format!("DELETE FROM history WHERE {sql}"), [s.max_entries])?;
            }
            Ok(())
        })
    }

    /// Registros mais recentes primeiro. `query` filtra por URL, método ou status.
    pub fn list_history(&self, query: &str, limit: u32, offset: u32) -> Result<Vec<HistoryEntry>, StorageError> {
        let q = format!("%{}%", query.trim().to_lowercase().replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
        self.with(|c, _| {
            let mut stmt = c.prepare(&format!(
                "SELECT {ENTRY_COLS} FROM history
                 WHERE lower(url) LIKE ?1 ESCAPE '\\' OR lower(method) LIKE ?1 ESCAPE '\\' OR CAST(status AS TEXT) LIKE ?1 ESCAPE '\\'
                 ORDER BY executed_at DESC, rowid DESC LIMIT ?2 OFFSET ?3"
            ))?;
            Ok(stmt.query_map(params![q, limit, offset], entry)?.collect::<Result<Vec<_>, _>>()?)
        })
    }

    pub fn get_history(&self, id: &str) -> Result<HistoryDetail, StorageError> {
        self.with(|c, v| {
            let row = c
                .query_row(
                    &format!("SELECT {ENTRY_COLS}, request_json, secret_refs, request_body_stored, response_body, response_content_type FROM history WHERE id = ?1"),
                    [id],
                    |r| Ok((entry(r)?, r.get::<_, String>(11)?, r.get::<_, String>(12)?, r.get::<_, bool>(13)?, r.get::<_, Option<Vec<u8>>>(14)?, r.get::<_, Option<String>>(15)?)),
                )
                .optional()?
                .ok_or_else(|| StorageError::NotFound("registro do histórico".into()))?;
            let (entry, json, refs, request_body_stored, body, ct) = row;
            let (request, unreadable_secrets) = seal::unseal(c, v, &json, &refs_from_json(&refs))?;
            Ok(HistoryDetail {
                entry,
                request,
                request_body_stored,
                response_body_text: body.map(|b| String::from_utf8_lossy(&b).into_owned()),
                response_content_type: ct,
                unreadable_secrets,
            })
        })
    }

    pub fn delete_history(&self, id: &str) -> Result<(), StorageError> {
        self.tx(|c, _| {
            delete_where(c, "id = ?1", [id])?;
            c.execute("DELETE FROM history WHERE id = ?1", [id])?;
            Ok(())
        })
    }

    pub fn clear_history(&self) -> Result<(), StorageError> {
        self.tx(|c, _| {
            delete_where(c, "1 = 1", [])?;
            c.execute("DELETE FROM history", [])?;
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::tests::store;
    use crate::*;
    use workbench_core::{Auth, Body, HttpRequest, Method, Secret};

    fn req() -> HttpRequest {
        let mut r = HttpRequest::new(Method::Post, "{{base}}/login");
        r.auth = Auth::Bearer { token: Secret::new("tok-real"), prefix: None };
        r.body = Body::Json { content: r#"{"senha":"123"}"#.into() };
        r
    }

    fn rec(r: &HttpRequest) -> HistoryRecord<'_> {
        HistoryRecord {
            request: r,
            display_url: "https://h/login".into(),
            status: Some(200),
            error_kind: None,
            error_title: None,
            duration_ms: 12.5,
            response_size: Some(10),
            model_id: Some("m1".into()),
            environment_id: None,
            response_body: Some((b"{\"ok\":1}", Some("application/json".into()))),
        }
    }

    #[test]
    fn bodies_are_not_stored_by_default() {
        let s = store();
        let r = req();
        let id = s.add_history(&rec(&r)).unwrap().unwrap();
        let d = s.get_history(&id).unwrap();
        assert_eq!(d.request.url, "{{base}}/login", "guardada sem resolver variáveis");
        assert!(matches!(&d.request.auth, Auth::Bearer { token, .. } if token.expose() == "tok-real"));
        assert_eq!(d.request.body, Body::None);
        assert!(!d.request_body_stored);
        assert_eq!(d.response_body_text, None);
        let raw: String = s.with(|c, _| Ok(c.query_row("SELECT request_json FROM history", [], |r| r.get(0))?)).unwrap();
        assert!(!raw.contains("tok-real") && !raw.contains("senha"));
        assert_eq!(d.entry.status, Some(200));
        assert_eq!(d.entry.model_id.as_deref(), Some("m1"));
    }

    #[test]
    fn bodies_when_enabled() {
        let s = store();
        s.set_history_settings(&HistorySettings { store_request_bodies: true, store_response_bodies: true, ..Default::default() }).unwrap();
        let r = req();
        let id = s.add_history(&rec(&r)).unwrap().unwrap();
        let d = s.get_history(&id).unwrap();
        assert_eq!(d.request.body, r.body);
        assert_eq!(d.response_body_text.as_deref(), Some("{\"ok\":1}"));
    }

    #[test]
    fn retention_list_and_clear() {
        let s = store();
        s.set_history_settings(&HistorySettings { max_entries: 3, ..Default::default() }).unwrap();
        let r = req();
        for i in 0..5u16 {
            let mut x = rec(&r);
            x.status = Some(200 + i);
            s.add_history(&x).unwrap();
        }
        let list = s.list_history("", 50, 0).unwrap();
        assert_eq!(list.iter().map(|e| e.status.unwrap()).collect::<Vec<_>>(), vec![204, 203, 202]);
        let secrets = |s: &Store| s.with(|c, _| Ok(c.query_row("SELECT COUNT(*) FROM secrets", [], |r| r.get::<_, i64>(0))?)).unwrap();
        assert_eq!(secrets(&s), 3, "segredos dos registros podados apagados");
        assert_eq!(s.list_history("203", 50, 0).unwrap().len(), 1);
        assert_eq!(s.list_history("post", 50, 0).unwrap().len(), 3);
        s.delete_history(&list[0].id).unwrap();
        assert_eq!(s.list_history("", 50, 0).unwrap().len(), 2);
        s.clear_history().unwrap();
        assert!(s.list_history("", 50, 0).unwrap().is_empty());
        assert_eq!(secrets(&s), 0);
    }

    #[test]
    fn disabled_history_records_nothing() {
        let s = store();
        s.set_history_settings(&HistorySettings { enabled: false, ..Default::default() }).unwrap();
        assert_eq!(s.add_history(&rec(&req())).unwrap(), None);
        assert!(s.list_history("", 10, 0).unwrap().is_empty());
    }
}
