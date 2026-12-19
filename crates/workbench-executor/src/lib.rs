//! # workbench-executor
//!
//! Motor de execução do HTTP Workbench. Recebe um [`workbench_core::HttpRequest`],
//! valida, monta a requisição no reqwest, executa de forma assíncrona e cancelável e
//! devolve uma [`workbench_core::HttpResponse`] ou um
//! [`workbench_core::ExecutionError`] já classificado.
//!
//! ## Limitações reais do motor (reqwest 0.13 / hyper 1)
//!
//! * **Grafia dos headers:** nomes são normalizados para minúsculas. Em HTTP/1.1 é
//!   possível enviar em Title-Case (`RequestSettings::http1_title_case_headers`), mas
//!   não a grafia exata de cada header. Em HTTP/2 o protocolo exige minúsculas.
//! * **Ordem:** headers são enviados na ordem configurada, com repetições. Porém o
//!   `http::HeaderMap` agrupa valores do mesmo nome: `A, B, A` é enviado como
//!   `A, A, B` (a ordem relativa entre os valores repetidos é mantida). Quando isso
//!   acontece, uma nota é registrada em `SentRequest::notes`. Os headers
//!   gerados pelo motor (`Host`, `Content-Length`/`Transfer-Encoding`, `Accept`,
//!   `Accept-Encoding`) são acrescentados por ele e registrados em
//!   [`workbench_core::SentRequest::notes`].
//! * **Tempos detalhados:** o reqwest não expõe tempos de DNS, conexão e TLS
//!   separadamente. A timeline registra início, recebimento dos headers, primeiro
//!   byte e fim do corpo, além de cada redirecionamento.
//! * **Redirecionamentos:** segue a semântica de navegadores (301/302/303 em POST
//!   viram GET; `Authorization` e `Cookie` são removidos ao trocar de host).
//! * **CONNECT:** é enviado, mas o túnel resultante não é utilizável.
//! * **HTTP/3** ainda não é suportado (a validação informa). PFX/P12 é convertido
//!   para PEM em memória (`tls::pkcs12_to_pem`).
//! * Cada execução usa um cliente novo, então conexões não são reaproveitadas entre
//!   execuções (cada medição inclui o custo de conexão).

mod body;
mod classify;
mod cookies;
pub mod diagnose;
mod proxy;
mod redirect;
mod tls;
pub mod oauth;

use body::{BodySink, OutgoingBody};
use proxy::ProxyUse;
use std::path::Path;
use std::time::{Duration, Instant};
use workbench_core::digest_auth;
use workbench_core::Auth;
use workbench_core::validation::validate;
use workbench_core::{
    Body, ErrorKind, ExecutionError, Header, HttpRequest, HttpResponse, HttpVersionPref, Phase,
    PreparedRequest, ProxyMode, ResponseHeader, SentRequest, Timeline, TimelineEvent,
    is_sensitive_header,
};

pub use tokio_util::sync::CancellationToken;

/// Configuração global do executor.
#[derive(Debug, Clone)]
pub struct ExecutorConfig {
    /// Proxy usado pelas requisições com `ProxyMode::Inherit`.
    pub default_proxy: ProxyMode,
}

impl Default for ExecutorConfig {
    fn default() -> Self {
        Self { default_proxy: ProxyMode::System }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Executor {
    config: ExecutorConfig,
}

impl Executor {
    pub fn new(config: ExecutorConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &ExecutorConfig {
        &self.config
    }

    /// Executa a requisição. Nunca altera `req`. Cancelar `cancel` interrompe a
    /// execução em qualquer fase (inclusive durante o download do corpo e entre
    /// tentativas).
    pub async fn execute(
        &self,
        req: &HttpRequest,
        cancel: &CancellationToken,
    ) -> Result<HttpResponse, ExecutionError> {
        let report = validate(req);
        if report.has_errors() {
            let msgs: Vec<String> = report.errors().map(|i| i.message.clone()).collect();
            return Err(ExecutionError::new(ErrorKind::Validation, Phase::Prepare, msgs.join(" "))
                .with_details(msgs));
        }

        let start = Instant::now();
        let policy = &req.settings.retry;
        let retry_allowed =
            policy.max_retries > 0 && (req.method.is_idempotent() || policy.allow_non_idempotent);
        let mut attempt: u32 = 0;
        loop {
            attempt += 1;
            let result = self.execute_once(req, cancel, start, attempt).await;
            let should_retry = retry_allowed
                && attempt <= policy.max_retries
                && match &result {
                    Ok(r) => policy.on_status.contains(&r.status),
                    Err(e) => match e.kind {
                        ErrorKind::Connection | ErrorKind::Dns | ErrorKind::Proxy => policy.on_connect_error,
                        ErrorKind::Timeout => policy.on_timeout,
                        _ => false,
                    },
                };
            if !should_retry {
                return match result {
                    Ok(mut r) => {
                        r.attempts = attempt;
                        Ok(r)
                    }
                    Err(mut e) => {
                        e.attempts = attempt;
                        Err(e)
                    }
                };
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    let mut e = cancelled(Phase::Prepare);
                    e.attempts = attempt;
                    return Err(e);
                }
                _ = tokio::time::sleep(Duration::from_millis(policy.delay_ms)) => {}
            }
        }
    }

    async fn execute_once(
        &self,
        req: &HttpRequest,
        cancel: &CancellationToken,
        start: Instant,
        attempt: u32,
    ) -> Result<HttpResponse, ExecutionError> {
        let suffix = if attempt > 1 { format!(" (tentativa {attempt})") } else { String::new() };
        let mut timeline = Timeline::default();
        let mut mark = |label: &str| {
            timeline.events.push(TimelineEvent { label: format!("{label}{suffix}"), at_ms: ms_since(start) })
        };
        mark("Preparação iniciada");

        let prepared = req.prepare();
        let url = url::Url::parse(&prepared.url).map_err(|e| {
            ExecutionError::new(ErrorKind::Validation, Phase::Prepare, format!("URL inválida: {e}."))
        })?;

        let recorder = redirect::RedirectRecorder::new(start);
        let (client, proxy_use) = self.build_client(req, &url, &recorder)?;
        let (request, mut sent) = build_request(&client, req, &prepared, url, None).await?;

        mark("Requisição enviada");
        let mut response = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(cancelled(Phase::AwaitResponse)),
            r = client.execute(request) => r.map_err(|e| classify::classify(&e, Phase::AwaitResponse, &proxy_use))?,
        };
        mark("Status e headers recebidos");

        if let Auth::Digest { username, password } = &req.auth {
            if response.status() == reqwest::StatusCode::UNAUTHORIZED {
                let values: Vec<String> = response
                    .headers()
                    .get_all(reqwest::header::WWW_AUTHENTICATE)
                    .iter()
                    .map(|v| String::from_utf8_lossy(v.as_bytes()).into_owned())
                    .collect();
                match digest_auth::best_challenge(values.iter().map(String::as_str)) {
                    Some(Ok(challenge)) => {
                        mark("Desafio Digest recebido (401)");
                        // O corpo do 401 é descartado: a resposta exibida é a da segunda tentativa.
                        let challenged = response.url().clone();
                        loop {
                            let chunk = tokio::select! {
                                biased;
                                _ = cancel.cancelled() => return Err(cancelled(Phase::ReceiveBody)),
                                c = response.chunk() => c.map_err(|e| classify::classify(&e, Phase::ReceiveBody, &proxy_use))?,
                            };
                            if chunk.is_none() {
                                break;
                            }
                        }
                        let target = match challenged.query() {
                            Some(q) => format!("{}?{q}", challenged.path()),
                            None => challenged.path().to_string(),
                        };
                        let header = digest_auth::authorization(
                            &challenge,
                            prepared.method.as_str(),
                            &target,
                            username,
                            password.expose(),
                            &random_hex(16),
                            1,
                        )
                        .map_err(|e| ExecutionError::new(ErrorKind::Unsupported, Phase::AwaitResponse, e.0))?;
                        let (retry, retry_sent) = build_request(&client, req, &prepared, challenged, Some(header)).await?;
                        sent = retry_sent;
                        sent.notes.push(
                            "Digest: a primeira tentativa (sem credenciais) recebeu 401 com o desafio; esta é a segunda, com a resposta calculada. O corpo, se houver, foi enviado nas duas.".into(),
                        );
                        mark("Requisição reenviada com Digest");
                        response = tokio::select! {
                            biased;
                            _ = cancel.cancelled() => return Err(cancelled(Phase::AwaitResponse)),
                            r = client.execute(retry) => r.map_err(|e| classify::classify(&e, Phase::AwaitResponse, &proxy_use))?,
                        };
                        mark("Status e headers recebidos");
                    }
                    Some(Err(e)) => {
                        return Err(ExecutionError::new(ErrorKind::Unsupported, Phase::AwaitResponse, e.0)
                            .with_details(values));
                    }
                    None => sent.notes.push("Digest configurado, mas o servidor respondeu 401 sem um desafio Digest; as credenciais não foram enviadas.".into()),
                }
            } else {
                sent.notes.push("Digest configurado, mas o servidor não pediu autenticação (sem 401); as credenciais não foram enviadas.".into());
            }
        }

        let status = response.status();
        let version = response.version();
        let reason_phrase = match response.extensions().get::<hyper::ext::ReasonPhrase>() {
            Some(r) => Some(String::from_utf8_lossy(r.as_bytes()).into_owned()),
            None if version < reqwest::Version::HTTP_2 => status.canonical_reason().map(str::to_string),
            None => None,
        };
        let headers: Vec<ResponseHeader> = response
            .headers()
            .iter()
            .map(|(name, value)| {
                let bytes = value.as_bytes();
                let (value, lossy) = match std::str::from_utf8(bytes) {
                    Ok(s) => (s.to_string(), false),
                    Err(_) => (String::from_utf8_lossy(bytes).into_owned(), true),
                };
                ResponseHeader { name: name.as_str().to_string(), value, lossy }
            })
            .collect();
        let cookies = headers.iter().filter(|h| h.name == "set-cookie").map(|h| cookies::parse(&h.value)).collect();
        let content_type = headers.iter().find(|h| h.name == "content-type").map(|h| h.value.clone());
        let final_url = response.url().to_string();
        let remote_addr = response.remote_addr().map(|a| a.to_string());

        let mut sink = BodySink::new(req.settings.max_body_in_memory);
        let mut response = response;
        let mut first = true;
        loop {
            let chunk = tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(cancelled(Phase::ReceiveBody)),
                c = response.chunk() => c.map_err(|e| classify::classify(&e, Phase::ReceiveBody, &proxy_use))?,
            };
            let Some(chunk) = chunk else { break };
            if first {
                mark("Primeiro byte do corpo");
                first = false;
            }
            sink.write(&chunk).await?;
        }
        let body = sink.finish().await?;
        mark("Corpo recebido");
        timeline.total_ms = ms_since(start);

        Ok(HttpResponse {
            status: status.as_u16(),
            reason_phrase,
            http_version: format!("{version:?}"),
            headers,
            cookies,
            body,
            content_type,
            final_url,
            remote_addr,
            redirects: recorder.hops(),
            timeline,
            sent,
            attempts: attempt,
        })
    }

    fn build_client(
        &self,
        req: &HttpRequest,
        url: &url::Url,
        recorder: &redirect::RedirectRecorder,
    ) -> Result<(reqwest::Client, ProxyUse), ExecutionError> {
        let s = &req.settings;
        let mut b = reqwest::Client::builder().redirect(recorder.policy(&s.redirects));

        if let Some(ms) = s.timeouts.connect_ms {
            b = b.connect_timeout(Duration::from_millis(ms));
        }
        if let Some(ms) = s.timeouts.read_ms {
            b = b.read_timeout(Duration::from_millis(ms));
        }
        match s.http_version {
            HttpVersionPref::Auto => {}
            HttpVersionPref::Http1Only => b = b.http1_only(),
            HttpVersionPref::Http2Only => b = b.http2_prior_knowledge(),
            HttpVersionPref::Http3 => {
                return Err(ExecutionError::new(
                    ErrorKind::Unsupported,
                    Phase::Prepare,
                    "HTTP/3 ainda não é suportado de forma estável pelo motor HTTP.",
                ));
            }
        }
        if s.http1_title_case_headers {
            b = b.http1_title_case_headers();
        }
        if !s.decompress {
            b = b.no_gzip().no_brotli().no_zstd().no_deflate();
        }
        b = tls::apply(b, &s.tls)?;

        let mode = match &s.proxy {
            ProxyMode::Inherit => &self.config.default_proxy,
            other => other,
        };
        let (b, proxy_use) = proxy::apply(b, mode, url)?;

        let client = b.build().map_err(|e| {
            ExecutionError::new(ErrorKind::Internal, Phase::Prepare, "Falha ao configurar o cliente HTTP.")
                .with_details(classify::chain(&e))
        })?;
        Ok((client, proxy_use))
    }
}

async fn build_request(
    client: &reqwest::Client,
    req: &HttpRequest,
    prepared: &PreparedRequest,
    url: url::Url,
    authorization: Option<String>,
) -> Result<(reqwest::Request, SentRequest), ExecutionError> {
    let method = reqwest::Method::from_bytes(prepared.method.as_str().as_bytes()).map_err(|_| {
        ExecutionError::new(ErrorKind::Validation, Phase::Prepare, format!("Método inválido: {}", prepared.method))
    })?;
    let mut builder = client.request(method, url);
    for h in &prepared.headers {
        let name = reqwest::header::HeaderName::from_bytes(h.name.trim().as_bytes());
        let value = reqwest::header::HeaderValue::from_bytes(h.value.as_bytes());
        let (Ok(name), Ok(mut value)) = (name, value) else {
            return Err(ExecutionError::new(
                ErrorKind::Validation,
                Phase::Prepare,
                format!("Header inválido: '{}'.", h.name),
            ));
        };
        value.set_sensitive(is_sensitive_header(name.as_str()));
        builder = builder.header(name, value);
    }

    if let Some(value) = authorization {
        let mut value = reqwest::header::HeaderValue::from_str(&value).map_err(|_| {
            ExecutionError::new(ErrorKind::Validation, Phase::Prepare, "Credenciais com caracteres inválidos para o header Authorization.")
        })?;
        value.set_sensitive(true);
        builder = builder.header(reqwest::header::AUTHORIZATION, value);
    }

    let user_has = |n: &str| prepared.headers.iter().any(|h| h.is(n));
    builder = match body::build(&req.body).await? {
        OutgoingBody::None => builder,
        OutgoingBody::Bytes(bytes) => builder.body(bytes),
        OutgoingBody::File { body, len } => {
            let b = builder.body(body);
            if user_has("content-length") { b } else { b.header(reqwest::header::CONTENT_LENGTH, len) }
        }
        OutgoingBody::Multipart(form) if user_has("content-type") => {
            builder.body(reqwest::Body::wrap_stream(form.into_stream()))
        }
        OutgoingBody::Multipart(form) => builder.multipart(form),
    };
    if let Some(ms) = req.settings.timeouts.total_ms {
        builder = builder.timeout(Duration::from_millis(ms));
    }

    let request = builder.build().map_err(|e| {
        ExecutionError::new(ErrorKind::Validation, Phase::Prepare, "A requisição não pôde ser montada pelo motor HTTP.")
            .with_details(classify::chain(&e))
    })?;

    let sent = SentRequest {
        method: request.method().to_string(),
        url: prepared.masked_url(),
        headers: request
            .headers()
            .iter()
            .map(|(n, v)| {
                let value = String::from_utf8_lossy(v.as_bytes()).into_owned();
                let value = if is_sensitive_header(n.as_str()) { workbench_core::secret::mask_header_value(n.as_str(), &value) } else { value };
                Header::new(n.as_str(), value)
            })
            .collect(),
        notes: engine_notes(req, prepared),
    };
    Ok((request, sent))
}

fn engine_notes(req: &HttpRequest, prepared: &PreparedRequest) -> Vec<String> {
    let has = |n: &str| prepared.headers.iter().any(|h| h.is(n));
    let s = &req.settings;
    let mut notes = Vec::new();
    if headers_interleaved(&prepared.headers) {
        notes.push("Headers repetidos intercalados com outros foram agrupados pelo motor: todos os valores de um mesmo nome são enviados juntos, na posição da primeira ocorrência (a ordem entre eles é mantida).".into());
    }
    if !has("host") {
        notes.push("Host (ou :authority em HTTP/2) é gerado pelo motor a partir da URL.".into());
    }
    if !has("accept") {
        notes.push("Accept: */* é adicionado pelo motor quando não informado.".into());
    }
    if s.decompress && !has("accept-encoding") {
        notes.push("Accept-Encoding (gzip, br, zstd, deflate) é adicionado pelo motor; a resposta é descompactada automaticamente.".into());
    }
    if !req.body.is_none() && !has("content-length") {
        notes.push("Content-Length (ou Transfer-Encoding: chunked) é calculado pelo motor a partir do corpo.".into());
    }
    if matches!(req.body, Body::Multipart { .. }) && !has("content-type") {
        notes.push("Content-Type multipart/form-data com boundary é gerado pelo motor.".into());
    }
    if s.http_version != HttpVersionPref::Http2Only {
        notes.push(if s.http1_title_case_headers {
            "Em HTTP/1.1 os nomes de headers são enviados em Title-Case.".into()
        } else {
            "Em HTTP/1.1 os nomes de headers são enviados em minúsculas (o motor não preserva a grafia original).".into()
        });
    }
    if s.redirects.follow {
        notes.push("Ao seguir redirecionamentos, Authorization e Cookie são removidos se o host mudar, e 301/302/303 em POST viram GET.".into());
    }
    notes
}

/// `true` se algum nome reaparece depois de outro nome diferente (ex.: A, B, A).
fn headers_interleaved(headers: &[Header]) -> bool {
    let names: Vec<String> = headers.iter().map(|h| h.name.trim().to_ascii_lowercase()).collect();
    names.iter().enumerate().any(|(i, n)| {
        names[..i].iter().rposition(|p| p == n).is_some_and(|last| names[last + 1..i].iter().any(|m| m != n))
    })
}

pub(crate) fn cancelled(phase: Phase) -> ExecutionError {
    ExecutionError::new(ErrorKind::Cancelled, phase, "A requisição foi cancelada pelo usuário.")
}

pub(crate) fn ms_since(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.0
}

pub(crate) fn local_file_error(what: &str, path: &Path, e: &std::io::Error) -> ExecutionError {
    ExecutionError::new(
        ErrorKind::LocalFile,
        Phase::Prepare,
        format!("Não foi possível ler o {what} '{}': {e}.", path.display()),
    )
    .with_details(vec![e.to_string()])
}

/// Valor aleatório em hexadecimal (cnonce do Digest, state/PKCE do OAuth).
pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    // Sem fonte de entropia o sistema operacional está quebrado; falhar alto é o correto.
    getrandom::fill(&mut buf).expect("fonte de entropia do sistema indisponível");
    buf.iter().map(|b| format!("{b:02x}")).collect()
}
