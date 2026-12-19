//! Variáveis globais e ambientes (Desenvolvimento, Homologação, Produção…).
//!
//! Variáveis marcadas como segredo têm o valor no cofre; a listagem nunca devolve
//! esse valor (só indica que existe). Na resolução, o ambiente ativo tem prioridade
//! sobre as globais; variáveis desativadas são ignoradas.

use crate::{Store, StorageError, db, vault::Vault};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Ambientes criados na primeira execução.
pub const DEFAULT_ENVIRONMENTS: &[&str] = &["Desenvolvimento", "Homologação", "Produção"];
const ACTIVE_KEY: &str = "active_environment";

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Variable {
    pub id: String,
    pub name: String,
    /// Valor (vazio para segredos: nunca sai do cofre para a listagem).
    pub value: String,
    pub is_secret: bool,
    /// Para segredos: se há um valor gravado no cofre.
    pub has_secret_value: bool,
    pub enabled: bool,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Environment {
    pub id: String,
    pub name: String,
    pub variables: Vec<Variable>,
}

/// Variáveis globais + ambientes, e qual está ativo.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct VariableSet {
    pub globals: Vec<Variable>,
    pub environments: Vec<Environment>,
    pub active_environment: Option<String>,
}

/// Edição de uma variável. Para segredos, `value: None` mantém o valor do cofre.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Deserialize)]
pub struct VariableInput {
    pub id: Option<String>,
    pub name: String,
    pub value: Option<String>,
    #[serde(default)]
    pub is_secret: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn yes() -> bool {
    true
}

/// Valores prontos para a resolução de `{{variáveis}}`.
#[derive(Debug, Clone, Default)]
pub struct ResolvedVariables {
    pub values: HashMap<String, String>,
    /// Valores de variáveis secretas, para mascarar em tudo que é exibido.
    pub secret_values: Vec<String>,
    /// Segredos que não puderam ser lidos do cofre.
    pub unreadable: Vec<String>,
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c))
}

fn load_vars(c: &Connection, env: Option<&str>) -> Result<Vec<(Variable, Option<String>)>, StorageError> {
    let mut stmt = c.prepare(
        "SELECT id, name, value, secret_id, is_secret, enabled FROM variables
         WHERE environment_id IS ?1 ORDER BY position",
    )?;
    let rows = stmt.query_map([env], |r| {
        let secret_id: Option<String> = r.get(3)?;
        let is_secret: bool = r.get(4)?;
        Ok((
            Variable {
                id: r.get(0)?,
                name: r.get(1)?,
                value: if is_secret { String::new() } else { r.get(2)? },
                is_secret,
                has_secret_value: secret_id.is_some(),
                enabled: r.get(5)?,
            },
            secret_id,
        ))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

fn secret_ids_of(c: &Connection, env: Option<&str>) -> Result<Vec<String>, StorageError> {
    Ok(load_vars(c, env)?.into_iter().filter_map(|(_, s)| s).collect())
}

impl Store {
    /// Cria os ambientes padrão se nenhum ambiente existir ainda (só na primeira vez).
    pub fn seed_default_environments(&self) -> Result<(), StorageError> {
        if self.setting::<bool>("environments_seeded")?.unwrap_or(false) {
            return Ok(());
        }
        let empty = self.with(|c, _| Ok(c.query_row("SELECT COUNT(*) FROM environments", [], |r| r.get::<_, i64>(0))? == 0))?;
        if empty {
            for name in DEFAULT_ENVIRONMENTS {
                self.create_environment(name)?;
            }
        }
        self.set_setting("environments_seeded", &true)
    }

    pub fn variable_set(&self) -> Result<VariableSet, StorageError> {
        let active = self.active_environment()?;
        self.with(|c, _| {
            let globals = load_vars(c, None)?.into_iter().map(|(v, _)| v).collect();
            let mut stmt = c.prepare("SELECT id, name FROM environments ORDER BY position, name")?;
            let envs = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<Result<Vec<_>, _>>()?;
            let mut environments = Vec::new();
            for (id, name) in envs {
                let variables = load_vars(c, Some(&id))?.into_iter().map(|(v, _)| v).collect();
                environments.push(Environment { id, name, variables });
            }
            Ok(VariableSet { globals, environments, active_environment: active })
        })
    }

    pub fn create_environment(&self, name: &str) -> Result<Environment, StorageError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StorageError::Invalid("Informe um nome para o ambiente.".into()));
        }
        self.with(|c, _| {
            let pos: i64 = c.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM environments", [], |r| r.get(0))?;
            let id = db::new_id();
            let now = db::now_ms();
            c.execute(
                "INSERT INTO environments(id, name, position, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                params![id, name, pos, now],
            )?;
            Ok(Environment { id, name: name.into(), variables: vec![] })
        })
    }

    pub fn rename_environment(&self, id: &str, name: &str) -> Result<(), StorageError> {
        let name = name.trim();
        if name.is_empty() {
            return Err(StorageError::Invalid("Informe um nome para o ambiente.".into()));
        }
        self.with(|c, _| {
            let n = c.execute("UPDATE environments SET name = ?2, updated_at = ?3 WHERE id = ?1", params![id, name, db::now_ms()])?;
            if n == 0 { Err(StorageError::NotFound("ambiente".into())) } else { Ok(()) }
        })
    }

    pub fn delete_environment(&self, id: &str) -> Result<(), StorageError> {
        if self.active_environment()?.as_deref() == Some(id) {
            self.set_active_environment(None)?;
        }
        self.tx(|c, _| {
            let mut secrets = secret_ids_of(c, Some(id))?;
            secrets.extend(crate::cookies::secret_ids(c, Some(id))?);
            let n = c.execute("DELETE FROM environments WHERE id = ?1", [id])?;
            if n == 0 {
                return Err(StorageError::NotFound("ambiente".into()));
            }
            Vault::delete(c, secrets)
        })
    }

    pub fn active_environment(&self) -> Result<Option<String>, StorageError> {
        Ok(self.setting::<Option<String>>(ACTIVE_KEY)?.flatten())
    }

    pub fn set_active_environment(&self, id: Option<&str>) -> Result<(), StorageError> {
        if let Some(id) = id {
            let exists = self.with(|c, _| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM environments WHERE id = ?1)", [id], |r| r.get::<_, bool>(0))?))?;
            if !exists {
                return Err(StorageError::NotFound("ambiente".into()));
            }
        }
        self.set_setting(ACTIVE_KEY, &id)
    }

    /// Substitui as variáveis de um ambiente (`None` = globais) pela lista dada.
    /// Retorna as variáveis secretas cujo valor não pôde ir para o cofre.
    pub fn save_variables(&self, environment_id: Option<&str>, vars: &[VariableInput]) -> Result<Vec<String>, StorageError> {
        let mut seen = std::collections::HashSet::new();
        for v in vars {
            let n = v.name.trim();
            if !valid_name(n) {
                return Err(StorageError::Invalid(format!(
                    "Nome de variável inválido: '{n}'. Use letras, números, '_', '-' ou '.'."
                )));
            }
            if !seen.insert(n.to_string()) {
                return Err(StorageError::Invalid(format!("A variável '{n}' aparece mais de uma vez.")));
            }
        }
        self.tx(|c, vault| {
            if let Some(env) = environment_id {
                let exists: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM environments WHERE id = ?1)", [env], |r| r.get(0))?;
                if !exists {
                    return Err(StorageError::NotFound("ambiente".into()));
                }
            }
            let existing: HashMap<String, Option<String>> =
                load_vars(c, environment_id)?.into_iter().map(|(v, s)| (v.id, s)).collect();
            let mut keep = std::collections::HashSet::new();
            let mut dropped = Vec::new();
            let mut obsolete = Vec::new();
            c.execute("DELETE FROM variables WHERE environment_id IS ?1", [environment_id])?;
            for (pos, v) in vars.iter().enumerate() {
                let id = v.id.clone().filter(|i| existing.contains_key(i)).unwrap_or_else(db::new_id);
                keep.insert(id.clone());
                let old_secret = existing.get(&id).cloned().flatten();
                let (value, secret_id) = if v.is_secret {
                    match (&v.value, old_secret.clone()) {
                        (None, Some(sid)) => (String::new(), Some(sid)),
                        (None, None) => (String::new(), None),
                        (Some(val), old) => {
                            obsolete.extend(old);
                            if val.is_empty() {
                                (String::new(), None)
                            } else if vault.is_available() {
                                (String::new(), Some(vault.put(c, val)?))
                            } else {
                                dropped.push(v.name.trim().to_string());
                                (String::new(), None)
                            }
                        }
                    }
                } else {
                    obsolete.extend(old_secret);
                    (v.value.clone().unwrap_or_default(), None)
                };
                c.execute(
                    "INSERT INTO variables(id, environment_id, name, value, secret_id, is_secret, enabled, position)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![id, environment_id, v.name.trim(), value, secret_id, v.is_secret, v.enabled, pos as i64],
                )?;
            }
            for (id, secret) in existing {
                if !keep.contains(&id) {
                    obsolete.extend(secret);
                }
            }
            Vault::delete(c, obsolete)?;
            Ok(dropped)
        })
    }

    /// Valores para resolver `{{variáveis}}` com o ambiente `environment_id` (ou só
    /// as globais). O ambiente tem prioridade sobre as globais.
    pub fn resolve_variables(&self, environment_id: Option<&str>) -> Result<ResolvedVariables, StorageError> {
        self.with(|c, vault| {
            let mut out = ResolvedVariables::default();
            let mut layers = vec![load_vars(c, None)?];
            if let Some(env) = environment_id {
                let exists = c.query_row("SELECT 1 FROM environments WHERE id = ?1", [env], |r| r.get::<_, i64>(0)).optional()?;
                if exists.is_none() {
                    return Err(StorageError::NotFound("ambiente".into()));
                }
                layers.push(load_vars(c, Some(env))?);
            }
            for layer in layers {
                for (v, secret_id) in layer {
                    if !v.enabled {
                        continue;
                    }
                    let value = match (v.is_secret, secret_id) {
                        (true, Some(sid)) => match vault.get(c, &sid) {
                            Ok(val) => {
                                out.secret_values.push(val.clone());
                                val
                            }
                            Err(_) => {
                                out.unreadable.push(v.name.clone());
                                continue;
                            }
                        },
                        (true, None) => String::new(),
                        (false, _) => v.value,
                    };
                    out.values.insert(v.name, value);
                }
            }
            Ok(out)
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::tests::store;
    use crate::*;

    fn input(name: &str, value: &str, secret: bool) -> VariableInput {
        VariableInput { id: None, name: name.into(), value: Some(value.into()), is_secret: secret, enabled: true }
    }

    #[test]
    fn defaults_are_seeded_once() {
        let s = store();
        s.seed_default_environments().unwrap();
        let set = s.variable_set().unwrap();
        let names: Vec<_> = set.environments.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, vec!["Desenvolvimento", "Homologação", "Produção"]);
        s.delete_environment(&set.environments[0].id).unwrap();
        s.seed_default_environments().unwrap();
        assert_eq!(s.variable_set().unwrap().environments.len(), 2, "excluir não recria");
    }

    #[test]
    fn environment_overrides_globals_and_secrets_stay_hidden() {
        let s = store();
        let dev = s.create_environment("Dev").unwrap();
        s.save_variables(None, &[input("base", "https://prod", false), input("timeout", "30", false)]).unwrap();
        s.save_variables(Some(&dev.id), &[input("base", "https://dev", false), input("token", "s3cr3t", true)]).unwrap();

        let set = s.variable_set().unwrap();
        let tok = &set.environments[0].variables[1];
        assert!(tok.is_secret && tok.has_secret_value && tok.value.is_empty(), "segredo não sai na listagem");

        let r = s.resolve_variables(Some(&dev.id)).unwrap();
        assert_eq!(r.values["base"], "https://dev");
        assert_eq!(r.values["timeout"], "30");
        assert_eq!(r.values["token"], "s3cr3t");
        assert_eq!(r.secret_values, vec!["s3cr3t"]);
        assert_eq!(s.resolve_variables(None).unwrap().values["base"], "https://prod");

        // Editar mantendo o segredo (value: None) e desativar uma variável.
        let keep = VariableInput { id: Some(tok.id.clone()), name: "token".into(), value: None, is_secret: true, enabled: true };
        let off = VariableInput { enabled: false, ..input("base", "https://dev", false) };
        s.save_variables(Some(&dev.id), &[off, keep]).unwrap();
        let r = s.resolve_variables(Some(&dev.id)).unwrap();
        assert_eq!(r.values["token"], "s3cr3t");
        assert_eq!(r.values["base"], "https://prod", "desativada cai para a global");
    }

    #[test]
    fn active_environment_and_cleanup() {
        let s = store();
        let e = s.create_environment("X").unwrap();
        s.set_active_environment(Some(&e.id)).unwrap();
        assert_eq!(s.active_environment().unwrap().as_deref(), Some(e.id.as_str()));
        assert!(s.set_active_environment(Some("nao-existe")).is_err());
        s.save_variables(Some(&e.id), &[input("k", "v", true)]).unwrap();
        s.delete_environment(&e.id).unwrap();
        assert_eq!(s.active_environment().unwrap(), None);
        let n: i64 = s.with(|c, _| Ok(c.query_row("SELECT COUNT(*) FROM secrets", [], |r| r.get(0))?)).unwrap();
        assert_eq!(n, 0, "segredos do ambiente apagados");
    }

    #[test]
    fn validates_names() {
        let s = store();
        assert!(s.save_variables(None, &[input("com espaço", "x", false)]).is_err());
        assert!(s.save_variables(None, &[input("a", "1", false), input("a", "2", false)]).is_err());
    }

    #[test]
    fn unavailable_vault_does_not_store_secret_variables() {
        let s = Store::open_in_memory(&crate::vault::NoKeyStore("sem cofre".into())).unwrap();
        let dropped = s.save_variables(None, &[input("token", "abc", true), input("base", "x", false)]).unwrap();
        assert_eq!(dropped, vec!["token"]);
        let r = s.resolve_variables(None).unwrap();
        assert_eq!(r.values["token"], "");
        assert_eq!(r.values["base"], "x");
    }
}
