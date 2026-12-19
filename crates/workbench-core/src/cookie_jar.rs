//! Regras do pote de cookies (RFC 6265): aceitar um `Set-Cookie` e decidir quais
//! cookies guardados acompanham uma URL. Puro (sem disco); a persistência fica em
//! `workbench-storage`.
//!
//! Limitação: sem a Public Suffix List, um `Domain` é aceito se casar com o host e
//! tiver ao menos um ponto (recusa `Domain=com`, mas aceitaria `Domain=co.uk` vindo
//! de `x.co.uk`).

use crate::ResponseCookie;
use serde::{Deserialize, Serialize};

/// Cookie guardado no pote.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JarCookie {
    pub name: String,
    pub value: String,
    /// Domínio em minúsculas, sem ponto inicial.
    pub domain: String,
    /// `true` sem atributo `Domain`: só o host exato recebe o cookie.
    pub host_only: bool,
    pub path: String,
    /// Expiração (ms desde a época); `None` = cookie de sessão.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub expires_at: Option<i64>,
    pub secure: bool,
    pub http_only: bool,
    pub same_site: Option<String>,
}

/// O que fazer com um `Set-Cookie` recebido.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JarDecision {
    Store(JarCookie),
    /// Expirado/`Max-Age<=0`: remove o cookie de mesmo nome, domínio e caminho.
    Delete { name: String, domain: String, path: String },
    Reject(String),
}

fn host_of(url: &url::Url) -> Option<String> {
    url.host_str().map(|h| h.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase())
}

fn is_ip(host: &str) -> bool {
    host.parse::<std::net::IpAddr>().is_ok()
}

/// `host` casa com `domain` (igual, ou subdomínio dele).
pub fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain || (!is_ip(host) && host.len() > domain.len() && host.ends_with(domain) && host.as_bytes()[host.len() - domain.len() - 1] == b'.')
}

/// Caminho padrão (RFC 6265, 5.1.4): diretório do caminho da URL.
pub fn default_path(url_path: &str) -> String {
    if !url_path.starts_with('/') {
        return "/".into();
    }
    match url_path.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => url_path[..i].to_string(),
    }
}

/// O caminho da requisição casa com o caminho do cookie (RFC 6265, 5.1.4).
pub fn path_matches(cookie_path: &str, request_path: &str) -> bool {
    request_path == cookie_path
        || (request_path.starts_with(cookie_path)
            && (cookie_path.ends_with('/') || request_path.as_bytes().get(cookie_path.len()) == Some(&b'/')))
}

/// Decide o destino de um `Set-Cookie` recebido de `url`.
pub fn accept(c: &ResponseCookie, url: &url::Url, now_ms: i64) -> JarDecision {
    if let Some(e) = &c.parse_error {
        return JarDecision::Reject(format!("Set-Cookie inválido ({e})."));
    }
    if c.name.is_empty() {
        return JarDecision::Reject("Set-Cookie sem nome.".into());
    }
    let Some(host) = host_of(url) else { return JarDecision::Reject("URL sem host.".into()) };
    let (domain, host_only) = match c.domain.as_deref().map(|d| d.trim().trim_start_matches('.').to_ascii_lowercase()) {
        None => (host.clone(), true),
        Some(d) if d.is_empty() => (host.clone(), true),
        Some(d) => {
            if !domain_matches(&host, &d) {
                return JarDecision::Reject(format!("{}: Domain={d} não corresponde ao host {host}.", c.name));
            }
            if d != host && !d.contains('.') {
                return JarDecision::Reject(format!("{}: Domain={d} é amplo demais.", c.name));
            }
            (d, false)
        }
    };
    let path = match c.path.as_deref() {
        Some(p) if p.starts_with('/') => p.to_string(),
        _ => default_path(url.path()),
    };
    if c.secure && url.scheme() != "https" {
        return JarDecision::Reject(format!("{}: cookie Secure recebido por conexão não segura.", c.name));
    }
    let expires_at = match c.max_age_secs {
        Some(s) if s <= 0 => return JarDecision::Delete { name: c.name.clone(), domain, path },
        Some(s) => Some(now_ms.saturating_add(s.saturating_mul(1000))),
        None => c.expires_at_ms,
    };
    if expires_at.is_some_and(|e| e <= now_ms) {
        return JarDecision::Delete { name: c.name.clone(), domain, path };
    }
    JarDecision::Store(JarCookie {
        name: c.name.clone(),
        value: c.value.clone(),
        domain,
        host_only,
        path,
        expires_at,
        secure: c.secure,
        http_only: c.http_only,
        same_site: c.same_site.clone(),
    })
}

/// O cookie deve acompanhar uma requisição para `url`?
pub fn matches(c: &JarCookie, url: &url::Url, now_ms: i64) -> bool {
    let Some(host) = host_of(url) else { return false };
    if c.expires_at.is_some_and(|e| e <= now_ms) {
        return false;
    }
    if c.secure && url.scheme() != "https" {
        return false;
    }
    let domain_ok = if c.host_only { host == c.domain } else { domain_matches(&host, &c.domain) };
    domain_ok && path_matches(&c.path, url.path())
}

/// Cookies que acompanham `url`, na ordem da RFC (caminhos mais longos primeiro).
pub fn select<'a>(cookies: &'a [JarCookie], url: &url::Url, now_ms: i64) -> Vec<&'a JarCookie> {
    let mut out: Vec<&JarCookie> = cookies.iter().filter(|c| matches(c, url, now_ms)).collect();
    out.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rc(raw: &str) -> ResponseCookie {
        // Parser mínimo para os testes (o executor usa a crate `cookie`).
        let mut parts = raw.split(';').map(str::trim);
        let (name, value) = parts.next().unwrap().split_once('=').unwrap();
        let mut c = ResponseCookie {
            name: name.into(),
            value: value.into(),
            domain: None,
            path: None,
            expires: None,
            expires_at_ms: None,
            max_age_secs: None,
            secure: false,
            http_only: false,
            same_site: None,
            raw: raw.into(),
            parse_error: None,
        };
        for p in parts {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            match k.to_ascii_lowercase().as_str() {
                "domain" => c.domain = Some(v.into()),
                "path" => c.path = Some(v.into()),
                "max-age" => c.max_age_secs = v.parse().ok(),
                "secure" => c.secure = true,
                _ => {}
            }
        }
        c
    }
    fn u(s: &str) -> url::Url {
        url::Url::parse(s).unwrap()
    }
    fn stored(d: JarDecision) -> JarCookie {
        match d {
            JarDecision::Store(c) => c,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn host_only_and_domain_cookies() {
        let a = stored(accept(&rc("a=1"), &u("https://api.loja.com/v1/pedidos"), 0));
        assert!(a.host_only && a.domain == "api.loja.com" && a.path == "/v1");
        assert!(matches(&a, &u("https://api.loja.com/v1/x"), 0));
        assert!(!matches(&a, &u("https://www.api.loja.com/v1/x"), 0), "host-only");
        assert!(!matches(&a, &u("https://api.loja.com/v10"), 0), "caminho por segmento");

        let b = stored(accept(&rc("b=2; Domain=.Loja.com; Path=/"), &u("https://api.loja.com/"), 0));
        assert!(!b.host_only && b.domain == "loja.com");
        assert!(matches(&b, &u("http://www.loja.com/qualquer"), 0));
        assert!(!matches(&b, &u("https://outraloja.com/"), 0));
    }

    #[test]
    fn rejections_and_deletions() {
        assert!(matches!(accept(&rc("a=1; Domain=outro.com"), &u("https://api.loja.com/"), 0), JarDecision::Reject(_)));
        assert!(matches!(accept(&rc("a=1; Domain=com"), &u("https://loja.com/"), 0), JarDecision::Reject(_)));
        assert!(matches!(accept(&rc("a=1; Secure"), &u("http://loja.com/"), 0), JarDecision::Reject(_)));
        assert_eq!(
            accept(&rc("a=; Max-Age=0; Path=/"), &u("https://loja.com/x"), 0),
            JarDecision::Delete { name: "a".into(), domain: "loja.com".into(), path: "/".into() }
        );
        let mut expired = rc("a=1");
        expired.expires_at_ms = Some(500);
        assert!(matches!(accept(&expired, &u("https://loja.com/"), 1000), JarDecision::Delete { .. }));
    }

    #[test]
    fn expiry_secure_and_order() {
        let s = stored(accept(&rc("s=1; Max-Age=10; Secure; Path=/"), &u("https://h.com/a/b"), 1_000));
        assert_eq!(s.expires_at, Some(11_000));
        assert!(matches(&s, &u("https://h.com/"), 5_000));
        assert!(!matches(&s, &u("https://h.com/"), 11_000), "expirou");
        assert!(!matches(&s, &u("http://h.com/"), 5_000), "Secure só em https");
        let deep = stored(accept(&rc("d=1; Path=/a/b"), &u("https://h.com/a/b"), 0));
        let all = [s.clone(), deep.clone()];
        let sel = select(&all, &u("https://h.com/a/b/c"), 5_000);
        assert_eq!(sel.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), ["d", "s"]);
    }

    #[test]
    fn ip_hosts_and_default_path() {
        assert!(!domain_matches("1.2.3.4", "2.3.4"));
        assert_eq!(default_path("/"), "/");
        assert_eq!(default_path("/a"), "/");
        assert_eq!(default_path("/a/b/"), "/a/b");
        assert!(path_matches("/", "/qualquer") && path_matches("/a/", "/a/b") && !path_matches("/a", "/ab"));
    }
}
