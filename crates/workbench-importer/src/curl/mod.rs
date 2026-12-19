//! Importador de comandos cURL.
//!
//! Etapas: [`tokenize`] divide o texto como o shell faria (Bash, PowerShell ou
//! CMD), [`options::split`] separa opções e URLs, e [`Builder`] converte cada
//! opção para o [`HttpRequest`], registrando avisos para o que não tem
//! equivalente. O comportamento padrão do cURL é preservado: sem `-L` os
//! redirecionamentos não são seguidos; sem `--compressed` não há
//! `Accept-Encoding`; o corpo é mantido byte a byte.

mod options;
pub mod tokenize;

use crate::{ImportError, ImportIssue, ImportOutcome, ImportSeverity, Importer};
use base64::Engine as _;
use options::{Kind, Parsed};
use percent_encoding::{AsciiSet, NON_ALPHANUMERIC, utf8_percent_encode};

/// Caracteres preservados pelo cURL ao codificar (não reservados da RFC 3986).
const ENCODE: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');
pub use tokenize::Dialect;
use workbench_core::request::url::{parse_query, split_url};
use workbench_core::{
    Auth, Body, ClientIdentity, Header, HttpRequest, HttpVersionPref, Method, MultipartField,
    MultipartValue, ProxyAuth, ProxyConfig, ProxyMode, RequestCookie, Secret,
};

/// Importador de cURL para um dialeto (ou detecção automática).
#[derive(Debug, Clone, Copy, Default)]
pub struct CurlImporter {
    pub dialect: Dialect,
}

impl Importer for CurlImporter {
    fn name(&self) -> &'static str {
        "cURL"
    }

    fn import(&self, input: &str) -> Result<ImportOutcome, ImportError> {
        import_curl(input, self.dialect)
    }
}

/// `true` se o texto parece um comando cURL (para detectar colagens na barra de URL).
pub fn looks_like_curl(text: &str) -> bool {
    let t = text.trim_start().trim_start_matches('&').trim_start().to_ascii_lowercase();
    t.starts_with("curl ") || t.starts_with("curl.exe ") || t.starts_with("curl\n") || t.starts_with("curl.exe\n")
}

pub fn import_curl(input: &str, dialect: Dialect) -> Result<ImportOutcome, ImportError> {
    let input = input.trim();
    if input.is_empty() {
        return Err(ImportError::new("Cole um comando cURL para importar."));
    }
    let tokens = tokenize::tokenize(input, dialect).map_err(ImportError::new)?;
    let Some(first) = tokens.args.first() else {
        return Err(ImportError::new("Cole um comando cURL para importar."));
    };
    let program = first.rsplit(['/', '\\']).next().unwrap_or(first).to_ascii_lowercase();
    match program.as_str() {
        "curl" | "curl.exe" => {}
        "invoke-webrequest" | "iwr" | "invoke-restmethod" | "irm" => {
            return Err(ImportError::new(
                "Este é um comando Invoke-WebRequest/Invoke-RestMethod do PowerShell, não cURL. Use curl.exe ou cole o comando no formato cURL.",
            ));
        }
        _ => return Err(ImportError::new("O texto deve começar com o comando curl.")),
    }
    let split = options::split(&tokens.args[1..]).map_err(ImportError::new)?;

    let mut b = Builder::default();
    for note in tokens.notes {
        b.warn(None, note);
    }
    for opt in &split.options {
        b.apply(opt);
    }
    for unknown in &split.unknown {
        b.warn(
            Some(unknown),
            format!("Opção desconhecida {unknown} ignorada. Se ela recebia um valor, esse valor pode ter sido interpretado como URL."),
        );
    }
    let request = b.finish(split.urls)?;
    Ok(ImportOutcome { request, issues: b.issues, dialect: tokens.dialect.name().to_string() })
}

#[derive(Debug)]
enum DataPart {
    Text(String),
    /// Arquivo (`@arquivo`); `strip_newlines` para `-d @arquivo`.
    File { path: String, strip_newlines: bool },
}

#[derive(Default)]
struct Builder {
    issues: Vec<ImportIssue>,
    method: Option<String>,
    head: bool,
    get: bool,
    upload: Option<String>,
    headers: Vec<Header>,
    data: Vec<DataPart>,
    json: bool,
    /// Houve dados de opções diferentes de --json (o cURL junta com '&').
    non_json_data: bool,
    form: Vec<MultipartField>,
    cookies: Vec<RequestCookie>,
    cookie_option: bool,
    user: Option<String>,
    auth_scheme: Option<String>,
    bearer: Option<String>,
    url_query: Vec<String>,
    extra_urls: Vec<String>,
    output_opts: Vec<String>,
    follow: bool,
    trusted: bool,
    max_redirs: Option<u32>,
    connect_ms: Option<u64>,
    total_ms: Option<u64>,
    compressed: bool,
    http: Option<HttpVersionPref>,
    retry: Option<u32>,
    retry_delay_ms: Option<u64>,
    retry_all: bool,
    retry_connrefused: bool,
    insecure: bool,
    cacerts: Vec<String>,
    cert: Option<String>,
    cert_type: Option<String>,
    key: Option<String>,
    proxy: Option<String>,
    proxy_user: Option<String>,
    noproxy: Option<String>,
    globoff: bool,
}

impl Builder {
    fn issue(&mut self, severity: ImportSeverity, option: Option<&str>, message: impl Into<String>) {
        self.issues.push(ImportIssue { severity, option: option.map(str::to_string), message: message.into() });
    }
    fn warn(&mut self, option: Option<&str>, message: impl Into<String>) {
        self.issue(ImportSeverity::Warning, option, message);
    }
    fn info(&mut self, option: Option<&str>, message: impl Into<String>) {
        self.issue(ImportSeverity::Info, option, message);
    }

    fn apply(&mut self, p: &Parsed) {
        let w = p.written.as_str();
        let v = p.value.clone().unwrap_or_default();
        match p.spec.kind {
            Kind::Output => {
                self.output_opts.push(p.written.clone());
                return;
            }
            Kind::Unsupported => {
                let msg = match p.spec.long {
                    "cookie-jar" => "Gravar cookies em arquivo (--cookie-jar) não é suportado; os cookies recebidos aparecem na resposta.".to_string(),
                    "pass" | "key-type" => format!("{w} não é suportado: o motor só aceita chave privada PEM sem senha."),
                    "path-as-is" => "--path-as-is não é suportado: o motor normaliza segmentos /./ e /../ da URL.".to_string(),
                    "resolve" | "connect-to" => format!("{w} (redirecionar o nome do host para outro endereço) não é suportado."),
                    "config" => "-K/--config lê opções de um arquivo, que não foi lido. Importe o conteúdo desse arquivo diretamente.".to_string(),
                    "netrc" | "netrc-optional" | "netrc-file" => format!("{w} lê credenciais de arquivo, o que não é suportado; informe-as na aba Auth."),
                    "next" | "parallel" => format!("{w} indica várias requisições; apenas a primeira foi importada."),
                    _ => format!("{w} não tem equivalente no Workbench e foi ignorada."),
                };
                self.warn(Some(w), msg);
                return;
            }
            Kind::Mapped => {}
        }
        match p.spec.long {
            "url" => self.extra_urls.push(v),
            "request" => self.method = Some(v),
            "header" => self.header(w, &v),
            "user-agent" => self.headers.push(Header::new("User-Agent", v)),
            "referer" => {
                let r = match v.strip_suffix(";auto") {
                    Some(r) => {
                        self.warn(Some(w), "O modo ';auto' do --referer (atualizar a cada redirecionamento) não é suportado; o valor fixo foi mantido.");
                        r.to_string()
                    }
                    None => v,
                };
                if !r.is_empty() {
                    self.headers.push(Header::new("Referer", r));
                }
            }
            "cookie" => {
                self.cookie_option = true;
                if v.contains('=') {
                    self.cookies.extend(parse_cookie_pairs(&v));
                } else {
                    self.warn(Some(w), "O argumento de -b/--cookie é um arquivo de cookies, que não foi lido. Adicione os cookies manualmente.");
                }
            }
            "user" => self.user = Some(v),
            "oauth2-bearer" => self.bearer = Some(v),
            "basic" => self.auth_scheme = None,
            "digest" | "ntlm" | "negotiate" | "anyauth" => self.auth_scheme = Some(w.to_string()),
            "data" | "data-ascii" => {
                self.non_json_data = true;
                self.data_value(&v, true, true);
            }
            "data-raw" => {
                self.non_json_data = true;
                self.data.push(DataPart::Text(v));
            }
            "data-binary" => {
                self.non_json_data = true;
                self.data_value(&v, true, false);
            }
            "data-urlencode" => {
                self.non_json_data = true;
                if let Some(enc) = self.urlencode_arg(w, &v) {
                    self.data.push(DataPart::Text(enc));
                }
            }
            "json" => {
                self.json = true;
                self.data_value(&v, true, false);
            }
            "get" => self.get = true,
            "form" => self.form_field(w, &v, false),
            "form-string" => self.form_field(w, &v, true),
            "upload-file" => self.upload = Some(v),
            "head" => self.head = true,
            "url-query" => {
                if let Some(q) = v.strip_prefix('+') {
                    self.url_query.push(q.to_string());
                } else if let Some(enc) = self.urlencode_arg(w, &v) {
                    self.url_query.push(enc);
                }
            }
            "location" => self.follow = true,
            "location-trusted" => {
                self.follow = true;
                self.trusted = true;
            }
            "max-redirs" => match v.trim().parse::<i64>() {
                Ok(n) if n < 0 => self.max_redirs = Some(u32::MAX),
                Ok(n) => self.max_redirs = Some(n.min(u32::MAX as i64) as u32),
                Err(_) => self.warn(Some(w), "Valor inválido em --max-redirs; mantido o padrão."),
            },
            "connect-timeout" => self.connect_ms = self.seconds(w, &v),
            "max-time" => self.total_ms = self.seconds(w, &v),
            "compressed" => self.compressed = true,
            "http1.0" => {
                self.http = Some(HttpVersionPref::Http1Only);
                self.warn(Some(w), "HTTP/1.0 não é suportado pelo motor; a requisição usará HTTP/1.1.");
            }
            "http1.1" => self.http = Some(HttpVersionPref::Http1Only),
            "http2" => self.http = Some(HttpVersionPref::Auto),
            "http2-prior-knowledge" => self.http = Some(HttpVersionPref::Http2Only),
            "http3" | "http3-only" => {
                self.http = Some(HttpVersionPref::Http3);
                self.warn(Some(w), "HTTP/3 ainda não é suportado pelo motor. Escolha outra versão em Settings antes de enviar.");
            }
            "retry" => match v.trim().parse::<u32>() {
                Ok(n) => self.retry = Some(n),
                Err(_) => self.warn(Some(w), "Valor inválido em --retry; ignorado."),
            },
            "retry-delay" => self.retry_delay_ms = self.seconds(w, &v),
            "retry-all-errors" => self.retry_all = true,
            "retry-connrefused" => self.retry_connrefused = true,
            "insecure" => self.insecure = true,
            "cacert" => self.cacerts.push(v),
            "cert" => self.cert = Some(v),
            "cert-type" => self.cert_type = Some(v),
            "key" => self.key = Some(v),
            "proxy" => self.proxy = Some(with_default_scheme(&v, "http")),
            "socks4" => self.proxy = Some(format!("socks4://{v}")),
            "socks4a" => self.proxy = Some(format!("socks4a://{v}")),
            "socks5" => self.proxy = Some(format!("socks5://{v}")),
            "socks5-hostname" => self.proxy = Some(format!("socks5h://{v}")),
            "proxy-user" => self.proxy_user = Some(v),
            "noproxy" => self.noproxy = Some(v),
            "globoff" => self.globoff = true,
            other => self.warn(Some(w), format!("Opção --{other} reconhecida mas não convertida.")),
        }
    }

    fn header(&mut self, w: &str, v: &str) {
        if v.starts_with('@') {
            self.warn(Some(w), "-H @arquivo lê headers de um arquivo, que não foi lido. Adicione os headers manualmente.");
            return;
        }
        match v.find([':', ';']) {
            Some(i) if v.as_bytes()[i] == b':' => {
                let name = v[..i].trim();
                let value = v[i + 1..].trim_start();
                if value.trim().is_empty() {
                    self.warn(
                        Some(w),
                        format!("-H \"{name}:\" (sem valor) remove um header interno no cURL; isso não é suportado e o header foi ignorado."),
                    );
                } else {
                    self.headers.push(Header::new(name, value));
                }
            }
            Some(i) => {
                // "Nome;" envia o header com valor vazio.
                let name = v[..i].trim();
                self.headers.push(Header::new(name, ""));
            }
            None => self.warn(Some(w), format!("Header sem ':' ignorado: '{}'.", v.trim())),
        }
    }

    fn data_value(&mut self, v: &str, allow_file: bool, strip_newlines: bool) {
        match v.strip_prefix('@') {
            Some(path) if allow_file => self.data.push(DataPart::File { path: path.to_string(), strip_newlines }),
            _ => self.data.push(DataPart::Text(v.to_string())),
        }
    }

    /// Regras de `--data-urlencode` / `--url-query`.
    fn urlencode_arg(&mut self, w: &str, v: &str) -> Option<String> {
        let enc = |s: &str| utf8_percent_encode(s, ENCODE).to_string();
        if let Some(rest) = v.strip_prefix('=') {
            return Some(enc(rest));
        }
        let at = v.find('@');
        let eq = v.find('=');
        match (eq, at) {
            (Some(e), Some(a)) if a < e => {
                self.warn(Some(w), format!("{w} com @arquivo lê o conteúdo de um arquivo, que não foi lido. O campo foi ignorado."));
                None
            }
            (None, Some(_)) => {
                self.warn(Some(w), format!("{w} com @arquivo lê o conteúdo de um arquivo, que não foi lido. O campo foi ignorado."));
                None
            }
            (Some(e), _) => Some(format!("{}={}", &v[..e], enc(&v[e + 1..]))),
            (None, None) => Some(enc(v)),
        }
    }

    fn form_field(&mut self, w: &str, v: &str, literal: bool) {
        let Some((name, value)) = v.split_once('=') else {
            self.warn(Some(w), "Campo de formulário sem '=' ignorado.");
            return;
        };
        let name = name.to_string();
        if literal {
            self.form.push(MultipartField::text(name, value));
            return;
        }
        let (main, attrs) = split_form_attrs(value);
        let mut content_type = None;
        let mut file_name = None;
        for (k, val) in attrs {
            match k.as_str() {
                "type" => content_type = Some(val),
                "filename" => file_name = Some(val),
                other => self.warn(Some(w), format!("Atributo ';{other}=' de -F não é suportado e foi ignorado.")),
            }
        }
        if let Some(path) = main.strip_prefix('@') {
            self.form.push(MultipartField {
                name,
                value: MultipartValue::File { path: path.into(), file_name, content_type },
                enabled: true,
            });
        } else if let Some(path) = main.strip_prefix('<') {
            self.warn(
                Some(w),
                format!("-F {name}=<arquivo envia o conteúdo do arquivo como texto; foi importado como anexo de arquivo ({path}). Revise o campo."),
            );
            self.form.push(MultipartField {
                name,
                value: MultipartValue::File { path: path.into(), file_name, content_type },
                enabled: true,
            });
        } else {
            self.form.push(MultipartField { name, value: MultipartValue::Text { value: main, content_type }, enabled: true });
        }
    }

    fn seconds(&mut self, w: &str, v: &str) -> Option<u64> {
        match v.trim().replace(',', ".").parse::<f64>() {
            Ok(s) if s > 0.0 && s.is_finite() => Some((s * 1000.0).round() as u64),
            Ok(_) => None, // 0 = sem limite no cURL
            Err(_) => {
                self.warn(Some(w), format!("Valor inválido em {w}; mantido o padrão."));
                None
            }
        }
    }

    fn finish(&mut self, positional: Vec<String>) -> Result<HttpRequest, ImportError> {
        // URL
        let mut urls = positional;
        urls.append(&mut self.extra_urls);
        let Some(raw_url) = urls.first().cloned() else {
            return Err(ImportError::new("Nenhuma URL encontrada no comando."));
        };
        if urls.len() > 1 {
            self.warn(None, format!("O comando tem {} URLs; apenas a primeira foi importada.", urls.len()));
        }
        let mut url = raw_url.trim().to_string();
        if !url.contains("://") {
            url = format!("http://{url}");
            self.info(None, "A URL não tinha esquema; foi usado http://, como o cURL faz.");
        }
        if !self.globoff && (url.contains('[') || url.contains('{')) && !url.contains("{{") {
            self.warn(None, "A URL contém [ ] ou { }, que o cURL usaria para gerar várias requisições (globbing). Aqui a URL é usada literalmente.");
        }

        if !self.form.is_empty() && !self.data.is_empty() {
            return Err(ImportError::new("O comando combina -F com -d/--data, o que o próprio cURL rejeita."));
        }

        // Upload (-T)
        let mut body = Body::None;
        if let Some(file) = self.upload.clone() {
            if file == "-" || file == "." {
                self.warn(Some("-T"), "Upload a partir da entrada padrão não é suportado; selecione o arquivo no Body.");
            } else {
                if url.ends_with('/') {
                    let name = file.rsplit(['/', '\\']).next().unwrap_or(&file);
                    url.push_str(&utf8_percent_encode(name, ENCODE).to_string());
                    self.info(Some("-T"), "O nome do arquivo foi acrescentado à URL terminada em '/', como o cURL faz.");
                }
                body = Body::Binary { path: file.into(), content_type: None };
            }
        }

        let split = split_url(&url);
        if split.fragment.is_some() {
            self.info(None, "O fragmento (#...) da URL foi removido; ele não é enviado ao servidor.");
        }
        let mut query = split.query;
        for q in &self.url_query {
            query.extend(parse_query(q));
        }

        // Dados (-d, --data-*, --json)
        let has_data = !self.data.is_empty();
        if self.json && !self.has_header("content-type") {
            self.headers.push(Header::new("Content-Type", "application/json"));
        }
        if self.json && !self.has_header("accept") {
            self.headers.push(Header::new("Accept", "application/json"));
        }
        let parts = std::mem::take(&mut self.data);
        let files: Vec<&DataPart> = parts.iter().filter(|p| matches!(p, DataPart::File { .. })).collect();
        let file_body = if parts.len() == 1 { files.first().copied() } else { None };
        if !files.is_empty() && file_body.is_none() {
            self.warn(None, "Dados lidos de arquivo (@arquivo) combinados com outros dados não podem ser importados; esses arquivos foram ignorados.");
        }
        let texts: Vec<String> = parts
            .iter()
            .filter_map(|p| match p {
                DataPart::Text(t) => Some(t.clone()),
                DataPart::File { .. } => None,
            })
            .collect();
        // --json concatena os trechos; as demais opções de dados juntam com '&'.
        let joined = texts.join(if self.json && !self.non_json_data { "" } else { "&" });

        if self.get && has_data {
            if file_body.is_some() {
                self.warn(Some("-G"), "Com -G os dados vão para a URL; dados lidos de arquivo não podem ser importados e foram ignorados.");
            } else {
                query.extend(parse_query(&joined));
            }
        } else if let Some(DataPart::File { path, strip_newlines }) = file_body {
            if *strip_newlines {
                self.warn(None, "-d @arquivo: o cURL remove quebras de linha do arquivo antes de enviar; o Workbench envia o arquivo exatamente como está. Use --data-binary para o mesmo comportamento.");
            }
            body = Body::Binary {
                path: path.into(),
                content_type: (!self.has_header("content-type")).then(|| default_data_type(self.json).to_string()),
            };
        } else if has_data {
            body = self.text_body(joined);
        }
        if !self.form.is_empty() {
            body = Body::Multipart { fields: std::mem::take(&mut self.form) };
        }

        // Método
        let method = match &self.method {
            Some(m) => Method::parse(m),
            None if self.head => Method::Head,
            None if self.upload.is_some() => Method::Put,
            None if self.get => Method::Get,
            None if has_data || !body.is_none() => Method::Post,
            None => Method::Get,
        };
        if self.method.is_some() && self.head {
            self.info(Some("-I"), "-X tem prioridade sobre -I; o método informado em -X foi usado.");
        }

        // Autenticação
        let mut auth = Auth::None;
        if let Some(user) = self.user.clone() {
            let (username, password) = match user.split_once(':') {
                Some((u, p)) => (u.to_string(), p.to_string()),
                None => {
                    self.warn(Some("-u"), "A senha não foi informada em -u (o cURL perguntaria no terminal). Preencha-a na aba Auth.");
                    (user.clone(), String::new())
                }
            };
            match self.auth_scheme.clone().as_deref() {
                Some(s) if s.trim_start_matches('-') == "digest" => {
                    auth = Auth::Digest { username, password: Secret::new(password) }
                }
                Some(scheme) => {
                    self.warn(
                        Some(scheme),
                        format!("A autenticação {scheme} não é suportada; as credenciais foram importadas como Basic. Revise antes de enviar, pois Basic expõe a senha codificada em Base64."),
                    );
                    auth = Auth::Basic { username, password: Secret::new(password) };
                }
                None => auth = Auth::Basic { username, password: Secret::new(password) },
            }
        }
        if let Some(token) = self.bearer.clone() {
            if !matches!(auth, Auth::None) {
                self.warn(Some("--oauth2-bearer"), "Há -u e --oauth2-bearer; o Bearer foi usado.");
            }
            auth = Auth::Bearer { token: Secret::new(token), prefix: None };
        }
        if matches!(auth, Auth::None) {
            auth = self.auth_from_header();
        }

        // Cookies vindos de header Cookie
        if !self.cookie_option {
            self.cookies_from_header();
        }

        // Configurações
        let mut req = HttpRequest { method, url: split.base, query, headers: std::mem::take(&mut self.headers), auth, cookies: std::mem::take(&mut self.cookies), body, ..Default::default() };
        let s = &mut req.settings;
        s.redirects.follow = self.follow;
        s.redirects.max = self.max_redirs.unwrap_or(50);
        s.decompress = self.compressed;
        if let Some(ms) = self.connect_ms {
            s.timeouts.connect_ms = Some(ms);
        }
        if let Some(ms) = self.total_ms {
            s.timeouts.total_ms = Some(ms);
        }
        if let Some(h) = self.http {
            s.http_version = h;
        }
        s.tls.verify = !self.insecure;
        s.tls.extra_ca_certs = self.cacerts.iter().map(Into::into).collect();

        let mut notes: Vec<(ImportSeverity, Option<&str>, String)> = Vec::new();
        if self.trusted {
            notes.push((ImportSeverity::Warning, Some("--location-trusted"), "--location-trusted: o motor remove Authorization ao redirecionar para outro host; as credenciais não serão reenviadas.".into()));
        }
        if let Some(n) = self.retry.filter(|n| *n > 0) {
            s.retry.max_retries = n;
            s.retry.delay_ms = self.retry_delay_ms.unwrap_or(1000);
            s.retry.on_timeout = true;
            s.retry.on_status = vec![408, 429, 500, 502, 503, 504];
            s.retry.on_connect_error = self.retry_connrefused || self.retry_all;
            if self.retry_delay_ms.is_none() {
                notes.push((ImportSeverity::Info, Some("--retry"), "O cURL aumenta o intervalo entre tentativas a cada falha; aqui o intervalo é fixo (1 s).".into()));
            }
            if !req.method.is_idempotent() {
                notes.push((ImportSeverity::Warning, Some("--retry"), format!("O cURL repetiria esta requisição {}, mas o Workbench só repete métodos não idempotentes se você permitir em Settings → Retry.", req.method)));
            }
        }
        if let Some(cert) = self.cert.clone() {
            let (path, password) = split_cert_arg(&cert);
            let is_p12 = self.cert_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("p12"))
                || path.to_ascii_lowercase().ends_with(".p12")
                || path.to_ascii_lowercase().ends_with(".pfx");
            if is_p12 {
                req.settings.tls.client_identity = Some(ClientIdentity::Pkcs12 { path: path.into(), password: Secret::new(password.unwrap_or_default()) });
            } else {
                req.settings.tls.client_identity = Some(ClientIdentity::Pem { cert_path: path.into(), key_path: self.key.clone().map(Into::into) });
                if password.is_some() {
                    notes.push((ImportSeverity::Warning, Some("--cert"), "Chaves privadas protegidas por senha não são suportadas; use uma chave PEM sem senha.".into()));
                }
            }
        } else if self.key.is_some() {
            notes.push((ImportSeverity::Warning, Some("--key"), "--key sem --cert foi ignorado.".into()));
        }
        if let Some(proxy) = self.proxy.clone() {
            let auth = self.proxy_user.clone().map(|u| match u.split_once(':') {
                Some((user, pass)) => ProxyAuth { username: user.into(), password: Secret::new(pass) },
                None => ProxyAuth { username: u, password: Secret::default() },
            });
            req.settings.proxy = ProxyMode::Custom(ProxyConfig { http: Some(proxy.clone()), https: Some(proxy), auth, no_proxy: self.noproxy.clone() });
        } else if self.proxy_user.is_some() || self.noproxy.is_some() {
            notes.push((ImportSeverity::Info, None, "--proxy-user/--noproxy sem --proxy foram ignorados; a configuração de proxy global continua valendo.".into()));
        }
        for (sev, opt, msg) in notes {
            self.issue(sev, opt, msg);
        }

        if !req.headers.iter().any(|h| h.is("user-agent")) {
            self.info(None, "O cURL enviaria \"User-Agent: curl/<versão>\"; o Workbench só envia User-Agent quando definido.");
        }
        if !self.output_opts.is_empty() {
            let list = self.output_opts.join(", ");
            self.info(None, format!("Opções que só afetam a saída do terminal foram ignoradas: {list}."));
        }
        Ok(req)
    }

    fn has_header(&self, name: &str) -> bool {
        self.headers.iter().any(|h| h.is(name))
    }

    fn content_type(&self) -> Option<String> {
        self.headers.iter().rev().find(|h| h.is("content-type")).map(|h| h.value.to_ascii_lowercase())
    }

    /// Escolhe o tipo de corpo pelo Content-Type (para ter formatação e validação no
    /// editor), mantendo o conteúdo exatamente como veio.
    fn text_body(&self, content: String) -> Body {
        match self.content_type() {
            Some(ct) if ct.contains("json") => Body::Json { content },
            Some(ct) if ct.contains("xml") => Body::Xml { content },
            Some(ct) if ct.starts_with("text/html") => Body::Html { content },
            Some(ct) if ct.starts_with("text/plain") => Body::Text { content },
            Some(_) => Body::Raw { content, content_type: None },
            None => Body::Raw { content, content_type: Some(default_data_type(self.json).to_string()) },
        }
    }

    /// Converte um único `Authorization: Bearer|Basic ...` em configuração da aba
    /// Auth (onde fica mascarado e, na Etapa 6, protegido no cofre).
    fn auth_from_header(&mut self) -> Auth {
        let idx: Vec<usize> = self.headers.iter().enumerate().filter(|(_, h)| h.is("authorization")).map(|(i, _)| i).collect();
        let [i] = idx.as_slice() else { return Auth::None };
        let value = self.headers[*i].value.trim().to_string();
        let Some((scheme, cred)) = value.split_once(' ') else { return Auth::None };
        let cred = cred.trim();
        let auth = if scheme.eq_ignore_ascii_case("bearer") && !cred.is_empty() {
            Some(Auth::Bearer { token: Secret::new(cred), prefix: (scheme != "Bearer").then(|| scheme.to_string()) })
        } else if scheme.eq_ignore_ascii_case("basic") {
            base64::engine::general_purpose::STANDARD
                .decode(cred)
                .ok()
                .and_then(|b| String::from_utf8(b).ok())
                .and_then(|s| s.split_once(':').map(|(u, p)| (u.to_string(), p.to_string())))
                .map(|(u, p)| Auth::Basic { username: u, password: Secret::new(p) })
        } else {
            None
        };
        match auth {
            Some(a) => {
                self.headers.remove(*i);
                self.info(Some("-H"), format!("O header Authorization ({scheme}) foi movido para a aba Auth, onde fica mascarado."));
                a
            }
            None => Auth::None,
        }
    }

    fn cookies_from_header(&mut self) {
        let idx: Vec<usize> = self.headers.iter().enumerate().filter(|(_, h)| h.is("cookie")).map(|(i, _)| i).collect();
        let [i] = idx.as_slice() else { return };
        let value = self.headers[*i].value.clone();
        let pairs = parse_cookie_pairs(&value);
        if pairs.is_empty() || value.split(';').filter(|s| !s.trim().is_empty()).count() != pairs.len() {
            return; // formato inesperado: mantém o header original
        }
        self.headers.remove(*i);
        self.cookies = pairs;
        self.info(Some("-H"), "O header Cookie foi convertido para a aba Cookies.");
    }
}

fn default_data_type(json: bool) -> &'static str {
    if json { "application/json" } else { "application/x-www-form-urlencoded" }
}

fn parse_cookie_pairs(v: &str) -> Vec<RequestCookie> {
    v.split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .filter_map(|pair| pair.split_once('=').map(|(n, val)| RequestCookie::new(n.trim(), val.trim())))
        .collect()
}

fn with_default_scheme(v: &str, scheme: &str) -> String {
    if v.contains("://") { v.to_string() } else { format!("{scheme}://{v}") }
}

/// `-F` aceita `valor;type=x;filename=y`. Só separa atributos conhecidos para não
/// quebrar valores que contêm `;`.
fn split_form_attrs(value: &str) -> (String, Vec<(String, String)>) {
    let mut parts = value.split(';');
    let main = parts.next().unwrap_or_default().to_string();
    let mut attrs = Vec::new();
    let mut rest_main = main.clone();
    let mut in_attrs = true;
    for p in parts {
        let trimmed = p.trim();
        let attr = trimmed.split_once('=').filter(|(k, _)| matches!(k.trim(), "type" | "filename" | "headers" | "encoder"));
        match attr {
            Some((k, v)) if in_attrs => attrs.push((k.trim().to_string(), v.trim().trim_matches('"').to_string())),
            _ => {
                in_attrs = false;
                rest_main.push(';');
                rest_main.push_str(p);
            }
        }
    }
    if in_attrs { (main, attrs) } else { (rest_main, Vec::new()) }
}

/// `--cert arquivo[:senha]`, respeitando letras de unidade do Windows (`C:\...`).
fn split_cert_arg(v: &str) -> (String, Option<String>) {
    let skip = if v.len() > 2 && v.as_bytes()[1] == b':' && v.as_bytes()[0].is_ascii_alphabetic() { 2 } else { 0 };
    match v[skip..].find(':') {
        Some(i) => (v[..skip + i].to_string(), Some(v[skip + i + 1..].to_string())),
        None => (v.to_string(), None),
    }
}
