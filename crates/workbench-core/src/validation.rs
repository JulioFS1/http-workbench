//! Validação de requisições.
//!
//! Erros impedem a execução; avisos informam particularidades de protocolo ou de
//! segurança sem bloquear nada e sem alterar a configuração do usuário (regra 6).

use crate::request::settings::{ClientIdentity, HttpVersionPref, ProxyMode};
use crate::{Body, HttpRequest, Method};
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueCode {
    UrlEmpty,
    UrlInvalid,
    UnsupportedScheme,
    UnresolvedVariable,
    FragmentIgnored,
    MethodInvalid,
    MethodCaseDiffers,
    ConnectMethod,
    HeaderNameInvalid,
    HeaderValueInvalid,
    ManagedHeader,
    HopByHopHeaderOnHttp2,
    DuplicateAuthorization,
    DuplicateCookieHeader,
    MultipartContentTypeOverride,
    BodyIgnoredBySemantics,
    BodyForbiddenOnTrace,
    BodyOnHead,
    InvalidJson,
    InvalidXml,
    FileNotFound,
    Http3Unsupported,
    ProxyUrlInvalid,
    TlsVerificationDisabled,
    NoTimeout,
    RetryNonIdempotent,
    OAuth2TokenMissing,
    OAuth2TokenExpired,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub severity: Severity,
    pub code: IssueCode,
    /// Campo relacionado (ex.: `url`, `headers[2]`, `body`, `settings.tls`).
    pub field: String,
    pub message: String,
}

#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct ValidationReport {
    pub issues: Vec<Issue>,
}

impl ValidationReport {
    pub fn has_errors(&self) -> bool {
        self.issues.iter().any(|i| i.severity == Severity::Error)
    }

    pub fn errors(&self) -> impl Iterator<Item = &Issue> {
        self.issues.iter().filter(|i| i.severity == Severity::Error)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Issue> {
        self.issues.iter().filter(|i| i.severity == Severity::Warning)
    }

    pub fn contains(&self, code: IssueCode) -> bool {
        self.issues.iter().any(|i| i.code == code)
    }

    fn push(&mut self, severity: Severity, code: IssueCode, field: impl Into<String>, message: impl Into<String>) {
        self.issues.push(Issue { severity, code, field: field.into(), message: message.into() });
    }

    fn error(&mut self, code: IssueCode, field: impl Into<String>, message: impl Into<String>) {
        self.push(Severity::Error, code, field, message);
    }

    fn warn(&mut self, code: IssueCode, field: impl Into<String>, message: impl Into<String>) {
        self.push(Severity::Warning, code, field, message);
    }
}

/// Headers que o motor HTTP calcula sozinho; defini-los manualmente pode gerar
/// conflito.
const MANAGED_HEADERS: &[&str] = &["host", "content-length", "transfer-encoding"];
/// Headers proibidos em HTTP/2 (RFC 9113 §8.2.2).
const HOP_BY_HOP: &[&str] = &["connection", "keep-alive", "proxy-connection", "transfer-encoding", "upgrade"];

/// Valida a requisição. Verifica também a existência dos arquivos referenciados.
pub fn validate(req: &HttpRequest) -> ValidationReport {
    let mut r = ValidationReport::default();
    validate_url(req, &mut r);
    validate_method(req, &mut r);
    validate_headers(req, &mut r);
    validate_body(req, &mut r);
    validate_settings(req, &mut r);
    validate_auth(req, &mut r);
    r
}

fn validate_auth(req: &HttpRequest, r: &mut ValidationReport) {
    if let crate::Auth::OAuth2(cfg) = &req.auth {
        if cfg.access_token.is_empty() {
            r.warn(
                IssueCode::OAuth2TokenMissing,
                "auth",
                "Nenhum token OAuth 2.0 obtido: use \"Obter token\" na aba Auth. Sem ele, a requisição vai sem Authorization.",
            );
        } else if let Some(exp) = cfg.expires_at {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if exp <= now {
                r.warn(
                    IssueCode::OAuth2TokenExpired,
                    "auth",
                    if cfg.refresh_token.is_empty() {
                        "O token OAuth 2.0 expirou. Obtenha um novo na aba Auth."
                    } else {
                        "O token OAuth 2.0 expirou. Use \"Renovar token\" na aba Auth."
                    },
                );
            }
        }
    }
}

fn validate_url(req: &HttpRequest, r: &mut ValidationReport) {
    if req.url.trim().is_empty() {
        r.error(IssueCode::UrlEmpty, "url", "Informe a URL da requisição.");
        return;
    }
    let full = req.prepare().url;
    if full.contains("{{") {
        r.error(
            IssueCode::UnresolvedVariable,
            "url",
            "A URL contém variáveis ({{...}}) não resolvidas. Selecione um ambiente que as defina.",
        );
        return;
    }
    if req.url.contains('#') {
        r.warn(
            IssueCode::FragmentIgnored,
            "url",
            "O fragmento (#...) não é enviado ao servidor em requisições HTTP.",
        );
    }
    match url::Url::parse(&full) {
        Ok(u) if matches!(u.scheme(), "http" | "https") => {
            if u.host_str().is_none_or(str::is_empty) {
                r.error(IssueCode::UrlInvalid, "url", "A URL não possui host.");
            }
        }
        Ok(u) => r.error(
            IssueCode::UnsupportedScheme,
            "url",
            format!("Esquema '{}' não suportado. Use http:// ou https://.", u.scheme()),
        ),
        Err(url::ParseError::RelativeUrlWithoutBase) => r.error(
            IssueCode::UrlInvalid,
            "url",
            "A URL precisa incluir o esquema (http:// ou https://).",
        ),
        Err(e) => r.error(IssueCode::UrlInvalid, "url", format!("URL inválida: {e}.")),
    }
}

fn validate_method(req: &HttpRequest, r: &mut ValidationReport) {
    match &req.method {
        Method::Custom(m) => {
            if !Method::is_valid_token(m) {
                r.error(
                    IssueCode::MethodInvalid,
                    "method",
                    format!("'{m}' não é um nome de método HTTP válido (use apenas letras, dígitos e !#$%&'*+-.^_`|~, sem espaços)."),
                );
            } else if Method::STANDARD.iter().any(|s| s.as_str().eq_ignore_ascii_case(m)) {
                r.warn(
                    IssueCode::MethodCaseDiffers,
                    "method",
                    format!("Métodos HTTP diferenciam maiúsculas: '{m}' será enviado exatamente assim e não equivale a '{}'.", m.to_ascii_uppercase()),
                );
            }
        }
        Method::Connect => r.warn(
            IssueCode::ConnectMethod,
            "method",
            "CONNECT serve para abrir túneis via proxy. O motor envia a requisição, mas não abre um túnel utilizável nem trata a conexão resultante; a resposta pode não ser interpretada como numa requisição comum.",
        ),
        _ => {}
    }
}

fn validate_headers(req: &HttpRequest, r: &mut ValidationReport) {
    for (i, h) in req.headers.iter().enumerate().filter(|(_, h)| h.enabled) {
        let field = format!("headers[{i}]");
        if !h.has_valid_name() {
            r.error(IssueCode::HeaderNameInvalid, &field, format!("Nome de header inválido: '{}'.", h.name));
        }
        if !h.has_valid_value() {
            r.error(
                IssueCode::HeaderValueInvalid,
                &field,
                format!("O valor do header '{}' contém quebra de linha ou caractere nulo.", h.name),
            );
        }
        let lower = h.name.trim().to_ascii_lowercase();
        if MANAGED_HEADERS.contains(&lower.as_str()) {
            r.warn(
                IssueCode::ManagedHeader,
                &field,
                format!("'{}' normalmente é calculado pelo motor HTTP. O valor manual será enviado, mas pode conflitar com o corpo real e gerar erro no servidor ou no motor.", h.name),
            );
        }
        if req.settings.http_version == HttpVersionPref::Http2Only && HOP_BY_HOP.contains(&lower.as_str()) {
            r.warn(
                IssueCode::HopByHopHeaderOnHttp2,
                &field,
                format!("'{}' é proibido em HTTP/2 (RFC 9113 §8.2.2); o motor pode rejeitar a requisição.", h.name),
            );
        }
    }
    for (i, h) in req.auth_material_headers().iter().enumerate() {
        if !h.has_valid_name() || !h.has_valid_value() {
            r.error(IssueCode::HeaderValueInvalid, format!("auth[{i}]"), format!("Header de autenticação inválido: '{}'.", h.name));
        }
    }

    let prepared = req.prepare();
    let count = |name: &str| prepared.headers.iter().filter(|h| h.is(name)).count();
    if count("authorization") > 1 {
        r.warn(
            IssueCode::DuplicateAuthorization,
            "auth",
            "Há mais de um header Authorization (manual e da aba Auth). Ambos serão enviados.",
        );
    }
    if count("cookie") > 1 {
        r.warn(
            IssueCode::DuplicateCookieHeader,
            "cookies",
            "Há um header Cookie manual e cookies na aba Cookies; serão enviados dois headers Cookie, o que alguns servidores rejeitam em HTTP/1.1.",
        );
    }
    if matches!(req.body, Body::Multipart { .. }) && req.has_enabled_header("content-type") {
        r.warn(
            IssueCode::MultipartContentTypeOverride,
            "headers",
            "Um Content-Type manual em multipart substitui o gerado pelo motor; sem o parâmetro boundary correto, o servidor não conseguirá ler o corpo.",
        );
    }
}

fn validate_body(req: &HttpRequest, r: &mut ValidationReport) {
    if !req.body.is_none() {
        match &req.method {
            Method::Trace => r.warn(
                IssueCode::BodyForbiddenOnTrace,
                "body",
                "A RFC 9110 proíbe corpo em TRACE. O corpo será enviado, mas servidores e proxies podem rejeitar a requisição.",
            ),
            Method::Head => r.warn(
                IssueCode::BodyOnHead,
                "body",
                "HEAD com corpo não tem semântica definida; o corpo será enviado, mas a resposta nunca terá corpo.",
            ),
            Method::Get | Method::Delete | Method::Options => r.warn(
                IssueCode::BodyIgnoredBySemantics,
                "body",
                format!("Corpo em {} não tem semântica definida (RFC 9110); será enviado, mas muitos servidores e proxies o ignoram ou rejeitam.", req.method),
            ),
            _ => {}
        }
    }

    match &req.body {
        Body::Json { content } if !content.trim().is_empty() => {
            if let Err(e) = serde_json::from_str::<serde_json::Value>(content) {
                r.warn(IssueCode::InvalidJson, "body", format!("JSON inválido (linha {}, coluna {}): {e}. O conteúdo será enviado como está.", e.line(), e.column()));
            }
        }
        Body::Xml { content } if !content.trim().is_empty() => {
            if let Err(e) = check_xml(content) {
                r.warn(IssueCode::InvalidXml, "body", format!("XML inválido: {e}. O conteúdo será enviado como está."));
            }
        }
        _ => {}
    }

    for path in req.body.file_paths() {
        if !path.is_file() {
            r.error(IssueCode::FileNotFound, "body", format!("Arquivo não encontrado ou não é um arquivo comum: {}", path.display()));
        }
    }
}

/// Verifica se o XML é bem-formado.
pub fn check_xml(content: &str) -> Result<(), String> {
    use quick_xml::events::Event;
    let mut reader = quick_xml::Reader::from_str(content);
    reader.config_mut().check_end_names = true;
    let mut depth: i64 = 0;
    let mut roots = 0;
    loop {
        match reader.read_event() {
            Ok(Event::Start(_)) => {
                if depth == 0 {
                    roots += 1;
                }
                depth += 1;
            }
            Ok(Event::End(_)) => depth -= 1,
            Ok(Event::Empty(_)) if depth == 0 => roots += 1,
            Ok(Event::Text(t)) if depth == 0 && !t.as_ref().trim().is_empty() => {
                return Err(format!("texto fora do elemento raiz na posição {}", reader.buffer_position()));
            }
            Ok(Event::Eof) => break,
            Ok(_) => {}
            Err(e) => return Err(format!("{e} (posição {})", reader.error_position())),
        }
    }
    if depth != 0 {
        return Err("elementos não fechados".into());
    }
    if roots != 1 {
        return Err(format!("o documento deve ter exatamente um elemento raiz (encontrados {roots})"));
    }
    Ok(())
}

fn validate_settings(req: &HttpRequest, r: &mut ValidationReport) {
    let s = &req.settings;
    if s.http_version == HttpVersionPref::Http3 {
        r.error(
            IssueCode::Http3Unsupported,
            "settings.http_version",
            "HTTP/3 ainda não é suportado de forma estável pelo motor HTTP (reqwest). Use Automático, HTTP/1.1 ou HTTP/2.",
        );
    }
    if !s.tls.verify {
        r.warn(
            IssueCode::TlsVerificationDisabled,
            "settings.tls",
            "A validação de certificados TLS está desativada: a conexão pode ser interceptada sem aviso. Use apenas em ambientes de teste.",
        );
    }
    for ca in &s.tls.extra_ca_certs {
        if !ca.is_file() {
            r.error(IssueCode::FileNotFound, "settings.tls", format!("Certificado de CA não encontrado: {}", ca.display()));
        }
    }
    match &s.tls.client_identity {
        Some(ClientIdentity::Pem { cert_path, key_path }) => {
            for p in std::iter::once(cert_path).chain(key_path.iter()) {
                if !p.is_file() {
                    r.error(IssueCode::FileNotFound, "settings.tls", format!("Arquivo do certificado de cliente não encontrado: {}", p.display()));
                }
            }
        }
        Some(ClientIdentity::Pkcs12 { path, .. }) if !path.is_file() => {
            r.error(IssueCode::FileNotFound, "settings.tls", format!("Arquivo PFX/P12 não encontrado: {}", path.display()));
        }
        Some(ClientIdentity::Pkcs12 { .. }) => {}
        None => {}
    }
    if let ProxyMode::Custom(p) = &s.proxy {
        for (label, value) in [("http", &p.http), ("https", &p.https)] {
            if let Some(v) = value {
                let ok = url::Url::parse(v)
                    .map(|u| matches!(u.scheme(), "http" | "https" | "socks4" | "socks4a" | "socks5" | "socks5h") && u.host_str().is_some())
                    .unwrap_or(false);
                if !ok {
                    r.error(
                        IssueCode::ProxyUrlInvalid,
                        format!("settings.proxy.{label}"),
                        format!("URL de proxy inválida: '{v}'. Use http://, https://, socks4://, socks4a://, socks5:// ou socks5h:// com host."),
                    );
                }
            }
        }
    }
    let t = &s.timeouts;
    if t.connect_ms.is_none() && t.read_ms.is_none() && t.total_ms.is_none() {
        r.warn(
            IssueCode::NoTimeout,
            "settings.timeouts",
            "Nenhum timeout configurado: a requisição pode ficar bloqueada indefinidamente se o servidor não responder (ainda é possível cancelar).",
        );
    }
    if s.retry.max_retries > 0 && s.retry.allow_non_idempotent && !req.method.is_idempotent() {
        r.warn(
            IssueCode::RetryNonIdempotent,
            "settings.retry",
            format!("Retries habilitados para {}, que não é idempotente: uma nova tentativa pode repetir efeitos colaterais (ex.: criar registros duplicados).", req.method),
        );
    }
}

impl HttpRequest {
    fn auth_material_headers(&self) -> Vec<crate::Header> {
        self.auth.material().headers
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Header, MultipartField};

    fn req(method: Method, url: &str) -> HttpRequest {
        HttpRequest::new(method, url)
    }

    #[test]
    fn valid_get_has_no_issues() {
        assert!(validate(&req(Method::Get, "https://api.test/x?a=1")).issues.is_empty());
    }

    #[test]
    fn url_errors() {
        assert!(validate(&req(Method::Get, "")).contains(IssueCode::UrlEmpty));
        assert!(validate(&req(Method::Get, "api.test/x")).contains(IssueCode::UrlInvalid));
        assert!(validate(&req(Method::Get, "ftp://h/x")).contains(IssueCode::UnsupportedScheme));
        assert!(validate(&req(Method::Get, "{{base}}/x")).contains(IssueCode::UnresolvedVariable));
    }

    #[test]
    fn custom_methods() {
        assert!(!validate(&req(Method::Custom("PURGE".into()), "http://h/")).has_errors());
        assert!(validate(&req(Method::Custom("BAD M".into()), "http://h/")).contains(IssueCode::MethodInvalid));
        let r = validate(&req(Method::Custom("get".into()), "http://h/"));
        assert!(r.contains(IssueCode::MethodCaseDiffers) && !r.has_errors());
    }

    #[test]
    fn body_on_unusual_methods_is_warning_only() {
        let r = validate(&req(Method::Trace, "http://h/").with_body(Body::Text { content: "x".into() }));
        assert!(r.contains(IssueCode::BodyForbiddenOnTrace));
        assert!(!r.has_errors());
        let r = validate(&req(Method::Get, "http://h/").with_body(Body::Text { content: "x".into() }));
        assert!(r.contains(IssueCode::BodyIgnoredBySemantics));
    }

    #[test]
    fn header_injection_rejected() {
        let r = validate(&req(Method::Get, "http://h/").with_header("X", "a\r\nB: c"));
        assert!(r.contains(IssueCode::HeaderValueInvalid));
        let mut q = req(Method::Get, "http://h/");
        q.headers.push(Header::new("Bad Name", "v").disabled());
        assert!(!validate(&q).has_errors(), "headers desativados não são validados");
    }

    #[test]
    fn json_and_xml_syntax() {
        let r = validate(&req(Method::Post, "http://h/").with_body(Body::Json { content: "{\"a\":".into() }));
        assert!(r.contains(IssueCode::InvalidJson) && !r.has_errors());
        assert!(check_xml("<a><b/></a>").is_ok());
        assert!(check_xml("<a><b></a>").is_err());
        assert!(check_xml("<a/><b/>").is_err());
    }

    #[test]
    fn missing_upload_file() {
        let r = validate(&req(Method::Post, "http://h/").with_body(Body::Multipart {
            fields: vec![MultipartField::file("f", "/nao/existe.bin")],
        }));
        assert!(r.contains(IssueCode::FileNotFound));
    }

    #[test]
    fn security_warnings() {
        let mut q = req(Method::Get, "https://h/");
        q.settings.tls.verify = false;
        q.settings.timeouts = crate::Timeouts { connect_ms: None, read_ms: None, total_ms: None };
        q.settings.http_version = HttpVersionPref::Http3;
        let r = validate(&q);
        assert!(r.contains(IssueCode::TlsVerificationDisabled));
        assert!(r.contains(IssueCode::NoTimeout));
        assert!(r.contains(IssueCode::Http3Unsupported));
    }
}
