//! Preferências globais do aplicativo. Hoje: o proxy global, usado pelas
//! requisições cujo proxy é "herdar". A senha do proxy vai para o cofre, pelo
//! mesmo mecanismo de selagem dos modelos (`seal`).

use crate::seal::{seal, unseal};
use crate::vault::Vault;
use crate::{Store, StorageError};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use workbench_core::{HttpRequest, ProxyMode};

const GLOBAL_PROXY: &str = "global_proxy";

#[derive(Serialize, Deserialize)]
struct StoredProxy {
    /// Requisição selada que carrega apenas `settings.proxy`.
    request_json: String,
    refs: BTreeMap<String, String>,
}

/// Proxy global e as credenciais que não puderam ser lidas do cofre.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Serialize)]
pub struct GlobalProxy {
    pub proxy: ProxyMode,
    pub unreadable_secrets: Vec<String>,
}

impl Store {
    /// Proxy global. Sem configuração, usa o proxy do sistema.
    pub fn global_proxy(&self) -> Result<GlobalProxy, StorageError> {
        let Some(stored) = self.setting::<StoredProxy>(GLOBAL_PROXY)? else {
            return Ok(GlobalProxy { proxy: ProxyMode::System, unreadable_secrets: Vec::new() });
        };
        self.with(|c, v| {
            let (req, unreadable) = unseal(c, v, &stored.request_json, &stored.refs)?;
            Ok(GlobalProxy { proxy: req.settings.proxy, unreadable_secrets: unreadable })
        })
    }

    /// Grava o proxy global. Retorna as credenciais que não foram gravadas
    /// (cofre indisponível). "Herdar" não faz sentido aqui e é recusado.
    pub fn set_global_proxy(&self, proxy: &ProxyMode) -> Result<Vec<String>, StorageError> {
        if matches!(proxy, ProxyMode::Inherit) {
            return Err(StorageError::Invalid("O proxy global não pode herdar de si mesmo; escolha sistema, direto ou personalizado.".into()));
        }
        let old = self.setting::<StoredProxy>(GLOBAL_PROXY)?;
        let mut carrier = HttpRequest::default();
        carrier.settings.proxy = proxy.clone();
        let (stored, dropped) = self.tx(|c, v| {
            let sealed = seal(c, v, &carrier)?;
            if let Some(old) = &old {
                Vault::delete(c, old.refs.values().cloned())?;
            }
            Ok((StoredProxy { request_json: sealed.json, refs: sealed.refs }, sealed.dropped))
        })?;
        self.set_setting(GLOBAL_PROXY, &stored)?;
        Ok(dropped)
    }
}

#[cfg(test)]
mod tests {
    use crate::tests::store;
    use workbench_core::{ProxyAuth, ProxyConfig, ProxyMode, Secret};

    fn custom(password: &str) -> ProxyMode {
        ProxyMode::Custom(ProxyConfig {
            http: Some("http://proxy:3128".into()),
            https: None,
            auth: Some(ProxyAuth { username: "u".into(), password: Secret::new(password) }),
            no_proxy: Some("localhost".into()),
        })
    }

    #[test]
    fn global_proxy_roundtrip_keeps_password_in_vault() {
        let s = store();
        assert_eq!(s.global_proxy().unwrap().proxy, ProxyMode::System);
        assert!(s.set_global_proxy(&custom("pw-proxy-1")).unwrap().is_empty());
        let raw: String = s.with(|c, _| Ok(c.query_row("SELECT value FROM settings WHERE key = 'global_proxy'", [], |r| r.get(0))?)).unwrap();
        assert!(!raw.contains("pw-proxy-1"), "senha não fica em texto puro");
        assert_eq!(s.global_proxy().unwrap().proxy, custom("pw-proxy-1"));

        s.set_global_proxy(&ProxyMode::Direct).unwrap();
        assert_eq!(s.global_proxy().unwrap().proxy, ProxyMode::Direct);
        let n: i64 = s.with(|c, _| Ok(c.query_row("SELECT COUNT(*) FROM secrets", [], |r| r.get(0))?)).unwrap();
        assert_eq!(n, 0, "o segredo antigo é apagado");
        assert!(s.set_global_proxy(&ProxyMode::Inherit).is_err());
    }
}
