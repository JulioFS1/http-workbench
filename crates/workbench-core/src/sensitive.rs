//! Localização dos valores sensíveis de uma requisição.
//!
//! A camada de armazenamento usa [`sensitive_fields`] para tirar credenciais do
//! modelo antes de gravá-lo (elas vão para o cofre) e para devolvê-las ao carregar.
//! Cada campo tem um caminho estável (ex.: `headers[2].value`), derivado da
//! própria estrutura da requisição.
//!
//! São considerados sensíveis: todos os [`crate::Secret`], valores de headers
//! sensíveis ([`crate::is_sensitive_header`]), valores de cookies, parâmetros de
//! URL e campos de formulário com nome de credencial ([`is_sensitive_param`]), os
//! headers e parâmetros da autenticação personalizada e a senha embutida na URL
//! (`https://usuario:senha@host`). Credenciais digitadas no meio de um corpo livre
//! (JSON, XML, texto) não são detectáveis com segurança: o caminho indicado é usar
//! uma variável secreta.

use crate::{Auth, Body, ClientIdentity, HttpRequest, MultipartValue, ProxyMode};

/// Um valor sensível dentro de uma requisição.
pub struct SensitiveField<'a> {
    pub path: String,
    pub value: &'a mut String,
}

/// Nomes de parâmetros (query e formulário) que costumam carregar credenciais.
pub fn is_sensitive_param(name: &str) -> bool {
    let n = name.trim().to_ascii_lowercase().replace('-', "_");
    const EXACT: &[&str] = &[
        "token", "access_token", "refresh_token", "id_token", "api_key", "apikey", "key", "secret", "client_secret",
        "password", "passwd", "pwd", "senha", "sig", "signature", "auth", "session", "sessionid", "code",
    ];
    EXACT.contains(&n.as_str())
        || n.ends_with("_token")
        || n.ends_with("_secret")
        || n.ends_with("_password")
        || n.ends_with("_key") && !n.ends_with("public_key")
}

/// Todos os campos sensíveis de `req`, na ordem da estrutura.
pub fn sensitive_fields(req: &mut HttpRequest) -> Vec<SensitiveField<'_>> {
    let mut out = Vec::new();
    let HttpRequest { query, headers, auth, cookies, body, settings, .. } = req;
    for (i, q) in query.iter_mut().enumerate() {
        if is_sensitive_param(&q.name)
            && let Some(v) = q.value.as_mut() {
                out.push(SensitiveField { path: format!("query[{i}].value"), value: v });
            }
    }
    for (i, h) in headers.iter_mut().enumerate() {
        if crate::is_sensitive_header(&h.name) {
            out.push(SensitiveField { path: format!("headers[{i}].value"), value: &mut h.value });
        }
    }
    match auth {
        Auth::None => {}
        Auth::OAuth2(cfg) => {
            out.push(SensitiveField { path: "auth.client_secret".into(), value: cfg.client_secret.expose_mut() });
            out.push(SensitiveField { path: "auth.access_token".into(), value: cfg.access_token.expose_mut() });
            out.push(SensitiveField { path: "auth.refresh_token".into(), value: cfg.refresh_token.expose_mut() });
            for (i, f) in cfg.extra_params.iter_mut().enumerate() {
                if is_sensitive_param(&f.name) {
                    out.push(SensitiveField { path: format!("auth.extra_params[{i}].value"), value: &mut f.value });
                }
            }
        }
        Auth::Basic { password, .. } | Auth::Digest { password, .. } => {
            out.push(SensitiveField { path: "auth.password".into(), value: password.expose_mut() })
        }
        Auth::Bearer { token, .. } => out.push(SensitiveField { path: "auth.token".into(), value: token.expose_mut() }),
        Auth::ApiKey { value, .. } => out.push(SensitiveField { path: "auth.value".into(), value: value.expose_mut() }),
        Auth::Custom { headers, query } => {
            for (i, h) in headers.iter_mut().enumerate() {
                out.push(SensitiveField { path: format!("auth.headers[{i}].value"), value: &mut h.value });
            }
            for (i, q) in query.iter_mut().enumerate() {
                if let Some(v) = q.value.as_mut() {
                    out.push(SensitiveField { path: format!("auth.query[{i}].value"), value: v });
                }
            }
        }
    }
    for (i, c) in cookies.iter_mut().enumerate() {
        out.push(SensitiveField { path: format!("cookies[{i}].value"), value: &mut c.value });
    }
    match body {
        Body::FormUrlEncoded { fields } => {
            for (i, f) in fields.iter_mut().enumerate() {
                if is_sensitive_param(&f.name) {
                    out.push(SensitiveField { path: format!("body.fields[{i}].value"), value: &mut f.value });
                }
            }
        }
        Body::Multipart { fields } => {
            for (i, f) in fields.iter_mut().enumerate() {
                if let (true, MultipartValue::Text { value, .. }) = (is_sensitive_param(&f.name), &mut f.value) {
                    out.push(SensitiveField { path: format!("body.fields[{i}].value"), value });
                }
            }
        }
        _ => {}
    }
    if let ProxyMode::Custom(p) = &mut settings.proxy
        && let Some(a) = p.auth.as_mut() {
            out.push(SensitiveField { path: "settings.proxy.password".into(), value: a.password.expose_mut() });
        }
    if let Some(ClientIdentity::Pkcs12 { password, .. }) = &mut settings.tls.client_identity {
        out.push(SensitiveField { path: "settings.tls.pkcs12_password".into(), value: password.expose_mut() });
    }
    out
}

/// Retira a senha embutida na URL (`esquema://usuario:senha@host`), devolvendo-a.
/// A URL fica `esquema://usuario@host`.
pub fn take_url_password(url: &mut String) -> Option<String> {
    let (start, end) = url_password_range(url)?;
    let password = url[start..end].to_string();
    url.replace_range(start - 1..end, "");
    Some(password)
}

/// Devolve a senha retirada por [`take_url_password`].
pub fn restore_url_password(url: &mut String, password: &str) {
    let Some(scheme_end) = url.find("://").map(|i| i + 3) else { return };
    let authority_end = url[scheme_end..].find(['/', '?', '#']).map(|i| scheme_end + i).unwrap_or(url.len());
    if let Some(at) = url[scheme_end..authority_end].rfind('@') {
        let at = scheme_end + at;
        if !url[scheme_end..at].contains(':') {
            url.insert_str(at, &format!(":{password}"));
        }
    }
}

fn url_password_range(url: &str) -> Option<(usize, usize)> {
    let scheme_end = url.find("://")? + 3;
    let authority_end = url[scheme_end..].find(['/', '?', '#']).map(|i| scheme_end + i).unwrap_or(url.len());
    let at = scheme_end + url[scheme_end..authority_end].rfind('@')?;
    let colon = scheme_end + url[scheme_end..at].find(':')?;
    Some((colon + 1, at))
}

/// `true` se o valor não contém credencial própria: só referências a variáveis
/// (`{{token}}`), opcionalmente precedidas de um esquema (`Bearer {{token}}`).
/// Esses valores podem ser gravados como estão.
pub fn is_template_only(value: &str) -> bool {
    let mut rest = String::new();
    let mut s = value;
    let mut had_var = false;
    while let Some(open) = s.find("{{") {
        rest.push_str(&s[..open]);
        match s[open + 2..].find("}}") {
            Some(close) => {
                had_var = true;
                s = &s[open + 2 + close + 2..];
            }
            None => {
                rest.push_str(&s[open..]);
                s = "";
            }
        }
    }
    rest.push_str(s);
    let rest = rest.trim();
    had_var && (rest.is_empty() || ["bearer", "basic", "token", "digest"].contains(&rest.to_ascii_lowercase().as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{FormField, Header, Method, ProxyAuth, ProxyConfig, QueryParam, RequestCookie, Secret};

    fn sample() -> HttpRequest {
        let mut r = HttpRequest::new(Method::Post, "https://u:pw@h/p?access_token=abc&page=2");
        r.headers.push(Header::new("Accept", "*/*"));
        r.headers.push(Header::new("Authorization", "Bearer xyz"));
        r.auth = Auth::Basic { username: "u".into(), password: Secret::new("s3nha") };
        r.cookies.push(RequestCookie::new("sid", "c00kie"));
        r.body = Body::FormUrlEncoded { fields: vec![FormField::new("user", "a"), FormField::new("password", "p")] };
        r.settings.proxy = ProxyMode::Custom(ProxyConfig {
            auth: Some(ProxyAuth { username: "pu".into(), password: Secret::new("pp") }),
            ..Default::default()
        });
        r
    }

    #[test]
    fn finds_every_credential_with_stable_paths() {
        let mut r = sample();
        let found: Vec<(String, String)> = sensitive_fields(&mut r).into_iter().map(|f| (f.path, f.value.clone())).collect();
        assert_eq!(
            found,
            vec![
                ("query[0].value".into(), "abc".into()),
                ("headers[1].value".into(), "Bearer xyz".into()),
                ("auth.password".into(), "s3nha".into()),
                ("cookies[0].value".into(), "c00kie".into()),
                ("body.fields[1].value".into(), "p".into()),
                ("settings.proxy.password".into(), "pp".into()),
            ]
        );
        assert_eq!(r.query[1], QueryParam::raw("page", Some("2")));
    }

    #[test]
    fn fields_are_mutable_in_place() {
        let mut r = sample();
        for f in sensitive_fields(&mut r) {
            f.value.clear();
        }
        assert_eq!(r.headers[1].value, "");
        assert!(matches!(&r.auth, Auth::Basic { password, .. } if password.is_empty()));
        assert_eq!(r.headers[0].value, "*/*", "não sensível fica");
    }

    #[test]
    fn url_password_roundtrip() {
        let mut u = "https://user:p%40ss@host:8443/x?y=1".to_string();
        assert_eq!(take_url_password(&mut u).as_deref(), Some("p%40ss"));
        assert_eq!(u, "https://user@host:8443/x?y=1");
        restore_url_password(&mut u, "p%40ss");
        assert_eq!(u, "https://user:p%40ss@host:8443/x?y=1");
        let mut plain = "https://host/a@b".to_string();
        assert_eq!(take_url_password(&mut plain), None);
        let mut user_only = "https://user@host/".to_string();
        assert_eq!(take_url_password(&mut user_only), None);
    }

    #[test]
    fn param_names_and_templates() {
        for n in ["token", "API-KEY", "client_secret", "x_auth_token", "senha", "stripe_key"] {
            assert!(is_sensitive_param(n), "{n}");
        }
        for n in ["page", "q", "public_key", "keyword"] {
            assert!(!is_sensitive_param(n), "{n}");
        }
        assert!(is_template_only("{{token}}"));
        assert!(is_template_only("Bearer {{ token }}"));
        assert!(!is_template_only("Bearer abc{{x}}"));
        assert!(!is_template_only("segredo"));
        assert!(!is_template_only("{{abc"));
    }
}
