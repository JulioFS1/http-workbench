//! A estrutura interna única de requisição.

pub mod auth;
pub mod body;
pub mod settings;
pub mod url;

use crate::secret::{mask, mask_header_value};
use crate::{Auth, Body, Header, Method, RequestSettings, is_sensitive_header};
use serde::{Deserialize, Serialize};
use self::url::{QueryParam, join_url, split_url};

pub(crate) fn default_true() -> bool {
    true
}

/// Cookie enviado manualmente.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestCookie {
    pub name: String,
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl RequestCookie {
    pub fn new(name: impl Into<String>, value: impl Into<String>) -> Self {
        Self { name: name.into(), value: value.into(), enabled: true }
    }
}

/// Requisição HTTP completa, independente de interface e de motor.
///
/// É a mesma estrutura usada pelo construtor visual, pelo importador cURL e pelos
/// modelos salvos.
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct HttpRequest {
    pub method: Method,
    /// URL sem a query string (esquema, host, porta, caminho).
    pub url: String,
    pub query: Vec<QueryParam>,
    pub headers: Vec<Header>,
    pub auth: Auth,
    pub cookies: Vec<RequestCookie>,
    pub body: Body,
    pub settings: RequestSettings,
}

/// Requisição resolvida: o que efetivamente será entregue ao motor, já com
/// autenticação, cookies, `Content-Type` e `User-Agent` aplicados.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreparedRequest {
    pub method: Method,
    pub url: String,
    /// Headers na ordem de envio, repetições preservadas.
    pub headers: Vec<Header>,
    /// Nomes de parâmetros de URL que carregam credenciais (mascarados na exibição).
    pub sensitive_query: Vec<String>,
}

impl HttpRequest {
    /// Cria uma requisição a partir de uma URL completa (a query é separada em
    /// parâmetros editáveis).
    pub fn new(method: Method, full_url: &str) -> Self {
        let mut r = Self { method, ..Default::default() };
        r.set_full_url(full_url);
        r
    }

    /// Substitui URL e parâmetros a partir de uma URL completa. O fragmento
    /// (`#...`) é descartado porque não faz parte da requisição HTTP; a validação
    /// avisa se `full_url` tiver um.
    pub fn set_full_url(&mut self, full_url: &str) {
        let s = split_url(full_url);
        self.url = s.base;
        self.query = s.query;
    }

    /// URL com os parâmetros ativos (sem credenciais de autenticação por query).
    pub fn full_url(&self) -> String {
        join_url(&self.url, &self.query)
    }

    pub fn with_header(mut self, name: &str, value: &str) -> Self {
        self.headers.push(Header::new(name, value));
        self
    }

    pub fn with_body(mut self, body: Body) -> Self {
        self.body = body;
        self
    }

    pub fn with_auth(mut self, auth: Auth) -> Self {
        self.auth = auth;
        self
    }

    pub fn has_enabled_header(&self, name: &str) -> bool {
        self.headers.iter().any(|h| h.enabled && h.is(name))
    }

    /// Resolve a requisição no formato que será enviado.
    pub fn prepare(&self) -> PreparedRequest {
        let auth = self.auth.material();
        let url = join_url(&self.url, self.query.iter().chain(auth.query.iter()));

        let mut headers: Vec<Header> = self.headers.iter().filter(|h| h.enabled).cloned().collect();
        headers.extend(auth.headers);

        let cookies: Vec<String> = self
            .cookies
            .iter()
            .filter(|c| c.enabled)
            .map(|c| format!("{}={}", c.name, c.value))
            .collect();
        if !cookies.is_empty() {
            headers.push(Header::new("Cookie", cookies.join("; ")));
        }

        if !self.has_enabled_header("content-type")
            && let Some(ct) = self.body.default_content_type() {
                headers.push(Header::new("Content-Type", ct));
            }
        if let Some(ua) = &self.settings.user_agent
            && !self.has_enabled_header("user-agent") {
                headers.push(Header::new("User-Agent", ua));
            }

        PreparedRequest {
            method: self.method.clone(),
            url,
            headers,
            // Parâmetros da autenticação e os que têm nome de credencial (token,
            // api_key...), os mesmos que vão para o cofre ao salvar.
            sensitive_query: auth
                .query
                .into_iter()
                .map(|q| q.name)
                .chain(self.query.iter().filter(|q| crate::sensitive::is_sensitive_param(&q.name)).map(|q| q.name.clone()))
                .collect(),
        }
    }
}

impl PreparedRequest {
    /// Headers com valores sensíveis mascarados, para exibição.
    pub fn masked_headers(&self) -> Vec<Header> {
        self.headers
            .iter()
            .map(|h| {
                if is_sensitive_header(&h.name) {
                    Header::new(&h.name, mask_header_value(&h.name, &h.value))
                } else {
                    h.clone()
                }
            })
            .collect()
    }

    /// URL com valores de parâmetros de autenticação mascarados.
    pub fn masked_url(&self) -> String {
        mask_query(&self.url, &self.sensitive_query)
    }
}

/// Mascara valores dos parâmetros `names` numa URL completa.
pub fn mask_query(url: &str, names: &[String]) -> String {
    if names.is_empty() {
        return url.to_string();
    }
    let s = split_url(url);
    let masked: Vec<QueryParam> = s
        .query
        .into_iter()
        .map(|mut q| {
            if names.contains(&q.name) {
                q.value = q.value.map(|v| mask(&v));
            }
            q
        })
        .collect();
    join_url(&s.base, &masked)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ApiKeyLocation, Secret};

    #[test]
    fn prepare_applies_auth_cookies_and_content_type() {
        let mut r = HttpRequest::new(Method::Post, "https://api.test/v1?a=1&a=2")
            .with_header("X-Dup", "1")
            .with_header("X-Dup", "2")
            .with_body(Body::Json { content: "{}".into() })
            .with_auth(Auth::Basic { username: "u".into(), password: Secret::new("p") });
        r.headers.push(Header::new("X-Off", "x").disabled());
        r.cookies.push(RequestCookie::new("s", "1"));
        r.cookies.push(RequestCookie::new("t", "2"));

        let p = r.prepare();
        assert_eq!(p.url, "https://api.test/v1?a=1&a=2");
        let names: Vec<_> = p.headers.iter().map(|h| (h.name.as_str(), h.value.as_str())).collect();
        assert_eq!(
            names,
            vec![
                ("X-Dup", "1"),
                ("X-Dup", "2"),
                ("Authorization", "Basic dTpw"),
                ("Cookie", "s=1; t=2"),
                ("Content-Type", "application/json"),
            ]
        );
    }

    #[test]
    fn user_content_type_wins() {
        let r = HttpRequest::new(Method::Post, "http://h/")
            .with_header("content-type", "application/vnd.x+json")
            .with_body(Body::Json { content: "{}".into() });
        let p = r.prepare();
        assert_eq!(p.headers.len(), 1);
        assert_eq!(p.headers[0].value, "application/vnd.x+json");
    }

    #[test]
    fn api_key_in_query_is_masked_for_display() {
        let r = HttpRequest::new(Method::Get, "http://h/x?q=1").with_auth(Auth::ApiKey {
            name: "api_key".into(),
            value: Secret::new("abcdefghijklmnop"),
            location: ApiKeyLocation::Query,
        });
        let p = r.prepare();
        assert_eq!(p.url, "http://h/x?q=1&api_key=abcdefghijklmnop");
        assert_eq!(p.masked_url(), "http://h/x?q=1&api_key=••••••••mnop");
    }

    #[test]
    fn json_roundtrip_of_full_request() {
        let r = HttpRequest::new(Method::Custom("PURGE".into()), "http://h/a?b")
            .with_body(Body::Text { content: "x".into() });
        let json = serde_json::to_string(&r).unwrap();
        let back: HttpRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(r, back);
    }
}
