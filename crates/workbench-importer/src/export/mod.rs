//! Exportação de requisições: comando cURL (Bash ou PowerShell) e HAR 1.2.
//!
//! Antes de exportar, [`sanitize`] trata as credenciais conforme o
//! [`CredentialMode`] escolhido (remover, mascarar, trocar por `{{variável}}` ou,
//! só quando o usuário pede, manter). Os campos considerados credenciais são os
//! mesmos que vão para o cofre ([`workbench_core::sensitive`]). Variáveis `{{x}}`
//! da requisição são mantidas como estão (não são resolvidas na exportação).

pub mod curl;
pub mod har;

use serde::{Deserialize, Serialize};
use workbench_core::sensitive::{is_template_only, restore_url_password, sensitive_fields, take_url_password};
use workbench_core::{Auth, HttpRequest};

/// Texto usado no lugar das credenciais no modo [`CredentialMode::Mask`].
pub const MASK: &str = "********";

/// O que fazer com as credenciais ao exportar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum CredentialMode {
    /// Troca cada credencial por uma `{{variável}}` (padrão): o arquivo pode ser
    /// compartilhado e quem o usa define as variáveis no próprio ambiente.
    #[default]
    Variable,
    /// Deixa os campos vazios.
    Remove,
    /// Troca por `********`.
    Mask,
    /// Mantém os valores reais (o texto exportado passa a conter segredos).
    Include,
}

/// Formatos de exportação de uma requisição.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    CurlBash,
    CurlPowershell,
    Har,
}

/// Resultado de uma exportação.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(export))]
pub struct ExportOutcome {
    pub text: String,
    /// O que não pôde ser representado ou foi adaptado.
    pub notes: Vec<String>,
    /// Variáveis criadas no modo [`CredentialMode::Variable`] (para definir no ambiente).
    pub variables: Vec<String>,
    /// Nome de arquivo sugerido.
    pub file_name: String,
}

/// Requisição com as credenciais já tratadas.
#[derive(Debug, Clone)]
pub struct Sanitized {
    pub request: HttpRequest,
    pub variables: Vec<String>,
    /// Quantas credenciais foram tratadas.
    pub credentials: usize,
}

/// Nome legível para a variável de um campo sensível.
fn label(req: &HttpRequest, path: &str) -> String {
    let idx = |p: &str| -> Option<usize> { path.strip_prefix(p)?.split(']').next()?.parse().ok() };
    let name = if let Some(i) = idx("query[") {
        req.query.get(i).map(|q| q.name.clone())
    } else if let Some(i) = idx("headers[") {
        req.headers.get(i).map(|h| h.name.clone())
    } else if let Some(i) = idx("cookies[") {
        req.cookies.get(i).map(|c| format!("cookie_{}", c.name))
    } else if let Some(i) = idx("body.fields[") {
        match &req.body {
            workbench_core::Body::FormUrlEncoded { fields } => fields.get(i).map(|f| f.name.clone()),
            workbench_core::Body::Multipart { fields } => fields.get(i).map(|f| f.name.clone()),
            _ => None,
        }
    } else if let Some(i) = idx("auth.headers[") {
        match &req.auth {
            Auth::Custom { headers, .. } => headers.get(i).map(|h| h.name.clone()),
            _ => None,
        }
    } else if let Some(i) = idx("auth.query[") {
        match &req.auth {
            Auth::Custom { query, .. } => query.get(i).map(|q| q.name.clone()),
            _ => None,
        }
    } else if let Some(i) = idx("auth.extra_params[") {
        match &req.auth {
            Auth::OAuth2(c) => c.extra_params.get(i).map(|f| f.name.clone()),
            _ => None,
        }
    } else {
        None
    };
    // Campos da autenticação levam o prefixo "auth_" para não colidir com um
    // parâmetro de mesmo nome (ex.: query `token` e Bearer token).
    let raw = name.unwrap_or_else(|| match path {
        "settings.proxy.password" => "proxy_password".into(),
        p if p.starts_with("auth.") => format!("auth_{}", p.rsplit('.').next().unwrap_or(p)),
        p => p.rsplit('.').next().unwrap_or(p).to_string(),
    });
    let mut out = String::new();
    for ch in raw.chars() {
        let c = if ch.is_ascii_alphanumeric() { ch.to_ascii_lowercase() } else { '_' };
        if !(c == '_' && (out.is_empty() || out.ends_with('_'))) {
            out.push(c);
        }
    }
    let out = out.trim_end_matches('_').to_string();
    if out.is_empty() { "credencial".into() } else { out }
}

/// Aplica `mode` às credenciais de uma cópia de `req`.
pub fn sanitize(req: &HttpRequest, mode: CredentialMode) -> Sanitized {
    let mut out = req.clone();
    if mode == CredentialMode::Include {
        return Sanitized { request: out, variables: Vec::new(), credentials: 0 };
    }
    let mut variables: Vec<String> = Vec::new();
    let mut credentials = 0;
    let mut replace = |value: &mut String, base: String| {
        if value.is_empty() || is_template_only(value) {
            return;
        }
        credentials += 1;
        *value = match mode {
            CredentialMode::Remove => String::new(),
            CredentialMode::Mask => MASK.into(),
            CredentialMode::Variable | CredentialMode::Include => {
                let mut name = base.clone();
                let mut n = 2;
                while variables.contains(&name) {
                    name = format!("{base}_{n}");
                    n += 1;
                }
                variables.push(name.clone());
                format!("{{{{{name}}}}}")
            }
        };
    };
    let labels: Vec<(String, String)> = {
        let mut probe = req.clone();
        sensitive_fields(&mut probe).into_iter().map(|f| (f.path.clone(), label(req, &f.path))).collect()
    };
    for (field, (_, name)) in sensitive_fields(&mut out).into_iter().zip(labels) {
        replace(field.value, name);
    }
    if let Some(mut pw) = take_url_password(&mut out.url) {
        replace(&mut pw, "url_password".into());
        if !pw.is_empty() {
            restore_url_password(&mut out.url, &pw);
        }
    }
    Sanitized { request: out, variables, credentials }
}

/// Exporta `req` no formato pedido. `started_ms` é usado como horário da entrada HAR.
pub fn export_request(req: &HttpRequest, format: ExportFormat, mode: CredentialMode, started_ms: i64) -> ExportOutcome {
    let s = sanitize(req, mode);
    let mut notes = Vec::new();
    match mode {
        CredentialMode::Include => notes.push("Atenção: o texto exportado contém as credenciais em claro. Não o compartilhe.".into()),
        CredentialMode::Variable if !s.variables.is_empty() => notes.push(format!(
            "Credenciais trocadas por variáveis: {}. Defina-as no ambiente de quem for usar.",
            s.variables.iter().map(|v| format!("{{{{{v}}}}}")).collect::<Vec<_>>().join(", ")
        )),
        CredentialMode::Remove if s.credentials > 0 => notes.push(format!("{} credencial(is) removida(s).", s.credentials)),
        CredentialMode::Mask if s.credentials > 0 => notes.push(format!("{} credencial(is) mascarada(s).", s.credentials)),
        _ => {}
    }
    let used = workbench_core::variables::used_variables(req);
    if !used.is_empty() {
        notes.push(format!(
            "A requisição usa variáveis ({}); elas foram exportadas como {{{{nome}}}}, sem resolver.",
            used.join(", ")
        ));
    }
    let (text, more, ext) = match format {
        ExportFormat::CurlBash => {
            let (t, n) = curl::to_curl(&s.request, curl::Shell::Bash);
            (t, n, "sh")
        }
        ExportFormat::CurlPowershell => {
            let (t, n) = curl::to_curl(&s.request, curl::Shell::PowerShell);
            (t, n, "ps1")
        }
        ExportFormat::Har => {
            let (t, n) = har::to_har(&s.request, started_ms);
            (t, n, "har")
        }
    };
    notes.extend(more);
    ExportOutcome { text, notes, variables: s.variables, file_name: format!("{}.{ext}", file_stem(req)) }
}

/// Nome de arquivo a partir do método e do último segmento do caminho.
fn file_stem(req: &HttpRequest) -> String {
    let path = req.url.splitn(4, '/').nth(3).unwrap_or("");
    let last = path.trim_end_matches('/').rsplit('/').next().unwrap_or("");
    let raw = format!("{}-{}", req.method.as_str().to_ascii_lowercase(), if last.is_empty() { "requisicao" } else { last });
    raw.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use workbench_core::{Header, Method, RequestCookie, Secret};

    fn req() -> HttpRequest {
        let mut r = HttpRequest::new(Method::Get, "https://u:senha-url@api.test/v1/x?api_key=k-123&q=1");
        r.headers.push(Header::new("X-Api-Key", "chave-secreta"));
        r.headers.push(Header::new("Authorization", "Bearer {{tok}}"));
        r.cookies.push(RequestCookie::new("sid", "s-1"));
        r.auth = Auth::Basic { username: "ana".into(), password: Secret::new("p@ss") };
        r
    }

    #[test]
    fn modes() {
        let v = sanitize(&req(), CredentialMode::Variable);
        assert_eq!(v.variables, vec!["api_key", "x_api_key", "auth_password", "cookie_sid", "url_password"]);
        assert_eq!(v.request.full_url(), "https://u:{{url_password}}@api.test/v1/x?api_key={{api_key}}&q=1");
        assert_eq!(v.request.headers[1].value, "Bearer {{tok}}", "template mantido");
        assert!(matches!(&v.request.auth, Auth::Basic { password, .. } if password.expose() == "{{auth_password}}"));

        let m = sanitize(&req(), CredentialMode::Mask);
        assert_eq!(m.request.cookies[0].value, MASK);
        assert_eq!(m.credentials, 5);
        let r = sanitize(&req(), CredentialMode::Remove);
        assert_eq!(r.request.url, "https://u@api.test/v1/x");
        assert_eq!(r.request.headers[0].value, "");
        assert_eq!(sanitize(&req(), CredentialMode::Include).request, req());
    }

    #[test]
    fn export_notes_and_names() {
        let o = export_request(&req(), ExportFormat::CurlBash, CredentialMode::Variable, 0);
        assert_eq!(o.file_name, "get-x.sh");
        assert!(o.notes.iter().any(|n| n.contains("{{api_key}}")));
        assert!(o.notes.iter().any(|n| n.contains("tok")), "variável existente avisada");
        assert!(!o.text.contains("k-123") && !o.text.contains("chave-secreta") && !o.text.contains("p@ss"));
        let i = export_request(&req(), ExportFormat::Har, CredentialMode::Include, 0);
        assert!(i.notes[0].contains("em claro") && i.file_name.ends_with(".har"));
    }
}
