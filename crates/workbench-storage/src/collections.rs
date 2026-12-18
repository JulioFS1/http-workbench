//! Coleções, pastas e modelos de requisição.
//!
//! Um modelo guarda a mesma [`HttpRequest`] usada pelo construtor e pelo importador,
//! sem credenciais em claro (ver [`crate::seal`]). Editar a requisição no
//! construtor nunca altera o modelo: só [`Store::update_model_request`] faz isso.

use crate::seal::{self, refs_from_json, refs_to_json};
use crate::{SaveResult, Store, StorageError, db};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use workbench_core::HttpRequest;

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub name: String,
    pub description: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub created_at: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub updated_at: i64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub id: String,
    pub collection_id: String,
    pub parent_id: Option<String>,
    pub name: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelSummary {
    pub id: String,
    pub collection_id: String,
    pub folder_id: Option<String>,
    pub name: String,
    pub description: String,
    pub method: String,
    /// URL sem credenciais.
    pub url: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub created_at: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub updated_at: i64,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct SavedModel {
    pub summary: ModelSummary,
    pub request: HttpRequest,
    /// Variáveis usadas pela requisição (`{{nome}}`).
    pub variables: Vec<String>,
    /// Credenciais que não puderam ser lidas do cofre (ficaram vazias).
    pub unreadable_secrets: Vec<String>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct CollectionTree {
    pub collection: Collection,
    pub folders: Vec<Folder>,
    pub models: Vec<ModelSummary>,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Deserialize)]
pub struct NewModel {
    pub collection_id: String,
    pub folder_id: Option<String>,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub request: HttpRequest,
}

fn non_empty(name: &str, what: &str) -> Result<String, StorageError> {
    let n = name.trim();
    if n.is_empty() {
        return Err(StorageError::Invalid(format!("Informe um nome para {what}.")));
    }
    Ok(n.to_string())
}

const SUMMARY_COLS: &str = "id, collection_id, folder_id, name, description, method, url, created_at, updated_at";

fn summary(r: &rusqlite::Row<'_>) -> rusqlite::Result<ModelSummary> {
    Ok(ModelSummary {
        id: r.get(0)?,
        collection_id: r.get(1)?,
        folder_id: r.get(2)?,
        name: r.get(3)?,
        description: r.get(4)?,
        method: r.get(5)?,
        url: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

/// Segredos referenciados pelos modelos selecionados por `where_sql`.
fn model_secret_ids(conn: &Connection, where_sql: &str, p: impl rusqlite::Params) -> Result<Vec<String>, StorageError> {
    let mut stmt = conn.prepare(&format!("SELECT secret_refs FROM models WHERE {where_sql}"))?;
    let rows = stmt.query_map(p, |r| r.get::<_, String>(0))?;
    let mut ids = Vec::new();
    for r in rows {
        ids.extend(refs_from_json(&r?).into_values());
    }
    Ok(ids)
}

impl Store {
    // ----- coleções -----

    pub fn create_collection(&self, name: &str, description: &str) -> Result<Collection, StorageError> {
        let name = non_empty(name, "a coleção")?;
        self.with(|c, _| {
            let now = db::now_ms();
            let col = Collection { id: db::new_id(), name, description: description.trim().to_string(), created_at: now, updated_at: now };
            c.execute(
                "INSERT INTO collections(id, name, description, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![col.id, col.name, col.description, now, now],
            )?;
            Ok(col)
        })
    }

    pub fn rename_collection(&self, id: &str, name: &str, description: &str) -> Result<(), StorageError> {
        let name = non_empty(name, "a coleção")?;
        self.with(|c, _| {
            let n = c.execute(
                "UPDATE collections SET name = ?2, description = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, name, description.trim(), db::now_ms()],
            )?;
            if n == 0 { Err(StorageError::NotFound("coleção".into())) } else { Ok(()) }
        })
    }

    /// Exclui a coleção com suas pastas, modelos e os segredos desses modelos.
    pub fn delete_collection(&self, id: &str) -> Result<(), StorageError> {
        self.tx(|c, _| {
            let secrets = model_secret_ids(c, "collection_id = ?1", [id])?;
            let n = c.execute("DELETE FROM collections WHERE id = ?1", [id])?;
            if n == 0 {
                return Err(StorageError::NotFound("coleção".into()));
            }
            crate::vault::Vault::delete(c, secrets)
        })
    }

    /// Todas as coleções, com pastas e modelos, ordenadas por nome.
    pub fn tree(&self) -> Result<Vec<CollectionTree>, StorageError> {
        self.with(|c, _| {
            let mut out = Vec::new();
            let mut stmt = c.prepare("SELECT id, name, description, created_at, updated_at FROM collections ORDER BY name COLLATE NOCASE")?;
            let cols = stmt
                .query_map([], |r| {
                    Ok(Collection { id: r.get(0)?, name: r.get(1)?, description: r.get(2)?, created_at: r.get(3)?, updated_at: r.get(4)? })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            let mut fstmt = c.prepare("SELECT id, collection_id, parent_id, name FROM folders WHERE collection_id = ?1 ORDER BY name COLLATE NOCASE")?;
            let mut mstmt = c.prepare(&format!("SELECT {SUMMARY_COLS} FROM models WHERE collection_id = ?1 ORDER BY name COLLATE NOCASE"))?;
            for col in cols {
                let folders = fstmt
                    .query_map([&col.id], |r| Ok(Folder { id: r.get(0)?, collection_id: r.get(1)?, parent_id: r.get(2)?, name: r.get(3)? }))?
                    .collect::<Result<Vec<_>, _>>()?;
                let models = mstmt.query_map([&col.id], summary)?.collect::<Result<Vec<_>, _>>()?;
                out.push(CollectionTree { collection: col, folders, models });
            }
            Ok(out)
        })
    }

    // ----- pastas -----

    pub fn create_folder(&self, collection_id: &str, parent_id: Option<&str>, name: &str) -> Result<Folder, StorageError> {
        let name = non_empty(name, "a pasta")?;
        self.with(|c, _| {
            if let Some(p) = parent_id {
                let same: Option<String> = c.query_row("SELECT collection_id FROM folders WHERE id = ?1", [p], |r| r.get(0)).optional()?;
                if same.as_deref() != Some(collection_id) {
                    return Err(StorageError::Invalid("A pasta pai não pertence a esta coleção.".into()));
                }
            }
            let now = db::now_ms();
            let f = Folder { id: db::new_id(), collection_id: collection_id.into(), parent_id: parent_id.map(str::to_string), name };
            c.execute(
                "INSERT INTO folders(id, collection_id, parent_id, name, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                params![f.id, f.collection_id, f.parent_id, f.name, now],
            )
            .map_err(|e| match e {
                rusqlite::Error::SqliteFailure(err, _) if err.code == rusqlite::ErrorCode::ConstraintViolation => {
                    StorageError::NotFound("coleção".into())
                }
                e => e.into(),
            })?;
            Ok(f)
        })
    }

    pub fn rename_folder(&self, id: &str, name: &str) -> Result<(), StorageError> {
        let name = non_empty(name, "a pasta")?;
        self.with(|c, _| {
            let n = c.execute("UPDATE folders SET name = ?2, updated_at = ?3 WHERE id = ?1", params![id, name, db::now_ms()])?;
            if n == 0 { Err(StorageError::NotFound("pasta".into())) } else { Ok(()) }
        })
    }

    /// Exclui a pasta, as subpastas e os modelos dentro delas (com seus segredos).
    pub fn delete_folder(&self, id: &str) -> Result<(), StorageError> {
        self.tx(|c, _| {
            let secrets = model_secret_ids(
                c,
                "folder_id IN (WITH RECURSIVE sub(id) AS (SELECT ?1 UNION ALL SELECT f.id FROM folders f JOIN sub ON f.parent_id = sub.id) SELECT id FROM sub)",
                [id],
            )?;
            let n = c.execute("DELETE FROM folders WHERE id = ?1", [id])?;
            if n == 0 {
                return Err(StorageError::NotFound("pasta".into()));
            }
            crate::vault::Vault::delete(c, secrets)
        })
    }

    // ----- modelos -----

    pub fn create_model(&self, m: &NewModel) -> Result<SaveResult, StorageError> {
        let name = non_empty(&m.name, "o modelo")?;
        self.tx(|c, v| {
            check_location(c, &m.collection_id, m.folder_id.as_deref())?;
            let s = seal::seal(c, v, &m.request)?;
            let id = db::new_id();
            let now = db::now_ms();
            c.execute(
                "INSERT INTO models(id, collection_id, folder_id, name, description, method, url, request_json, secret_refs, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10)",
                params![id, m.collection_id, m.folder_id, name, m.description.trim(), s.method, s.display_url, s.json, refs_to_json(&s.refs), now],
            )?;
            Ok(SaveResult { id, dropped_secrets: s.dropped })
        })
    }

    /// Salva alterações da requisição num modelo existente (troca os segredos).
    pub fn update_model_request(&self, id: &str, request: &HttpRequest) -> Result<SaveResult, StorageError> {
        self.tx(|c, v| {
            let old = model_secret_ids(c, "id = ?1", [id])?;
            let s = seal::seal(c, v, request)?;
            let n = c.execute(
                "UPDATE models SET method = ?2, url = ?3, request_json = ?4, secret_refs = ?5, updated_at = ?6 WHERE id = ?1",
                params![id, s.method, s.display_url, s.json, refs_to_json(&s.refs), db::now_ms()],
            )?;
            if n == 0 {
                return Err(StorageError::NotFound("modelo".into()));
            }
            crate::vault::Vault::delete(c, old)?;
            Ok(SaveResult { id: id.to_string(), dropped_secrets: s.dropped })
        })
    }

    pub fn rename_model(&self, id: &str, name: &str, description: &str) -> Result<(), StorageError> {
        let name = non_empty(name, "o modelo")?;
        self.with(|c, _| {
            let n = c.execute(
                "UPDATE models SET name = ?2, description = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, name, description.trim(), db::now_ms()],
            )?;
            if n == 0 { Err(StorageError::NotFound("modelo".into())) } else { Ok(()) }
        })
    }

    pub fn move_model(&self, id: &str, collection_id: &str, folder_id: Option<&str>) -> Result<(), StorageError> {
        self.with(|c, _| {
            check_location(c, collection_id, folder_id)?;
            let n = c.execute(
                "UPDATE models SET collection_id = ?2, folder_id = ?3, updated_at = ?4 WHERE id = ?1",
                params![id, collection_id, folder_id, db::now_ms()],
            )?;
            if n == 0 { Err(StorageError::NotFound("modelo".into())) } else { Ok(()) }
        })
    }

    pub fn get_model(&self, id: &str) -> Result<SavedModel, StorageError> {
        self.with(|c, v| {
            let (s, json, refs): (ModelSummary, String, String) = c
                .query_row(&format!("SELECT {SUMMARY_COLS}, request_json, secret_refs FROM models WHERE id = ?1"), [id], |r| {
                    Ok((summary(r)?, r.get(9)?, r.get(10)?))
                })
                .optional()?
                .ok_or_else(|| StorageError::NotFound("modelo".into()))?;
            let (request, unreadable_secrets) = seal::unseal(c, v, &json, &refs_from_json(&refs))?;
            Ok(SavedModel { variables: workbench_core::variables::used_variables(&request), summary: s, request, unreadable_secrets })
        })
    }

    /// Cópia do modelo (com segredos próprios), com o nome "<nome> (cópia)".
    pub fn duplicate_model(&self, id: &str) -> Result<SaveResult, StorageError> {
        let m = self.get_model(id)?;
        self.create_model(&NewModel {
            collection_id: m.summary.collection_id,
            folder_id: m.summary.folder_id,
            name: format!("{} (cópia)", m.summary.name),
            description: m.summary.description,
            request: m.request,
        })
    }

    pub fn delete_model(&self, id: &str) -> Result<(), StorageError> {
        self.tx(|c, _| {
            let secrets = model_secret_ids(c, "id = ?1", [id])?;
            let n = c.execute("DELETE FROM models WHERE id = ?1", [id])?;
            if n == 0 {
                return Err(StorageError::NotFound("modelo".into()));
            }
            crate::vault::Vault::delete(c, secrets)
        })
    }

    /// Pesquisa por nome, descrição, método ou URL (sem diferenciar maiúsculas).
    pub fn search_models(&self, query: &str) -> Result<Vec<ModelSummary>, StorageError> {
        let q = query.trim().to_lowercase();
        self.with(|c, _| {
            let pattern = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            let mut stmt = c.prepare(&format!(
                "SELECT {SUMMARY_COLS} FROM models
                 WHERE lower(name) LIKE ?1 ESCAPE '\\' OR lower(description) LIKE ?1 ESCAPE '\\'
                    OR lower(url) LIKE ?1 ESCAPE '\\' OR lower(method) LIKE ?1 ESCAPE '\\'
                 ORDER BY updated_at DESC LIMIT 200"
            ))?;
            Ok(stmt.query_map([pattern], summary)?.collect::<Result<Vec<_>, _>>()?)
        })
    }
}

fn check_location(c: &Connection, collection_id: &str, folder_id: Option<&str>) -> Result<(), StorageError> {
    let exists: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM collections WHERE id = ?1)", [collection_id], |r| r.get(0))?;
    if !exists {
        return Err(StorageError::NotFound("coleção".into()));
    }
    if let Some(f) = folder_id {
        let col: Option<String> = c.query_row("SELECT collection_id FROM folders WHERE id = ?1", [f], |r| r.get(0)).optional()?;
        if col.as_deref() != Some(collection_id) {
            return Err(StorageError::Invalid("A pasta não pertence a esta coleção.".into()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::tests::store;
    use crate::*;
    use workbench_core::{Auth, Header, HttpRequest, Method, Secret};

    fn request() -> HttpRequest {
        let mut r = HttpRequest::new(Method::Post, "{{base}}/clientes?api_key=K1");
        r.headers.push(Header::new("Content-Type", "application/json"));
        r.auth = Auth::Bearer { token: Secret::new("tok123"), prefix: None };
        r
    }

    fn secrets(s: &Store) -> i64 {
        s.with(|c, _| Ok(c.query_row("SELECT COUNT(*) FROM secrets", [], |r| r.get(0))?)).unwrap()
    }

    #[test]
    fn save_reopen_update_duplicate_delete() {
        let s = store();
        let col = s.create_collection("Clientes", "API de clientes").unwrap();
        let f = s.create_folder(&col.id, None, "v1").unwrap();
        let saved = s
            .create_model(&NewModel { collection_id: col.id.clone(), folder_id: Some(f.id.clone()), name: "Criar".into(), description: "".into(), request: request() })
            .unwrap();
        assert!(saved.dropped_secrets.is_empty());
        assert_eq!(secrets(&s), 2);

        let m = s.get_model(&saved.id).unwrap();
        assert_eq!(m.request, request(), "CT13/CT14: configuração recuperada");
        assert_eq!(m.variables, vec!["base"]);
        assert_eq!(m.summary.url, "{{base}}/clientes?api_key=", "listagem sem credencial");

        let mut changed = request();
        changed.auth = Auth::None;
        s.update_model_request(&saved.id, &changed).unwrap();
        assert_eq!(secrets(&s), 1, "segredos antigos apagados");
        assert_eq!(s.get_model(&saved.id).unwrap().request, changed);

        let dup = s.duplicate_model(&saved.id).unwrap();
        assert_eq!(s.get_model(&dup.id).unwrap().summary.name, "Criar (cópia)");
        assert_eq!(secrets(&s), 2);
        s.rename_model(&dup.id, "Criar v2", "nova").unwrap();
        assert_eq!(s.search_models("V2").unwrap().len(), 1);
        assert_eq!(s.search_models("post").unwrap().len(), 2);
        assert_eq!(s.search_models("100%").unwrap().len(), 0);

        s.move_model(&dup.id, &col.id, None).unwrap();
        s.delete_folder(&f.id).unwrap();
        assert!(matches!(s.get_model(&saved.id), Err(StorageError::NotFound(_))));
        assert_eq!(secrets(&s), 1, "segredos do modelo da pasta apagados");
        s.delete_collection(&col.id).unwrap();
        assert_eq!(secrets(&s), 0);
        assert!(s.tree().unwrap().is_empty());
    }

    #[test]
    fn tree_and_validation() {
        let s = store();
        let b = s.create_collection("b", "").unwrap();
        let a = s.create_collection("A", "").unwrap();
        let parent = s.create_folder(&a.id, None, "pai").unwrap();
        s.create_folder(&a.id, Some(&parent.id), "filha").unwrap();
        assert!(s.create_folder(&b.id, Some(&parent.id), "x").is_err(), "pai de outra coleção");
        assert!(s.create_collection("  ", "").is_err());
        let t = s.tree().unwrap();
        assert_eq!(t.iter().map(|c| c.collection.name.as_str()).collect::<Vec<_>>(), vec!["A", "b"]);
        assert_eq!(t[0].folders.len(), 2);
        let r = s.create_model(&NewModel { collection_id: b.id.clone(), folder_id: Some(parent.id.clone()), name: "x".into(), description: "".into(), request: request() });
        assert!(r.is_err(), "pasta de outra coleção");
    }

    #[test]
    fn persists_across_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("w.db");
        let key = crate::vault::StaticKey([9; 32]);
        let id = {
            let s = Store::open(&path, &key).unwrap();
            let c = s.create_collection("C", "").unwrap();
            s.create_model(&NewModel { collection_id: c.id, folder_id: None, name: "m".into(), description: "".into(), request: request() }).unwrap().id
        };
        let s = Store::open(&path, &key).unwrap();
        assert_eq!(s.get_model(&id).unwrap().request, request(), "CT20: persistido após reinício");
    }
}
