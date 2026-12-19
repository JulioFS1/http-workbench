//! Exportação e importação de coleções (JSON próprio) e importação de um HAR
//! inteiro como coleção. Sem dependência do Tauri.
//!
//! O arquivo de coleção leva as requisições no formato do core (`HttpRequest`),
//! com as credenciais tratadas por [`CredentialMode`]: removidas, mascaradas ou
//! trocadas por `{{variável}}`. Manter as credenciais não é oferecido para
//! coleções (um arquivo de coleção costuma ser compartilhado). Ao importar, as
//! credenciais que vierem no arquivo vão para o cofre, como em qualquer modelo.

use serde::{Deserialize, Serialize};
use workbench_core::HttpRequest;
use workbench_importer::export::{CredentialMode, sanitize};
use workbench_importer::{ImportSeverity, har};
use workbench_storage::{CollectionTree, NewModel, Store, StorageError};

/// Modelos de uma pasta (`None` = raiz da coleção).
type ModelsOf<'a> = dyn FnMut(Option<&str>) -> Result<Vec<ModelNode>, StorageError> + 'a;

pub const FORMAT: &str = "http-workbench.collection";
pub const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CollectionFile {
    pub format: String,
    pub version: u32,
    pub credentials: CredentialMode,
    /// Variáveis que o arquivo usa (inclusive as criadas no lugar das credenciais).
    #[serde(default)]
    pub variables: Vec<String>,
    pub collection: Node,
}

/// Coleção ou pasta.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Node {
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub folders: Vec<Node>,
    #[serde(default)]
    pub models: Vec<ModelNode>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelNode {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub request: HttpRequest,
}

/// Coleção exportada.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct CollectionExport {
    pub text: String,
    pub file_name: String,
    pub models: usize,
    pub variables: Vec<String>,
    pub notes: Vec<String>,
}

/// Resultado de uma importação que criou uma coleção.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct CollectionImport {
    pub collection_id: String,
    pub name: String,
    pub models: usize,
    /// Credenciais não gravadas porque o cofre está indisponível.
    pub dropped_secrets: usize,
    pub notes: Vec<String>,
}

fn file_name(name: &str) -> String {
    let stem: String = name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    format!("{}.workbench.json", if stem.is_empty() { "colecao".into() } else { stem })
}

pub fn export_collection(store: &Store, collection_id: &str, mode: CredentialMode) -> Result<CollectionExport, StorageError> {
    if mode == CredentialMode::Include {
        return Err(StorageError::Invalid(
            "Coleções não são exportadas com as credenciais: escolha remover, mascarar ou trocar por variáveis.".into(),
        ));
    }
    let tree = store
        .tree()?
        .into_iter()
        .find(|t| t.collection.id == collection_id)
        .ok_or_else(|| StorageError::NotFound("coleção".into()))?;
    let mut variables: Vec<String> = Vec::new();
    let mut unreadable = 0;
    let mut count = 0;
    let mut model_nodes = |folder: Option<&str>| -> Result<Vec<ModelNode>, StorageError> {
        let mut out = Vec::new();
        for m in tree.models.iter().filter(|m| m.folder_id.as_deref() == folder) {
            let saved = store.get_model(&m.id)?;
            unreadable += saved.unreadable_secrets.len();
            let s = sanitize(&saved.request, mode);
            for v in workbench_core::variables::used_variables(&s.request) {
                if !variables.contains(&v) {
                    variables.push(v);
                }
            }
            count += 1;
            out.push(ModelNode { name: m.name.clone(), description: m.description.clone(), request: s.request });
        }
        Ok(out)
    };
    fn build(
        tree: &CollectionTree,
        parent: Option<&str>,
        models: &mut ModelsOf<'_>,
    ) -> Result<Vec<Node>, StorageError> {
        let mut out = Vec::new();
        for f in tree.folders.iter().filter(|f| f.parent_id.as_deref() == parent) {
            out.push(Node {
                name: f.name.clone(),
                description: String::new(),
                folders: build(tree, Some(&f.id), models)?,
                models: models(Some(&f.id))?,
            });
        }
        Ok(out)
    }
    let root = Node {
        name: tree.collection.name.clone(),
        description: tree.collection.description.clone(),
        folders: build(&tree, None, &mut model_nodes)?,
        models: model_nodes(None)?,
    };
    let mut notes = Vec::new();
    if unreadable > 0 {
        notes.push(format!("{unreadable} credencial(is) não puderam ser lidas do cofre e saíram vazias."));
    }
    if !variables.is_empty() {
        notes.push(format!("O arquivo usa as variáveis: {}.", variables.join(", ")));
    }
    let file = CollectionFile { format: FORMAT.into(), version: VERSION, credentials: mode, variables: variables.clone(), collection: root };
    let text = serde_json::to_string_pretty(&file).map_err(|e| StorageError::Invalid(e.to_string()))?;
    Ok(CollectionExport { text, file_name: file_name(&tree.collection.name), models: count, variables, notes })
}

/// Cria as pastas e modelos de `node` dentro da coleção.
fn create_nodes(store: &Store, collection_id: &str, parent: Option<&str>, node: &Node, dropped: &mut usize, count: &mut usize) -> Result<(), StorageError> {
    for m in &node.models {
        let r = store.create_model(&NewModel {
            collection_id: collection_id.into(),
            folder_id: parent.map(Into::into),
            name: m.name.clone(),
            description: m.description.clone(),
            request: m.request.clone(),
        })?;
        *dropped += r.dropped_secrets.len();
        *count += 1;
    }
    for f in &node.folders {
        let folder = store.create_folder(collection_id, parent, &f.name)?;
        create_nodes(store, collection_id, Some(&folder.id), f, dropped, count)?;
    }
    Ok(())
}

/// Cria uma coleção com `node`; se algo falhar no meio, nada fica criado.
fn create_collection(store: &Store, node: &Node, mut notes: Vec<String>) -> Result<CollectionImport, StorageError> {
    let c = store.create_collection(&node.name, &node.description)?;
    let (mut dropped, mut count) = (0, 0);
    if let Err(e) = create_nodes(store, &c.id, None, node, &mut dropped, &mut count) {
        let _ = store.delete_collection(&c.id);
        return Err(e);
    }
    if dropped > 0 {
        notes.push(format!("Cofre indisponível: {dropped} credencial(is) não foram gravadas."));
    }
    Ok(CollectionImport { collection_id: c.id, name: c.name, models: count, dropped_secrets: dropped, notes })
}

/// Parece um arquivo de coleção do Workbench?
pub fn looks_like_collection(text: &str) -> bool {
    text.trim_start().starts_with('{') && text.contains(FORMAT)
}

pub fn import_collection(store: &Store, text: &str) -> Result<CollectionImport, StorageError> {
    let file: CollectionFile = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| StorageError::Invalid(format!("O arquivo não é uma coleção do HTTP Workbench válida: {e}.")))?;
    if file.format != FORMAT {
        return Err(StorageError::Invalid("O arquivo não é uma coleção do HTTP Workbench.".into()));
    }
    if file.version > VERSION {
        return Err(StorageError::Invalid(format!(
            "A coleção foi exportada por uma versão mais nova do app (formato {}); atualize o aplicativo.",
            file.version
        )));
    }
    let mut notes = Vec::new();
    if !file.variables.is_empty() {
        notes.push(format!("Defina no ambiente as variáveis usadas: {}.", file.variables.join(", ")));
    }
    if file.credentials == CredentialMode::Mask {
        notes.push("As credenciais vieram mascaradas (********): preencha-as antes de enviar.".into());
    }
    create_collection(store, &file.collection, notes)
}

/// Importa todas as entradas suportadas de um HAR como uma nova coleção.
pub fn import_har_collection(store: &Store, text: &str, name: &str) -> Result<CollectionImport, StorageError> {
    let (entries, skipped) = har::import_har_all(text).map_err(|e| StorageError::Invalid(e.message))?;
    if entries.is_empty() {
        return Err(StorageError::Invalid("O HAR não tem requisições HTTP que possam ser importadas.".into()));
    }
    let mut notes = Vec::new();
    if skipped > 0 {
        notes.push(format!("{skipped} entrada(s) ignorada(s) por não serem requisições HTTP reproduzíveis (data:, CONNECT...)."));
    }
    let warnings = entries.iter().filter(|(_, o)| o.issues.iter().any(|i| i.severity == ImportSeverity::Warning)).count();
    if warnings > 0 {
        notes.push(format!("{warnings} requisição(ões) têm avisos (por exemplo, arquivos a escolher); abra cada uma para conferir."));
    }
    let node = Node {
        name: name.to_string(),
        description: "Importado de HAR".into(),
        folders: Vec::new(),
        models: entries.into_iter().map(|(n, o)| ModelNode { name: n, description: String::new(), request: o.request }).collect(),
    };
    create_collection(store, &node, notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use workbench_core::{Auth, Header, Method, Secret};
    use workbench_storage::vault::StaticKey;

    fn store() -> Store {
        Store::open_in_memory(&StaticKey([3; 32])).unwrap()
    }

    #[test]
    fn export_and_import_roundtrip() {
        let s = store();
        let c = s.create_collection("Loja API", "pedidos").unwrap();
        let f = s.create_folder(&c.id, None, "Pedidos").unwrap();
        let sub = s.create_folder(&c.id, Some(&f.id), "Itens").unwrap();
        let mut r = HttpRequest::new(Method::Get, "{{base}}/pedidos");
        r.headers.push(Header::new("X-Api-Key", "chave-real-1"));
        r.auth = Auth::Bearer { token: Secret::new("tok-real"), prefix: None };
        for (folder, name) in [(None, "Raiz"), (Some(f.id.clone()), "Lista"), (Some(sub.id.clone()), "Item")] {
            s.create_model(&NewModel { collection_id: c.id.clone(), folder_id: folder, name: name.into(), description: String::new(), request: r.clone() })
                .unwrap();
        }

        assert!(export_collection(&s, &c.id, CredentialMode::Include).is_err());
        let e = export_collection(&s, &c.id, CredentialMode::Variable).unwrap();
        assert_eq!((e.models, e.file_name.as_str()), (3, "Loja_API.workbench.json"));
        assert!(!e.text.contains("chave-real-1") && !e.text.contains("tok-real"));
        assert_eq!(e.variables, vec!["auth_token", "base", "x_api_key"]);
        assert!(looks_like_collection(&e.text));

        let i = import_collection(&s, &e.text).unwrap();
        assert_eq!((i.models, i.name.as_str()), (3, "Loja API"));
        let t = s.tree().unwrap().into_iter().find(|t| t.collection.id == i.collection_id).unwrap();
        assert_eq!(t.folders.len(), 2);
        let item = t.models.iter().find(|m| m.name == "Item").unwrap();
        assert_eq!(item.folder_id.as_deref(), Some(t.folders.iter().find(|f| f.name == "Itens").unwrap().id.as_str()));
        let m = s.get_model(&item.id).unwrap();
        assert!(matches!(&m.request.auth, Auth::Bearer { token, .. } if token.expose() == "{{auth_token}}"));

        let newer = e.text.replace("\"version\": 1", "\"version\": 9");
        assert!(import_collection(&s, &newer).unwrap_err().to_string().contains("mais nova"));
    }

    #[test]
    fn har_as_collection() {
        let s = store();
        let har = r#"{"log":{"entries":[
          {"request":{"method":"GET","url":"https://h.test/a","headers":[]}},
          {"request":{"method":"GET","url":"blob:https://h.test/1","headers":[]}},
          {"request":{"method":"POST","url":"https://h.test/b","headers":[{"name":"Authorization","value":"Bearer t-1"}]}}]}}"#;
        let i = import_har_collection(&s, har, "Sessão do navegador").unwrap();
        assert_eq!(i.models, 2);
        assert!(i.notes[0].contains("1 entrada"));
        let t = s.tree().unwrap();
        let names: Vec<&str> = t[0].models.iter().map(|m| m.name.as_str()).collect();
        assert!(names.contains(&"GET a") && names.contains(&"POST b"));
        assert!(import_har_collection(&s, r#"{"log":{"entries":[]}}"#, "x").is_err());
    }
}
