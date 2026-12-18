//! CLI mínima para usar o motor sem interface gráfica.
//!
//! ```text
//! workbench exemplo                 # imprime um HttpRequest de exemplo em JSON
//! workbench validar req.json        # mostra erros e avisos da validação
//! workbench executar req.json [--corpo-completo] [--salvar arquivo]
//! ```
//! Ctrl+C cancela a requisição em andamento.

use std::process::ExitCode;
use workbench_core::validation::{Severity, validate};
use workbench_core::{Auth, Body, HttpRequest, Method, Secret};
use workbench_executor::{CancellationToken, Executor};

const PREVIEW_BYTES: usize = 4096;

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("exemplo") => {
            println!("{}", serde_json::to_string_pretty(&example()).expect("serializável"));
            ExitCode::SUCCESS
        }
        Some("validar") if args.len() >= 2 => match load(&args[1]) {
            Ok(req) => print_validation(&req, true),
            Err(e) => fail(&e),
        },
        Some("executar") if args.len() >= 2 => match load(&args[1]) {
            Ok(req) => run(&req, &args[2..]).await,
            Err(e) => fail(&e),
        },
        _ => {
            eprintln!("uso:\n  workbench exemplo\n  workbench validar <requisicao.json>\n  workbench executar <requisicao.json> [--corpo-completo] [--salvar <arquivo>]");
            ExitCode::from(2)
        }
    }
}

fn example() -> HttpRequest {
    HttpRequest::new(Method::Post, "https://httpbin.org/anything?origem=workbench")
        .with_header("Accept", "application/json")
        .with_auth(Auth::Bearer { token: Secret::new("TOKEN"), prefix: None })
        .with_body(Body::Json { content: "{\n  \"nome\": \"João\",\n  \"ativo\": true\n}".into() })
}

fn load(path: &str) -> Result<HttpRequest, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("não foi possível ler {path}: {e}"))?;
    serde_json::from_str(&text).map_err(|e| format!("JSON de requisição inválido em {path}: {e}"))
}

fn fail(msg: &str) -> ExitCode {
    eprintln!("erro: {msg}");
    ExitCode::from(2)
}

fn print_validation(req: &HttpRequest, verbose_ok: bool) -> ExitCode {
    let report = validate(req);
    for issue in &report.issues {
        let tag = match issue.severity {
            Severity::Error => "ERRO",
            Severity::Warning => "AVISO",
        };
        eprintln!("[{tag}] {}: {}", issue.field, issue.message);
    }
    if verbose_ok && report.issues.is_empty() {
        eprintln!("Requisição válida, sem avisos.");
    }
    if report.has_errors() { ExitCode::from(1) } else { ExitCode::SUCCESS }
}

async fn run(req: &HttpRequest, flags: &[String]) -> ExitCode {
    if print_validation(req, false) != ExitCode::SUCCESS {
        return ExitCode::from(1);
    }
    let full = flags.iter().any(|f| f == "--corpo-completo");
    let save = flags.iter().position(|f| f == "--salvar").and_then(|i| flags.get(i + 1));

    let cancel = CancellationToken::new();
    let c = cancel.clone();
    tokio::spawn(async move {
        if tokio::signal::ctrl_c().await.is_ok() {
            c.cancel();
        }
    });

    let prepared = req.prepare();
    eprintln!("> {} {}", prepared.method, prepared.masked_url());
    let result = Executor::default().execute(req, &cancel).await;
    match result {
        Err(e) => {
            eprintln!("\n✗ {}", e.kind.title());
            eprintln!("  Fase: {}", e.phase.label());
            eprintln!("  {}", e.message);
            for d in &e.details {
                eprintln!("  · {d}");
            }
            ExitCode::from(1)
        }
        Ok(resp) => {
            for h in &resp.sent.headers {
                eprintln!("> {}: {}", h.name, h.value);
            }
            for n in &resp.sent.notes {
                eprintln!("  (motor) {n}");
            }
            for hop in &resp.redirects {
                eprintln!("↪ {} {} → {}", hop.status, hop.from, hop.to);
            }
            eprintln!(
                "\n< {} {} {}",
                resp.http_version,
                resp.status,
                resp.reason_phrase.as_deref().unwrap_or("")
            );
            for h in &resp.headers {
                let value = if workbench_core::is_sensitive_header(&h.name) {
                    workbench_core::secret::mask_header_value(&h.name, &h.value)
                } else {
                    h.value.clone()
                };
                eprintln!("< {}: {}", h.name, value);
            }
            eprintln!(
                "\nTempo: {:.1} ms · Tamanho: {} bytes · Tipo: {} · URL final: {}{}",
                resp.timeline.total_ms,
                resp.body.size,
                resp.content_type.as_deref().unwrap_or("(não informado)"),
                resp.final_url,
                if resp.attempts > 1 { format!(" · Tentativas: {}", resp.attempts) } else { String::new() }
            );
            for ev in &resp.timeline.events {
                eprintln!("  {:>9.1} ms  {}", ev.at_ms, ev.label);
            }
            if let Some(path) = save {
                match resp.body.read_all().and_then(|b| std::fs::write(path, b)) {
                    Ok(()) => eprintln!("Corpo salvo em {path}"),
                    Err(e) => return fail(&format!("não foi possível salvar o corpo: {e}")),
                }
            }
            let shown = if full { resp.body.read_all().unwrap_or_else(|_| resp.body.head.clone()) } else { resp.body.head.iter().take(PREVIEW_BYTES).copied().collect() };
            println!("{}", String::from_utf8_lossy(&shown));
            if !full && (resp.body.size as usize) > shown.len() {
                eprintln!("… {} bytes omitidos (use --corpo-completo ou --salvar)", resp.body.size as usize - shown.len());
            }
            ExitCode::SUCCESS
        }
    }
}
