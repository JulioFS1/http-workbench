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
            // Sem variável de ambiente aplicável não há como saber se um proxy do
            // sistema operacional foi usado; o erro não é atribuído a um proxy.
            ProxyUse::System(None) => None,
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

/// Verificação de NO_PROXY (nomes, sufixos de domínio, IPs e faixas CIDR), usada
/// apenas para diagnóstico: quem decide o roteamento é o motor.
fn excluded(no_proxy: Option<&str>, url: &url::Url) -> bool {
    let (Some(list), Some(host)) = (no_proxy, url.host_str()) else { return false };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let ip: Option<std::net::IpAddr> = host.parse().ok();
    list.split(',').map(str::trim).filter(|s| !s.is_empty()).any(|rule| {
        if rule == "*" {
            return true;
        }
        if let (Some(ip), Some((net, bits))) = (ip, rule.split_once('/')) {
            return in_cidr(ip, net, bits);
        }
        let rule = rule.trim_start_matches('.');
        host == rule || host.ends_with(&format!(".{rule}"))
    })
}

fn in_cidr(ip: std::net::IpAddr, net: &str, bits: &str) -> bool {
    use std::net::IpAddr;
    let (Ok(net), Ok(bits)) = (net.parse::<IpAddr>(), bits.parse::<u32>()) else { return false };
    match (ip, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) if bits <= 32 => {
            let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
            u32::from(a) & mask == u32::from(n) & mask
        }
        (IpAddr::V6(a), IpAddr::V6(n)) if bits <= 128 => {
            let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
            u128::from(a) & mask == u128::from(n) & mask
        }
        _ => false,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_proxy_matching() {
        let u = |s: &str| url::Url::parse(s).unwrap();
        let list = Some("localhost,.interno,10.0.0.0/8,::1");
        assert!(excluded(list, &u("http://localhost:8080/")));
        assert!(excluded(list, &u("http://api.interno/")));
        assert!(excluded(list, &u("http://10.1.2.3/")));
        assert!(excluded(list, &u("http://[::1]:80/")));
        assert!(!excluded(list, &u("http://11.0.0.1/")));
        assert!(!excluded(list, &u("http://exemplo.com/")));
    }

    #[test]
    fn unknown_system_proxy_is_not_blamed() {
        assert_eq!(ProxyUse::System(None).describe(), None);
        assert!(ProxyUse::Custom("http://u:p@h:1".into()).describe().unwrap().contains("***"));
    }
}
