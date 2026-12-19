//! Exemplos de cURL reais (documentação, navegadores, terminais Windows).

use workbench_core::*;
use workbench_importer::curl::{Dialect, import_curl, looks_like_curl};
use workbench_importer::{ImportOutcome, ImportSeverity};

fn imp(s: &str) -> ImportOutcome {
    import_curl(s, Dialect::Auto).unwrap_or_else(|e| panic!("{e}"))
}

fn headers(r: &HttpRequest) -> Vec<(String, String)> {
    r.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect()
}

fn has_issue(o: &ImportOutcome, needle: &str) -> bool {
    o.issues.iter().any(|i| i.message.contains(needle) || i.option.as_deref() == Some(needle))
}

#[test]
fn spec_example() {
    let o = imp(r#"curl --location 'https://api.exemplo.com/v1/clientes' \
--header 'Authorization: Bearer TOKEN' \
--header 'Content-Type: application/json' \
--data-raw '{
  "nome": "João",
  "ativo": true
}'"#);
    let r = &o.request;
    assert_eq!(o.dialect, "bash");
    assert_eq!(r.method, Method::Post);
    assert_eq!(r.full_url(), "https://api.exemplo.com/v1/clientes");
    assert_eq!(r.auth, Auth::Bearer { token: Secret::new("TOKEN"), prefix: None });
    assert_eq!(headers(r), vec![("Content-Type".into(), "application/json".into())]);
    assert_eq!(r.body, Body::Json { content: "{\n  \"nome\": \"João\",\n  \"ativo\": true\n}".into() });
    assert!(r.settings.redirects.follow);
    assert!(!r.settings.decompress, "sem --compressed não há Accept-Encoding");
    assert!(o.issues.iter().all(|i| !i.message.contains("TOKEN")), "token nunca aparece nos avisos");
}

#[test]
fn defaults_follow_curl_semantics() {
    let r = imp("curl https://x.test/a").request;
    assert_eq!(r.method, Method::Get);
    assert!(!r.settings.redirects.follow, "cURL não segue redirecionamentos sem -L");
    assert!(r.body.is_none());
    let r = imp("curl -d 'a=1&b=2' -d c=3 https://x.test/form").request;
    assert_eq!(r.method, Method::Post);
    assert_eq!(r.body, Body::Raw { content: "a=1&b=2&c=3".into(), content_type: Some("application/x-www-form-urlencoded".into()) });
}

#[test]
fn repeated_headers_query_and_custom_method() {
    let o = imp("curl -X PURGE 'http://h/p?id=1&id=2&flag' -H 'X-A: 1' -H 'X-A: 2' -H 'X-Empty;' -H 'X-Removed:'");
    let r = &o.request;
    assert_eq!(r.method, Method::Custom("PURGE".into()));
    assert_eq!(r.full_url(), "http://h/p?id=1&id=2&flag");
    assert_eq!(
        headers(r),
        vec![("X-A".into(), "1".into()), ("X-A".into(), "2".into()), ("X-Empty".into(), "".into())]
    );
    assert!(has_issue(&o, "X-Removed"), "remoção de header avisada");
}

#[test]
fn chrome_copy_as_curl_bash() {
    let o = imp(r#"curl 'https://site.test/api/items?page=2' \
  -H 'accept: application/json, text/plain, */*' \
  -H 'accept-language: pt-BR,pt;q=0.9' \
  -b 'sessao=abc123; tema=escuro' \
  -H 'origin: https://site.test' \
  -H 'user-agent: Mozilla/5.0' \
  --data-raw $'{"q":"caf\u00e9","n":1}' \
  --compressed"#);
    let r = &o.request;
    assert_eq!(r.method, Method::Post);
    assert_eq!(r.cookies, vec![RequestCookie::new("sessao", "abc123"), RequestCookie::new("tema", "escuro")]);
    assert!(r.settings.decompress);
    assert_eq!(r.body, Body::Raw { content: r#"{"q":"café","n":1}"#.into(), content_type: Some("application/x-www-form-urlencoded".into()) });
    assert_eq!(headers(r).len(), 4);
}

#[test]
fn chrome_copy_as_curl_cmd() {
    let o = imp(r#"curl ^"https://site.test/api?a=1^&b=2^" ^
  -H ^"content-type: application/json^" ^
  -H ^"authorization: Basic dXNlcjpzM25oYQ==^" ^
  --data-raw ^"^{^\^"nome^\^":^\^"Ana^\^",^\^"pct^\^":^\^"10^%^\^"^}^""#);
    let r = &o.request;
    assert_eq!(o.dialect, "cmd");
    assert_eq!(r.full_url(), "https://site.test/api?a=1&b=2");
    assert_eq!(r.auth, Auth::Basic { username: "user".into(), password: Secret::new("s3nha") });
    assert_eq!(r.body, Body::Json { content: r#"{"nome":"Ana","pct":"10%"}"#.into() });
}

#[test]
fn powershell_curl_exe() {
    let o = imp("curl.exe -X PATCH `\n  -H 'Content-Type: application/xml' `\n  -d '<a x=\"1\"/>' `\n  https://h/x");
    assert_eq!(o.dialect, "powershell");
    assert_eq!(o.request.method, Method::Patch);
    assert_eq!(o.request.body, Body::Xml { content: "<a x=\"1\"/>".into() });
}

#[test]
fn get_with_data_and_urlencode() {
    let r = imp("curl -G https://h/s -d q=rust --data-urlencode 'filtro=a b&c' --url-query 'x=ç'").request;
    assert_eq!(r.method, Method::Get);
    assert!(r.body.is_none());
    assert_eq!(r.full_url(), "https://h/s?x=%C3%A7&q=rust&filtro=a%20b%26c");
}

#[test]
fn json_option_sets_headers() {
    let r = imp(r#"curl --json '{"a":1}' https://h/j"#).request;
    assert_eq!(r.method, Method::Post);
    assert_eq!(
        headers(&r),
        vec![("Content-Type".into(), "application/json".into()), ("Accept".into(), "application/json".into())]
    );
    assert_eq!(r.body, Body::Json { content: r#"{"a":1}"#.into() });
}

#[test]
fn multipart_form() {
    let r = imp("curl -F 'nome=Ana' -F 'doc=@/tmp/rel.pdf;type=application/pdf;filename=relatorio.pdf' --form-string 'lit=@nao-e-arquivo' https://h/up").request;
    assert_eq!(r.method, Method::Post);
    let Body::Multipart { fields } = &r.body else { panic!("{:?}", r.body) };
    assert_eq!(fields[0], MultipartField::text("nome", "Ana"));
    assert_eq!(
        fields[1].value,
        MultipartValue::File { path: "/tmp/rel.pdf".into(), file_name: Some("relatorio.pdf".into()), content_type: Some("application/pdf".into()) }
    );
    assert_eq!(fields[2], MultipartField::text("lit", "@nao-e-arquivo"));
    assert!(import_curl("curl -F a=1 -d b=2 http://h", Dialect::Bash).is_err(), "cURL rejeita -F com -d");
}

#[test]
fn upload_and_binary_data() {
    let r = imp("curl -T ./dados.bin https://h/up/").request;
    assert_eq!(r.method, Method::Put);
    assert_eq!(r.full_url(), "https://h/up/dados.bin");
    assert_eq!(r.body, Body::Binary { path: "./dados.bin".into(), content_type: None });
    let o = imp("curl --data-binary @payload.json -H 'Content-Type: application/json' https://h/b");
    assert_eq!(o.request.body, Body::Binary { path: "payload.json".into(), content_type: None });
    let o = imp("curl -d @form.txt https://h/b");
    assert!(has_issue(&o, "quebras de linha"));
}

#[test]
fn credentials_and_auth_schemes() {
    let o = imp("curl -u 'joao:s3gr3d0' https://h/");
    assert_eq!(o.request.auth, Auth::Basic { username: "joao".into(), password: Secret::new("s3gr3d0") });
    let o = imp("curl --digest -u joao:x https://h/");
    assert_eq!(o.request.auth, Auth::Digest { username: "joao".into(), password: Secret::new("x") });
    assert!(!has_issue(&o, "--digest"));
    let o = imp("curl --ntlm -u joao:x https://h/");
    assert!(has_issue(&o, "--ntlm"));
    let o = imp("curl -u joao https://h/");
    assert!(has_issue(&o, "senha não foi informada"));
    let o = imp("curl --oauth2-bearer abc.def https://h/");
    assert_eq!(o.request.auth, Auth::Bearer { token: Secret::new("abc.def"), prefix: None });
    for o in [imp("curl -u 'joao:s3gr3d0' https://h/"), imp("curl --oauth2-bearer abc.def https://h/")] {
        assert!(o.issues.iter().all(|i| !i.message.contains("s3gr3d0") && !i.message.contains("abc.def")));
    }
}

#[test]
fn settings_options() {
    let r = imp("curl -sSL -k --max-redirs 3 --connect-timeout 2.5 -m 10 --http1.1 --cacert ca.pem -E cli.pem --key cli.key -x proxy.local:3128 -U pu:pp --noproxy localhost --retry 2 https://h/").request;
    let s = &r.settings;
    assert!(s.redirects.follow);
    assert_eq!(s.redirects.max, 3);
    assert!(!s.tls.verify);
    assert_eq!(s.timeouts.connect_ms, Some(2500));
    assert_eq!(s.timeouts.total_ms, Some(10_000));
    assert_eq!(s.http_version, HttpVersionPref::Http1Only);
    assert_eq!(s.tls.extra_ca_certs, vec![std::path::PathBuf::from("ca.pem")]);
    assert_eq!(s.tls.client_identity, Some(ClientIdentity::Pem { cert_path: "cli.pem".into(), key_path: Some("cli.key".into()) }));
    let ProxyMode::Custom(p) = &s.proxy else { panic!() };
    assert_eq!(p.http.as_deref(), Some("http://proxy.local:3128"));
    assert_eq!(p.auth.as_ref().unwrap().username, "pu");
    assert_eq!(p.no_proxy.as_deref(), Some("localhost"));
    assert_eq!(s.retry.max_retries, 2);
    assert!(!s.retry.allow_non_idempotent);
    let r = imp(r"curl -E 'C:\certs\cliente.p12:senha' --cert-type P12 https://h/").request;
    assert_eq!(r.settings.tls.client_identity, Some(ClientIdentity::Pkcs12 { path: r"C:\certs\cliente.p12".into(), password: Secret::new("senha") }));
}

#[test]
fn nothing_is_silently_dropped() {
    let o = imp("curl --frobnicate -v -o out.json --resolve h:443:1.2.3.4 --cookie-jar j.txt https://h/");
    assert!(has_issue(&o, "--frobnicate"));
    assert!(has_issue(&o, "--resolve"));
    assert!(has_issue(&o, "--cookie-jar"));
    assert!(o.issues.iter().any(|i| i.severity == ImportSeverity::Info && i.message.contains("-v, -o")));
}

#[test]
fn errors_and_detection() {
    assert!(import_curl("", Dialect::Auto).is_err());
    assert!(import_curl("curl -v", Dialect::Auto).unwrap_err().message.contains("URL"));
    assert!(import_curl("wget http://x", Dialect::Auto).is_err());
    assert!(import_curl("Invoke-WebRequest -Uri http://x", Dialect::Auto).unwrap_err().message.contains("Invoke-WebRequest"));
    assert!(import_curl("curl 'http://x", Dialect::Auto).is_err(), "aspas sem fechamento");
    assert!(looks_like_curl("  curl -X GET http://x"));
    assert!(looks_like_curl("curl.exe http://x"));
    assert!(!looks_like_curl("https://curl.se"));
    let o = imp("curl api.test/v1#topo");
    assert_eq!(o.request.full_url(), "http://api.test/v1");
    assert!(has_issue(&o, "esquema") && has_issue(&o, "fragmento"));
}

#[test]
fn imported_request_validates_and_roundtrips_to_json() {
    let o = imp("curl -X POST https://h/x -H 'Accept: */*' -d '{}' -H 'Content-Type: application/json'");
    assert!(!validation::validate(&o.request).has_errors());
    let json = serde_json::to_string(&o.request).unwrap();
    let back: HttpRequest = serde_json::from_str(&json).unwrap();
    assert_eq!(back, o.request);
}
