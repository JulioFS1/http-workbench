//! Requisição → comando cURL. O comando reproduz o que o motor envia: URL e
//! headers saem de [`HttpRequest::prepare`] (autenticação, cookies, `Content-Type`
//! e `User-Agent` aplicados), o corpo sai byte a byte e as configurações com
//! equivalente no cURL viram opções (`-L`, `-k`, `--compressed`, proxy, timeouts,
//! certificados). O que não tem equivalente vira nota.

use workbench_core::{Auth, Body, ClientIdentity, HttpRequest, HttpVersionPref, Method, MultipartValue, ProxyMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shell {
    Bash,
    /// PowerShell: chama `curl.exe` (o `curl` do Windows PowerShell 5.1 é um alias
    /// de `Invoke-WebRequest`).
    PowerShell,
}

fn quote(s: &str, shell: Shell) -> String {
    match shell {
        Shell::Bash => format!("'{}'", s.replace('\'', r"'\''")),
        Shell::PowerShell => format!("'{}'", s.replace('\'', "''").replace(['\u{2018}', '\u{2019}'], "''")),
    }
}

fn secs(ms: u64) -> String {
    if ms.is_multiple_of(1000) { (ms / 1000).to_string() } else { format!("{:.3}", ms as f64 / 1000.0) }
}

/// Gera o comando e as notas sobre o que não pôde ser representado.
pub fn to_curl(req: &HttpRequest, shell: Shell) -> (String, Vec<String>) {
    let mut notes = Vec::new();
    let mut args: Vec<String> = Vec::new();
    let q = |s: &str| quote(s, shell);

    // Basic e Digest saem como -u (o header Basic codificado esconderia
    // variáveis/máscaras dentro do base64).
    let mut effective = req.clone();
    let user_pass = match &req.auth {
        Auth::Basic { username, password } => Some((format!("{username}:{}", password.expose()), false)),
        Auth::Digest { username, password } => Some((format!("{username}:{}", password.expose()), true)),
        _ => None,
    };
    if user_pass.is_some() {
        effective.auth = Auth::None;
    }
    let prepared = effective.prepare();
    let s = &req.settings;

    let has_data = !matches!(req.body, Body::None);
    match (&req.method, has_data) {
        (Method::Get, false) => {}
        (Method::Head, _) => args.push("--head".into()),
        (Method::Post, true) => {}
        (m, _) => args.push(format!("-X {}", q(m.as_str()))),
    }
    if matches!(req.method, Method::Get) && has_data {
        args.push("-X GET".into());
    }
    if let Some((up, digest)) = &user_pass {
        if *digest {
            args.push("--digest".into());
        }
        args.push(format!("-u {}", q(up)));
    }
    for h in &prepared.headers {
        args.push(format!("-H {}", q(&format!("{}: {}", h.name, h.value))));
    }

    match &req.body {
        Body::None => {}
        Body::Multipart { fields } => {
            for f in fields.iter().filter(|f| f.enabled) {
                match &f.value {
                    MultipartValue::Text { value, content_type: None } => {
                        args.push(format!("--form-string {}", q(&format!("{}={value}", f.name))))
                    }
                    MultipartValue::Text { value, content_type: Some(ct) } => {
                        if value.starts_with(['@', '<']) || value.contains(';') {
                            notes.push(format!("O campo \"{}\" tem tipo próprio e caracteres que o -F do cURL interpreta (@, < ou ;); confira o comando.", f.name));
                        }
                        args.push(format!("-F {}", q(&format!("{}={value};type={ct}", f.name))));
                    }
                    MultipartValue::File { path, file_name, content_type } => {
                        let mut spec = format!("{}=@\"{}\"", f.name, path.display());
                        if let Some(n) = file_name {
                            spec.push_str(&format!(";filename=\"{n}\""));
                        }
                        if let Some(ct) = content_type {
                            spec.push_str(&format!(";type={ct}"));
                        }
                        args.push(format!("-F {}", q(&spec)));
                    }
                }
            }
        }
        Body::Binary { path, .. } => args.push(format!("--data-binary {}", q(&format!("@{}", path.display())))),
        other => {
            let bytes = other.inline_bytes().unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if shell == Shell::PowerShell && text.contains('"') {
                notes.push("No Windows PowerShell 5.1, aspas duplas dentro de argumentos de programas externos são removidas (o JSON chega quebrado). Use o PowerShell 7.3 ou mais novo, ou o formato Bash.".into());
            }
            args.push(format!("--data-raw {}", q(&text)));
        }
    }

    if s.redirects.follow {
        args.push("-L".into());
        if s.redirects.max != 50 {
            args.push(format!("--max-redirs {}", s.redirects.max));
        }
    }
    if s.decompress {
        args.push("--compressed".into());
    }
    match s.http_version {
        HttpVersionPref::Auto => {}
        HttpVersionPref::Http1Only => args.push("--http1.1".into()),
        HttpVersionPref::Http2Only => {
            args.push(if req.url.starts_with("http://") { "--http2-prior-knowledge" } else { "--http2" }.into())
        }
        HttpVersionPref::Http3 => args.push("--http3-only".into()),
    }
    if !s.tls.verify {
        args.push("-k".into());
        notes.push("A validação TLS está desligada nesta requisição (-k).".into());
    }
    match s.tls.extra_ca_certs.as_slice() {
        [] => {}
        [one] => args.push(format!("--cacert {}", q(&one.display().to_string()))),
        many => {
            args.push(format!("--cacert {}", q(&many[0].display().to_string())));
            notes.push(format!("O cURL aceita um só --cacert; os outros {} certificados de CA não entraram (junte-os num arquivo PEM).", many.len() - 1));
        }
    }
    if !s.tls.use_builtin_roots {
        notes.push("A opção de não usar as CAs do sistema não tem equivalente direto no cURL.".into());
    }
    match &s.tls.client_identity {
        None => {}
        Some(ClientIdentity::Pem { cert_path, key_path }) => {
            args.push(format!("--cert {}", q(&cert_path.display().to_string())));
            if let Some(k) = key_path {
                args.push(format!("--key {}", q(&k.display().to_string())));
            }
        }
        Some(ClientIdentity::Pkcs12 { path, password }) => {
            args.push("--cert-type P12".into());
            let spec = if password.expose().is_empty() {
                path.display().to_string()
            } else {
                format!("{}:{}", path.display().to_string().replace(':', "\\:"), password.expose())
            };
            args.push(format!("--cert {}", q(&spec)));
        }
    }
    match &s.proxy {
        ProxyMode::Inherit => notes.push("A requisição usa o proxy global do app, que não entra no comando (o cURL usará as variáveis de ambiente de proxy).".into()),
        ProxyMode::System => notes.push("Proxy do sistema: o cURL usa as variáveis de ambiente (HTTP_PROXY, HTTPS_PROXY), não as configurações do sistema operacional.".into()),
        ProxyMode::Direct => args.push(format!("--noproxy {}", q("*"))),
        ProxyMode::Custom(p) => {
            let target = if req.url.starts_with("https://") { p.https.as_ref().or(p.http.as_ref()) } else { p.http.as_ref() };
            if let Some(url) = target {
                args.push(format!("-x {}", q(url)));
                if p.http.is_some() && p.https.is_some() && p.http != p.https {
                    notes.push("Há proxies diferentes para HTTP e HTTPS; o comando usa o do esquema desta URL.".into());
                }
            }
            if let Some(a) = &p.auth {
                args.push(format!("-U {}", q(&format!("{}:{}", a.username, a.password.expose()))));
            }
            if let Some(np) = &p.no_proxy {
                args.push(format!("--noproxy {}", q(np)));
            }
        }
    }
    if let Some(ms) = s.timeouts.connect_ms {
        args.push(format!("--connect-timeout {}", secs(ms)));
    }
    if let Some(ms) = s.timeouts.total_ms {
        args.push(format!("--max-time {}", secs(ms)));
    }
    if s.timeouts.read_ms.is_some() {
        notes.push("O timeout de leitura não tem equivalente exato no cURL (o mais próximo é --speed-time/--speed-limit) e ficou de fora.".into());
    }
    if s.retry.max_retries > 0 {
        notes.push("A política de novas tentativas não foi exportada: o --retry do cURL tem regras diferentes.".into());
    }
    if let Auth::OAuth2(_) = req.auth {
        notes.push("OAuth 2.0: o comando leva o token atual; ele não é renovado pelo cURL.".into());
    }
    if req.settings.http1_title_case_headers {
        notes.push("O cURL envia os nomes dos headers como escritos; a opção Title-Case não se aplica.".into());
    }

    let program = match shell {
        Shell::Bash => "curl",
        Shell::PowerShell => "curl.exe",
    };
    let cont = match shell {
        Shell::Bash => " \\\n  ",
        Shell::PowerShell => " `\n  ",
    };
    let mut text = format!("{program} {}", q(&prepared.url));
    for a in args {
        text.push_str(cont);
        text.push_str(&a);
    }
    (text, notes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::curl::{Dialect, import_curl};
    use workbench_core::{FormField, Header, MultipartField, Secret};

    fn roundtrip(req: &HttpRequest, shell: Shell, dialect: Dialect) -> HttpRequest {
        let (text, _) = to_curl(req, shell);
        import_curl(&text, dialect).unwrap_or_else(|e| panic!("{e}\n{text}")).request
    }

    fn same_wire(a: &HttpRequest, b: &HttpRequest) {
        let (pa, pb) = (a.prepare(), b.prepare());
        assert_eq!(pa.method, pb.method);
        assert_eq!(pa.url, pb.url);
        let norm = |h: &[workbench_core::Header]| {
            let mut v: Vec<(String, String)> = h.iter().map(|h| (h.name.to_ascii_lowercase(), h.value.clone())).collect();
            v.sort();
            v
        };
        assert_eq!(norm(&pa.headers), norm(&pb.headers));
        assert_eq!(a.body.inline_bytes(), b.body.inline_bytes());
    }

    #[test]
    fn bash_and_powershell_roundtrip_through_importer() {
        let mut r = HttpRequest::new(Method::Post, "https://api.test/v1/itens?q=a%20b&x");
        r.headers.push(Header::new("Content-Type", "application/json"));
        r.headers.push(Header::new("X-Aspas", "it's \"ok\""));
        r.auth = Auth::Bearer { token: Secret::new("tok-1"), prefix: None };
        r.body = Body::Json { content: "{\"nome\": \"O'Neil\",\n \"n\": 1}".into() };
        r.settings.decompress = false;
        r.settings.redirects.follow = false;
        r.settings.timeouts = Default::default();
        r.settings.timeouts.connect_ms = None;
        for (shell, dialect) in [(Shell::Bash, Dialect::Bash), (Shell::PowerShell, Dialect::PowerShell)] {
            let back = roundtrip(&r, shell, dialect);
            same_wire(&r, &back);
        }
    }

    #[test]
    fn options_and_bodies() {
        let mut r = HttpRequest::new(Method::Put, "http://h.test/f");
        r.auth = Auth::Digest { username: "ana".into(), password: Secret::new("s") };
        r.body = Body::FormUrlEncoded { fields: vec![FormField::new("a", "1 2"), FormField::new("b", "&")] };
        r.settings.tls.verify = false;
        r.settings.http_version = HttpVersionPref::Http2Only;
        r.settings.proxy = ProxyMode::Direct;
        let (t, notes) = to_curl(&r, Shell::Bash);
        for part in ["-X 'PUT'", "--digest", "-u 'ana:s'", "--data-raw 'a=1+2&b=%26'", "-L", "--compressed", "-k", "--http2-prior-knowledge", "--noproxy '*'", "--connect-timeout 30"] {
            assert!(t.contains(part), "falta {part}:\n{t}");
        }
        assert!(notes.iter().any(|n| n.contains("TLS")) && notes.iter().any(|n| n.contains("leitura")));

        r.body = Body::Multipart {
            fields: vec![
                MultipartField { name: "d".into(), value: MultipartValue::Text { value: "@nao-e-arquivo".into(), content_type: None }, enabled: true },
                MultipartField { name: "f".into(), value: MultipartValue::File { path: "/tmp/a b.png".into(), file_name: None, content_type: Some("image/png".into()) }, enabled: true },
            ],
        };
        let (t, _) = to_curl(&r, Shell::Bash);
        assert!(t.contains("--form-string 'd=@nao-e-arquivo'") && t.contains("-F 'f=@\"/tmp/a b.png\";type=image/png'"), "{t}");
        let (t, _) = to_curl(&HttpRequest::new(Method::Head, "http://h.test/"), Shell::PowerShell);
        assert!(t.starts_with("curl.exe 'http://h.test/'") && t.contains("`\n  --head"), "{t}");
    }
}
