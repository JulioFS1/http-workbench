//! Variáveis `{{nome}}`.
//!
//! [`resolve`] produz uma cópia da requisição com as variáveis substituídas, usada
//! na validação, na prévia e na execução. A requisição original (o "modelo") nunca
//! é alterada. Valem em: URL, query, headers, autenticação, cookies, corpo (texto,
//! formulários, multipart e caminhos de arquivo) e nas configurações (proxy,
//! exceções de proxy, User-Agent e caminhos de certificados).
//!
//! Regras:
//! - Nome: letras, dígitos, `_`, `-` e `.`; espaços em volta são ignorados
//!   (`{{ token }}` = `{{token}}`).
//! - Valores podem referenciar outras variáveis, até [`MAX_DEPTH`] níveis; ciclos
//!   são erro.
//! - Variável não definida é erro: o texto `{{x}}` nunca é enviado sem aviso.
//! - Em nomes e valores de query, o valor da variável é codificado (espaço, `&`,
//!   `=`, `#`, `+` e caracteres não ASCII), porque a query guarda o texto já
//!   codificado. `%` é mantido, para que valores já codificados funcionem.

use crate::{Auth, Body, ClientIdentity, HttpRequest, MultipartValue, ProxyMode};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Profundidade máxima de variáveis que referenciam variáveis.
pub const MAX_DEPTH: usize = 8;

const QUERY_VALUE: &AsciiSet = &CONTROLS.add(b' ').add(b'"').add(b'#').add(b'&').add(b'+').add(b'<').add(b'=').add(b'>');

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum VariableError {
    /// Variáveis usadas e não definidas no ambiente nem nas globais.
    Undefined { names: Vec<String> },
    /// Uma variável referencia a si mesma, direta ou indiretamente.
    Cycle { name: String },
    /// Encadeamento acima de [`MAX_DEPTH`].
    TooDeep { name: String },
}

impl std::fmt::Display for VariableError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Undefined { names } => {
                let list = names.iter().map(|n| format!("{{{{{n}}}}}")).collect::<Vec<_>>().join(", ");
                write!(f, "Variáveis não definidas no ambiente ativo nem nas globais: {list}.")
            }
            Self::Cycle { name } => write!(f, "A variável {{{{{name}}}}} referencia a si mesma (ciclo)."),
            Self::TooDeep { name } => {
                write!(f, "A variável {{{{{name}}}}} encadeia mais de {MAX_DEPTH} níveis de outras variáveis.")
            }
        }
    }
}

impl std::error::Error for VariableError {}

/// Fonte de valores. Retorna `None` para variável não definida.
pub trait VariableSource {
    fn get(&self, name: &str) -> Option<String>;
}

impl<F: Fn(&str) -> Option<String>> VariableSource for F {
    fn get(&self, name: &str) -> Option<String> {
        self(name)
    }
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c))
}

/// Nomes de variáveis referenciadas em `text`, na ordem.
pub fn references(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    scan(text, |name| {
        out.push(name.to_string());
        None
    });
    out
}

/// Percorre `text` substituindo `{{nome}}` pelo que `f` devolver (ou mantendo o
/// texto quando `f` devolve `None`).
fn scan(text: &str, mut f: impl FnMut(&str) -> Option<String>) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find("{{") {
        out.push_str(&rest[..open]);
        let after = &rest[open + 2..];
        match after.find("}}") {
            Some(close) if valid_name(after[..close].trim()) => {
                let name = after[..close].trim();
                match f(name) {
                    Some(v) => out.push_str(&v),
                    None => out.push_str(&rest[open..open + 2 + close + 2]),
                }
                rest = &after[close + 2..];
            }
            _ => {
                out.push_str("{{");
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

struct Resolver<'a> {
    source: &'a dyn VariableSource,
    missing: BTreeSet<String>,
    error: Option<VariableError>,
}

impl Resolver<'_> {
    fn text(&mut self, text: &str, stack: &mut Vec<String>) -> String {
        if !text.contains("{{") {
            return text.to_string();
        }
        scan(text, |name| {
            if self.error.is_some() {
                return None;
            }
            if stack.iter().any(|s| s == name) {
                self.error = Some(VariableError::Cycle { name: name.to_string() });
                return None;
            }
            if stack.len() >= MAX_DEPTH {
                self.error = Some(VariableError::TooDeep { name: name.to_string() });
                return None;
            }
            match self.source.get(name) {
                Some(v) => {
                    stack.push(name.to_string());
                    let r = self.text(&v, stack);
                    stack.pop();
                    Some(r)
                }
                None => {
                    self.missing.insert(name.to_string());
                    None
                }
            }
        })
    }

    fn apply(&mut self, s: &mut String) {
        *s = self.text(s, &mut Vec::new());
    }

    /// Em query, o valor de cada variável é codificado.
    fn apply_query(&mut self, s: &mut String) {
        if !s.contains("{{") {
            return;
        }
        let src = self.source;
        let resolved = scan(s, |name| {
            let mut stack = vec![];
            let raw = src.get(name);
            match raw {
                Some(v) => {
                    stack.push(name.to_string());
                    let r = self.text(&v, &mut stack);
                    Some(utf8_percent_encode(&r, QUERY_VALUE).to_string())
                }
                None => {
                    self.missing.insert(name.to_string());
                    None
                }
            }
        });
        *s = resolved;
    }

    fn apply_path(&mut self, p: &mut std::path::PathBuf) {
        if let Some(s) = p.to_str().filter(|s| s.contains("{{")) {
            let mut s = s.to_string();
            self.apply(&mut s);
            *p = s.into();
        }
    }
}

/// Resolve as variáveis de `req`, devolvendo uma cópia.
pub fn resolve(req: &HttpRequest, source: &dyn VariableSource) -> Result<HttpRequest, VariableError> {
    let mut r = req.clone();
    let mut v = Resolver { source, missing: BTreeSet::new(), error: None };
    v.apply(&mut r.url);
    for q in &mut r.query {
        v.apply_query(&mut q.name);
        if let Some(val) = q.value.as_mut() {
            v.apply_query(val);
        }
    }
    for h in &mut r.headers {
        v.apply(&mut h.name);
        v.apply(&mut h.value);
    }
    match &mut r.auth {
        Auth::None => {}
        Auth::OAuth2(cfg) => {
            for f in [&mut cfg.token_url, &mut cfg.authorization_url, &mut cfg.client_id, &mut cfg.scope] {
                v.apply(f);
            }
            v.apply(cfg.client_secret.expose_mut());
            v.apply(cfg.access_token.expose_mut());
            for f in &mut cfg.extra_params {
                v.apply(&mut f.name);
                v.apply(&mut f.value);
            }
        }
        Auth::Basic { username, password } | Auth::Digest { username, password } => {
            v.apply(username);
            v.apply(password.expose_mut());
        }
        Auth::Bearer { token, prefix } => {
            v.apply(token.expose_mut());
            if let Some(p) = prefix {
                v.apply(p);
            }
        }
        Auth::ApiKey { name, value, .. } => {
            v.apply(name);
            v.apply(value.expose_mut());
        }
        Auth::Custom { headers, query } => {
            for h in headers {
                v.apply(&mut h.name);
                v.apply(&mut h.value);
            }
            for q in query {
                v.apply_query(&mut q.name);
                if let Some(val) = q.value.as_mut() {
                    v.apply_query(val);
                }
            }
        }
    }
    for c in &mut r.cookies {
        v.apply(&mut c.name);
        v.apply(&mut c.value);
    }
    match &mut r.body {
        Body::None => {}
        Body::Raw { content, content_type } => {
            v.apply(content);
            if let Some(ct) = content_type {
                v.apply(ct);
            }
        }
        Body::Json { content } | Body::Xml { content } | Body::Text { content } | Body::Html { content } => v.apply(content),
        Body::FormUrlEncoded { fields } => {
            for f in fields {
                v.apply(&mut f.name);
                v.apply(&mut f.value);
            }
        }
        Body::Multipart { fields } => {
            for f in fields {
                v.apply(&mut f.name);
                match &mut f.value {
                    MultipartValue::Text { value, content_type } => {
                        v.apply(value);
                        if let Some(ct) = content_type {
                            v.apply(ct);
                        }
                    }
                    MultipartValue::File { path, file_name, content_type } => {
                        v.apply_path(path);
                        if let Some(n) = file_name {
                            v.apply(n);
                        }
                        if let Some(ct) = content_type {
                            v.apply(ct);
                        }
                    }
                }
            }
        }
        Body::Binary { path, content_type } => {
            v.apply_path(path);
            if let Some(ct) = content_type {
                v.apply(ct);
            }
        }
    }
    let s = &mut r.settings;
    if let Some(ua) = s.user_agent.as_mut() {
        v.apply(ua);
    }
    if let ProxyMode::Custom(p) = &mut s.proxy {
        for u in [p.http.as_mut(), p.https.as_mut(), p.no_proxy.as_mut()].into_iter().flatten() {
            v.apply(u);
        }
        if let Some(a) = p.auth.as_mut() {
            v.apply(&mut a.username);
            v.apply(a.password.expose_mut());
        }
    }
    for ca in &mut s.tls.extra_ca_certs {
        v.apply_path(ca);
    }
    match &mut s.tls.client_identity {
        Some(ClientIdentity::Pem { cert_path, key_path }) => {
            v.apply_path(cert_path);
            if let Some(k) = key_path {
                v.apply_path(k);
            }
        }
        Some(ClientIdentity::Pkcs12 { path, password }) => {
            v.apply_path(path);
            v.apply(password.expose_mut());
        }
        None => {}
    }
    if let Some(e) = v.error {
        return Err(e);
    }
    if !v.missing.is_empty() {
        return Err(VariableError::Undefined { names: v.missing.into_iter().collect() });
    }
    Ok(r)
}

/// Nomes de todas as variáveis usadas em `req` (sem repetição, em ordem alfabética).
pub fn used_variables(req: &HttpRequest) -> Vec<String> {
    let names = std::cell::RefCell::new(BTreeSet::new());
    let collect = |n: &str| -> Option<String> {
        names.borrow_mut().insert(n.to_string());
        Some(String::new())
    };
    // Resolve contra uma fonte que registra os nomes e responde vazio.
    let _ = resolve(req, &collect);
    names.into_inner().into_iter().collect()
}

/// Resolve as variáveis e valida o resultado. Se a resolução falhar, o relatório
/// traz o erro de variável (que bloqueia o envio) junto com a validação do resto.
pub fn resolve_and_validate(
    req: &HttpRequest,
    source: &dyn VariableSource,
) -> (Result<HttpRequest, VariableError>, crate::ValidationReport) {
    match resolve(req, source) {
        Ok(r) => {
            let report = crate::validation::validate(&r);
            (Ok(r), report)
        }
        Err(e) => {
            let mut report = crate::validation::validate(req);
            report.issues.retain(|i| i.code != crate::IssueCode::UnresolvedVariable);
            report.issues.insert(
                0,
                crate::Issue {
                    severity: crate::Severity::Error,
                    code: crate::IssueCode::UnresolvedVariable,
                    field: "variables".into(),
                    message: e.to_string(),
                },
            );
            (Err(e), report)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Header, Method, RequestCookie, Secret};
    use std::collections::HashMap;

    fn vars(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect()
    }

    fn src(m: &HashMap<String, String>) -> impl Fn(&str) -> Option<String> + '_ {
        move |n: &str| m.get(n).cloned()
    }

    #[test]
    fn resolves_everywhere() {
        let m = vars(&[("base", "https://api.exemplo.com"), ("id", "42"), ("token", "t0k"), ("q", "a b&c"), ("nome", "João")]);
        let mut r = HttpRequest::new(Method::Get, "{{base}}/clientes/{{ id }}?busca={{q}}&x=1");
        r.headers.push(Header::new("X-Id", "{{id}}"));
        r.auth = Auth::Bearer { token: Secret::new("{{token}}"), prefix: None };
        r.cookies.push(RequestCookie::new("c", "{{id}}"));
        r.body = Body::Json { content: r#"{"nome":"{{nome}}"}"#.into() };
        let out = resolve(&r, &src(&m)).unwrap();
        assert_eq!(out.url, "https://api.exemplo.com/clientes/42");
        assert_eq!(out.query[0].value.as_deref(), Some("a%20b%26c"), "valor codificado na query");
        assert_eq!(out.query[1].value.as_deref(), Some("1"));
        assert_eq!(out.headers[0].value, "42");
        assert!(matches!(&out.auth, Auth::Bearer { token, .. } if token.expose() == "t0k"));
        assert_eq!(out.cookies[0].value, "42");
        assert_eq!(out.body, Body::Json { content: r#"{"nome":"João"}"#.into() });
        assert_eq!(r.url, "{{base}}/clientes/{{ id }}", "o original não muda");
    }

    #[test]
    fn nested_cycles_and_missing() {
        let m = vars(&[("host", "h.com"), ("base", "https://{{host}}"), ("a", "{{b}}"), ("b", "{{a}}")]);
        let out = resolve(&HttpRequest::new(Method::Get, "{{base}}/x"), &src(&m)).unwrap();
        assert_eq!(out.url, "https://h.com/x");
        assert_eq!(resolve(&HttpRequest::new(Method::Get, "{{a}}"), &src(&m)), Err(VariableError::Cycle { name: "a".into() }));
        let e = resolve(&HttpRequest::new(Method::Get, "https://{{zz}}/{{yy}}/{{zz}}"), &src(&m)).unwrap_err();
        assert_eq!(e, VariableError::Undefined { names: vec!["yy".into(), "zz".into()] });
        assert_eq!(e.to_string(), "Variáveis não definidas no ambiente ativo nem nas globais: {{yy}}, {{zz}}.");
    }

    #[test]
    fn non_variables_are_left_alone() {
        let m = vars(&[]);
        let mut r = HttpRequest::new(Method::Post, "https://h/");
        r.body = Body::Text { content: "{{ não é nome! }} e {{ e }x e {{".into() };
        let out = resolve(&r, &src(&m)).unwrap();
        assert_eq!(out.body, r.body);
        assert_eq!(references("a {{x}} {{ y.z }} {{bad name}}"), vec!["x", "y.z"]);
    }

    #[test]
    fn deep_chain_is_limited() {
        let mut m = HashMap::new();
        for i in 0..20 {
            m.insert(format!("v{i}"), format!("{{{{v{}}}}}", i + 1));
        }
        m.insert("v20".into(), "fim".into());
        assert!(matches!(resolve(&HttpRequest::new(Method::Get, "{{v0}}"), &src(&m)), Err(VariableError::TooDeep { .. })));
    }

    #[test]
    fn resolve_and_validate_reports_missing() {
        let m = vars(&[("base", "https://h")]);
        let (ok, rep) = resolve_and_validate(&HttpRequest::new(Method::Get, "{{base}}/x"), &src(&m));
        assert_eq!(ok.unwrap().url, "https://h/x");
        assert!(!rep.has_errors());
        let (err, rep) = resolve_and_validate(&HttpRequest::new(Method::Get, "{{base}}/{{id}}"), &src(&m));
        assert!(err.is_err());
        assert!(rep.has_errors());
        assert_eq!(rep.issues[0].field, "variables");
        assert!(rep.issues[0].message.contains("{{id}}"));
        assert_eq!(rep.issues.iter().filter(|i| i.code == crate::IssueCode::UnresolvedVariable).count(), 1);
    }

    #[test]
    fn lists_used_variables() {
        let mut r = HttpRequest::new(Method::Get, "{{base}}/x?k={{key}}");
        r.headers.push(Header::new("A", "{{token}} {{base}}"));
        assert_eq!(used_variables(&r), vec!["base", "key", "token"]);
    }
}
