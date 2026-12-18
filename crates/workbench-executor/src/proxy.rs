//! Mapeamento das configurações de proxy para o motor.

use workbench_core::{ErrorKind, ExecutionError, Phase, ProxyConfig, ProxyMode};

/// Proxy efetivamente usado para uma URL, para diagnóstico.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ProxyUse {
    None,
    /// Proxy do sistema/ambiente (endereço não necessariamente conhecido).
    System(Option<String>),
    Custom(String),
}

impl ProxyUse {
    pub(crate) fn describe(&self) -> Option<String> {
        match self {
            ProxyUse::None => None,
            ProxyUse::System(Some(p)) => Some(format!("proxy do sistema {}", redact_userinfo(p))),
            ProxyUse::System(None) => Some("proxy do sistema".into()),
            ProxyUse::Custom(p) => Some(format!("proxy {}", redact_userinfo(p))),
        }
    }
}

pub(crate) fn apply(
    mut builder: reqwest::ClientBuilder,
    mode: &ProxyMode,
    url: &url::Url,
) -> Result<(reqwest::ClientBuilder, ProxyUse), ExecutionError> {
    let usage = match mode {
        // `Inherit` é resolvido pelo executor antes de chegar aqui. Sem variável de
        // ambiente aplicável, o motor ainda pode usar a configuração do sistema
        // operacional (Windows/macOS), por isso o endereço é opcional.
        ProxyMode::Inherit | ProxyMode::System => ProxyUse::System(system_proxy_for(url)),
        ProxyMode::Direct => {
            builder = builder.no_proxy();
            ProxyUse::None
        }
        ProxyMode::Custom(cfg) => {
            builder = builder.no_proxy();
            let (b, used) = apply_custom(builder, cfg, url)?;
            builder = b;
            used
        }
    };
    Ok((builder, usage))
}

fn apply_custom(
    mut builder: reqwest::ClientBuilder,
    cfg: &ProxyConfig,
    url: &url::Url,
) -> Result<(reqwest::ClientBuilder, ProxyUse), ExecutionError> {
    let no_proxy = cfg.no_proxy.as_deref().and_then(reqwest::NoProxy::from_string);
    let mut used = ProxyUse::None;
    for (scheme, target) in [("http", &cfg.http), ("https", &cfg.https)] {
        let Some(target) = target else { continue };
        let proxy = if scheme == "http" { reqwest::Proxy::http(target) } else { reqwest::Proxy::https(target) };
        let mut proxy = proxy.map_err(|e| {
            ExecutionError::new(ErrorKind::Validation, Phase::Prepare, format!("URL de proxy inválida: {}", redact_userinfo(target)))
                .with_details(crate::classify::chain(&e))
        })?;
        if let Some(auth) = &cfg.auth {
            proxy = proxy.basic_auth(&auth.username, auth.password.expose());
        }
        proxy = proxy.no_proxy(no_proxy.clone());
        builder = builder.proxy(proxy);
        if url.scheme() == scheme && !excluded(cfg.no_proxy.as_deref(), url) {
            used = ProxyUse::Custom(target.clone());
        }
    }
    Ok((builder, used))
}

/// Verificação simplificada de NO_PROXY, apenas para diagnóstico.
fn excluded(no_proxy: Option<&str>, url: &url::Url) -> bool {
    let (Some(list), Some(host)) = (no_proxy, url.host_str()) else { return false };
    list.split(',').map(str::trim).filter(|s| !s.is_empty()).any(|rule| {
        rule == "*" || host == rule.trim_start_matches('.') || host.ends_with(&format!(".{}", rule.trim_start_matches('.')))
    })
}

fn system_proxy_for(url: &url::Url) -> Option<String> {
    let names: &[&str] = if url.scheme() == "https" {
        &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
    } else {
        &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"]
    };
    let proxy = names.iter().find_map(|n| std::env::var(n).ok().filter(|v| !v.is_empty()))?;
    let no_proxy = std::env::var("NO_PROXY").or_else(|_| std::env::var("no_proxy")).ok();
    if excluded(no_proxy.as_deref(), url) { None } else { Some(proxy) }
}

/// Remove usuário e senha de uma URL de proxy para exibição.
pub(crate) fn redact_userinfo(raw: &str) -> String {
    match url::Url::parse(raw) {
        Ok(mut u) if !u.username().is_empty() || u.password().is_some() => {
            let _ = u.set_username("***");
            let _ = u.set_password(None);
            u.to_string()
        }
        _ => raw.to_string(),
    }
}
